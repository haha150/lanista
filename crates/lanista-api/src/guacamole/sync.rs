//! Keeps Guacamole's machines, users and permissions the same as Lanista's.
//!
//! Every range is a folder with one connection per machine and login, and a user group that may use them. Admins are
//! in every group, like everywhere in Lanista. Whoever loses access to a range is also disconnected from its machines.

use super::proxy::user_name;
use super::{ADMIN, Service, Settings, State};
use crate::access::accessible_range_numbers;
use crate::app::App;
use crate::connect::{self, ConnectInfo, ConnectLogin, ConnectMachine};
use crate::http::drop_nulls;
use crate::models::{Range, Table, User};
use crate::{machine_credentials, range_auth, remote};
use anyhow::{Context, bail, ensure};
use chrono::Utc;
use http::Method;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

const SHARING_NAME: &str = "Work together";
/// For one request, and for a whole sync.
const REQUEST_TIME: Duration = Duration::from_secs(20);
const SYNC_TIME: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Wanted {
    /// By name in Guacamole
    users: BTreeMap<String, WantedUser>,
    /// By range ID
    ranges: BTreeMap<String, WantedRange>,
}

struct WantedUser {
    full_name: String,
    admin: bool,
}

struct WantedRange {
    /// The user group
    group: String,
    members: BTreeSet<String>,
    connections: BTreeMap<String, Connection>,
}

/// No `Debug`: the parameters contain passwords.
#[derive(Clone, PartialEq)]
struct Connection {
    protocol: &'static str,
    params: BTreeMap<&'static str, String>,
}

/// The first login has just the machine's name.
pub(super) fn connection_name(machine: &ConnectMachine, login: &ConnectLogin) -> String {
    let same = |l: &ConnectLogin| l.user == login.user && l.password == login.password;
    if machine.logins.first().is_some_and(same) {
        return machine.name.clone();
    }
    format!("{} ({})", machine.name, login.user)
}

/// What Guacamole should offer for a range. `key` is the range's SSH key; empty when it has none.
fn connections(info: &ConnectInfo, s: &Settings, key: &str) -> BTreeMap<String, Connection> {
    let mut found = BTreeMap::new();
    // A machine says itself which address it has: it must not lead into another network
    let owned = |m: &&ConnectMachine| remote::range_owns_address(&info.network, &m.ip);
    for machine in info.machines.iter().filter(owned) {
        for login in &machine.logins {
            if let Some(c) = connection(machine, login, s, key) {
                found.insert(connection_name(machine, login), c);
            }
        }
    }
    found
}

fn connection(m: &ConnectMachine, l: &ConnectLogin, s: &Settings, key: &str) -> Option<Connection> {
    let mut params = BTreeMap::from([
        ("hostname", m.ip.clone()),
        ("disable-copy", (!s.clipboard).to_string()),
        ("disable-paste", (!s.clipboard).to_string()),
    ]);
    let transfer = s.file_transfer.to_string();
    let protocol = if m.os == "windows" && !l.password.is_empty() {
        let (domain, user) = l.user.split_once('\\').unwrap_or(("", &l.user));
        params.extend(
            [
                ("port", "3389"),
                ("username", user),
                ("domain", domain),
                ("password", &l.password),
                ("security", "any"),
                ("ignore-cert", "true"), // Windows makes its own certificate
                ("resize-method", "display-update"),
                ("enable-font-smoothing", "true"),
                ("enable-wallpaper", "true"),
                ("enable-drive", &transfer),
                ("drive-name", "Lanista"),
                ("drive-path", "/var/lib/guacamole/drive/${GUAC_USERNAME}"),
                ("create-drive-path", "true"),
            ]
            .map(|(name, value)| (name, value.to_owned())),
        );
        "rdp"
    } else {
        let secret = match (l.password.as_str(), key) {
            ("", "") => return None,
            ("", key) => ("private-key", key.to_owned()),
            (password, _) => ("password", password.to_owned()),
        };
        params.extend([
            ("port", "22".into()),
            ("username", l.user.clone()),
            secret,
            ("enable-sftp", transfer),
        ]);
        "ssh"
    };
    if s.recording {
        params.extend([
            ("recording-path", "${HISTORY_PATH}/${HISTORY_UUID}".into()),
            ("recording-name", "recording".into()),
            ("create-recording-path", "true".into()),
        ]);
    }
    params.retain(|_, value| !value.is_empty());
    Some(Connection { protocol, params })
}

/// Users by name in Guacamole, and who may use which range: names by range number. Admins are in `admins`.
struct People {
    users: BTreeMap<String, WantedUser>,
    admins: BTreeSet<String>,
    members: HashMap<i64, BTreeSet<String>>,
}

fn people(app: &App) -> anyhow::Result<People> {
    let mut all = People {
        users: BTreeMap::new(),
        admins: BTreeSet::new(),
        members: HashMap::new(),
    };
    for user in User::all(&app.db)? {
        if user.user_id() == "ROOT" {
            continue;
        }
        let (name, admin) = (user_name(&user), user.is_admin());
        if admin {
            all.admins.insert(name.clone());
        } else {
            for number in accessible_range_numbers(app, &user)? {
                all.members.entry(number).or_default().insert(name.clone());
            }
        }
        let full_name = user.user_id().to_owned();
        all.users.insert(name, WantedUser { full_name, admin });
    }
    Ok(all)
}

/// Any error stops this: a wrong answer would take machines away or give too many.
fn wanted(app: &App, s: &Settings) -> anyhow::Result<Wanted> {
    let people = people(app)?;
    let mut ranges = BTreeMap::new();
    for range in Range::all(&app.db)? {
        if range.range_id() == "ROOT" {
            continue;
        }
        let (info, _) = connect::info_from_db(app, &range)?;
        let mut key = String::new();
        if info.uses_keys {
            // It has none before the first deployment
            key = range_ssh_key(app, range.range_id())
                .map(|k| String::from_utf8_lossy(&k).into_owned())
                .unwrap_or_default();
        }
        let connections = connections(&info, s, &key);
        if connections.is_empty() {
            continue; // an empty folder helps nobody
        }
        let mut members = people.admins.clone();
        let others = people.members.get(&range.range_number());
        members.extend(others.into_iter().flatten().cloned());
        let wanted = WantedRange {
            group: format!("range-{}", range.range_number()),
            members,
            connections,
        };
        ranges.insert(range.range_id().to_owned(), wanted);
    }
    Ok(Wanted {
        users: people.users,
        ranges,
    })
}

/// The private key for the machines of a range that uses SSH keys (`defaults.use_cert_auth`).
pub fn range_ssh_key(app: &App, range_id: &str) -> anyhow::Result<Vec<u8>> {
    let paths = range_auth::paths(app, range_id)?;
    let _lock = range_auth::lock();
    range_auth::validate(&paths)?;
    machine_credentials::read_file(&paths.ssh_key)
}

impl Service {
    pub(super) fn sync(&self, app: &App) -> anyhow::Result<()> {
        let mut api = self.api.lock();
        let saved = self.saved(app)?;
        ensure!(saved.state == State::Running, "Guacamole is not running");
        let end = Instant::now() + SYNC_TIME;
        let mut run = || {
            let want = wanted(app, &saved.settings)?;
            let base = format!("http://{}", self.address());
            if api.as_ref().is_none_or(|a| a.header != saved.auth_header) {
                *api = None;
            }
            let api = api.get_or_insert_with(|| Api::new(&base, &saved.auth_header));
            api.end = end;
            api.apply(&want, &saved.settings)
        };
        let done = run();
        let mut now = self.now.lock();
        match done {
            Ok(count) => {
                now.sync_error.clear();
                (now.last_sync, now.connections) = (Some(Utc::now()), count);
                Ok(())
            }
            Err(e) => {
                now.sync_error = format!("{e:#}");
                Err(e)
            }
        }
    }

    pub(super) fn connection_id(&self, range_id: String, name: String) -> Option<String> {
        let api = self.api.lock();
        api.as_ref()?.ids.get(&(range_id, name)).cloned()
    }
}

/// Talks to Guacamole's REST API as its only admin.
pub(super) struct Api {
    base: String,
    header: String,
    token: String,
    agent: ureq::Agent,
    /// No request goes on after this.
    end: Instant,
    /// Connection IDs by range ID and connection name
    ids: BTreeMap<(String, String), String>,
    /// What we last wrote, by connection ID
    written: HashMap<String, Connection>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TreeGroup {
    name: String,
    identifier: String,
    child_connection_groups: Vec<TreeGroup>,
    child_connections: Vec<TreeConnection>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TreeConnection {
    name: String,
    identifier: String,
    sharing_profiles: Vec<Identifier>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Identifier {
    identifier: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ActiveConnection {
    connection_identifier: String,
    username: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Permissions {
    system_permissions: Vec<String>,
    connection_group_permissions: BTreeMap<String, Vec<String>>,
    connection_permissions: BTreeMap<String, Vec<String>>,
    sharing_profile_permissions: BTreeMap<String, Vec<String>>,
}

fn patch(op: &str, path: &str, value: &str) -> Value {
    json!({"op": op, "path": path, "value": value})
}

/// A name as part of a path.
fn part(name: &str) -> impl std::fmt::Display + '_ {
    const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    utf8_percent_encode(name, ESCAPED)
}

fn parse<T: DeserializeOwned>(data: &[u8]) -> anyhow::Result<T> {
    let mut value = serde_json::from_slice(data).context("cannot read the answer of Guacamole")?;
    drop_nulls(&mut value);
    serde_json::from_value(value).context("cannot read the answer of Guacamole")
}

impl Api {
    fn new(base: &str, header: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None); // the VM is on a bridge of this server
        Self {
            base: format!("{base}/guacamole/api"),
            header: header.into(),
            token: String::new(),
            agent: config.build().into(),
            end: Instant::now() + SYNC_TIME,
            ids: BTreeMap::new(),
            written: HashMap::new(),
        }
    }

    fn send(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Option<Vec<u8>>,
    ) -> anyhow::Result<Vec<u8>> {
        let time = self.end.saturating_duration_since(Instant::now());
        ensure!(!time.is_zero(), "Guacamole takes too long");
        let mut request = http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header("Content-Type", content_type)
            .header(&self.header, ADMIN);
        if !self.token.is_empty() {
            request = request.header("Guacamole-Token", &self.token);
        }
        let time = Some(time.min(REQUEST_TIME));
        let mut answer = match body {
            Some(body) => {
                let request = self.agent.configure_request(request.body(body)?);
                self.agent.run(request.timeout_global(time).build())?
            }
            None => {
                let request = self.agent.configure_request(request.body(())?);
                self.agent.run(request.timeout_global(time).build())?
            }
        };
        let data = answer.body_mut().with_config().limit(64 << 20);
        let data = data.read_to_vec()?;
        if answer.status().as_u16() >= 300 {
            let message = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            let message = message["message"].as_str().unwrap_or("").to_owned();
            bail!("Guacamole says {}: {message}", answer.status().as_u16());
        }
        Ok(data)
    }

    fn login(&mut self) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Token {
            #[serde(rename = "authToken")]
            auth_token: String,
        }
        self.token.clear();
        let form = "application/x-www-form-urlencoded";
        let answer = self.send(Method::POST, "/tokens", form, Some(Vec::new()))?;
        self.token = parse::<Token>(&answer)?.auth_token;
        Ok(())
    }

    /// Works on the database.
    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> anyhow::Result<Vec<u8>> {
        let path = format!("/session/data/postgresql/{path}");
        let body = body.map(serde_json::to_vec).transpose()?;
        self.send(method, &path, "application/json", body)
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        parse(&self.call(Method::GET, path, None)?)
    }

    /// Returns the ID of the new thing.
    fn create(&self, path: &str, body: &Value) -> anyhow::Result<String> {
        let answer = self.call(Method::POST, path, Some(body))?;
        Ok(parse::<Identifier>(&answer)?.identifier)
    }

    fn delete(&self, path: &str) -> anyhow::Result<()> {
        self.call(Method::DELETE, path, None).map(drop)
    }

    fn patch(&self, path: &str, changes: Vec<Value>) -> anyhow::Result<()> {
        if !changes.is_empty() {
            self.call(Method::PATCH, path, Some(&changes.into()))?;
        }
        Ok(())
    }

    fn patch_members<'a>(
        &self,
        group: &str,
        op: &str,
        names: impl Iterator<Item = &'a String>,
    ) -> anyhow::Result<()> {
        self.patch(
            &format!("userGroups/{}/memberUsers", part(group)),
            names.map(|n| patch(op, "/", n)).collect(),
        )
    }

    /// Makes Guacamole look like `want` and returns the number of connections. Access is taken away first, so that a
    /// failure later on leaves nobody with too much.
    fn apply(&mut self, want: &Wanted, s: &Settings) -> anyhow::Result<usize> {
        type Names = BTreeMap<String, IgnoredAny>;
        // A token ends when it is not used for an hour, or when Guacamole restarts
        let known = match self.token.as_str() {
            "" => None,
            _ => self.get("users").ok(),
        };
        let users: Names = match known {
            Some(users) => users,
            None => {
                self.login()?;
                self.get("users")?
            }
        };
        let root: TreeGroup = self.get("connectionGroups/ROOT/tree")?;
        let groups: Names = self.get("userGroups")?;

        // 1. Users and groups that are gone, and members who lost access
        let wanted: HashMap<&str, &WantedRange> = want
            .ranges
            .values()
            .map(|r| (r.group.as_str(), r))
            .collect();
        let mut members: HashMap<&str, BTreeSet<String>> = HashMap::new();
        for group in groups.keys() {
            if !wanted.contains_key(group.as_str()) {
                self.delete(&format!("userGroups/{}", part(group)))?;
                continue;
            }
            let path = format!("userGroups/{}/memberUsers", part(group));
            members.insert(group, self.get(&path)?);
        }
        for (group, has) in &members {
            self.patch_members(group, "remove", has.difference(&wanted[group].members))?;
        }
        self.disconnect(&root, want, s.sharing)?;
        for name in users.keys() {
            if !want.users.contains_key(name) && name != ADMIN {
                self.delete(&format!("users/{}", part(name)))?;
            }
        }

        // 2. Users
        for (name, user) in &want.users {
            self.apply_user(name, user, users.contains_key(name))?;
        }

        // 3. Ranges
        let mut folders = HashMap::new();
        for folder in &root.child_connection_groups {
            if want.ranges.contains_key(&folder.name) {
                folders.insert(folder.name.as_str(), folder);
            } else {
                self.delete(&format!("connectionGroups/{}", folder.identifier))?;
            }
        }
        let mut ids = BTreeMap::new();
        for (range_id, range) in &want.ranges {
            let mut new = TreeGroup::default();
            let folder = match folders.get(range_id.as_str()) {
                Some(folder) => folder,
                None => {
                    let body = json!({"name": range_id, "parentIdentifier": "ROOT",
                        "type": "ORGANIZATIONAL", "attributes": {}});
                    new.identifier = self.create("connectionGroups", &body)?;
                    &new
                }
            };
            if !groups.contains_key(&range.group) {
                let body = json!({"identifier": range.group, "attributes": {}});
                self.call(Method::POST, "userGroups", Some(&body))?;
            }
            for (name, id) in self
                .apply_range(folder, range, s)
                .with_context(|| format!("range {range_id}"))?
            {
                ids.insert((range_id.clone(), name), id);
            }
            let has = members.remove(range.group.as_str()).unwrap_or_default();
            self.patch_members(&range.group, "add", range.members.difference(&has))?;
        }
        self.ids = ids;
        Ok(self.ids.len())
    }

    /// Admins can play the recordings of everybody, which takes full rights: AUDIT only shows the history.
    fn apply_user(&self, name: &str, user: &WantedUser, exists: bool) -> anyhow::Result<()> {
        if !exists {
            let attributes = json!({"guac-full-name": user.full_name});
            let body = json!({"username": name, "attributes": attributes});
            self.call(Method::POST, "users", Some(&body))?;
        }
        let path = format!("users/{}/permissions", part(name));
        let has: Permissions = self.get(&path)?;
        let op = match (
            has.system_permissions.iter().any(|p| p == "ADMINISTER"),
            user.admin,
        ) {
            (false, true) => "add",
            (true, false) => "remove",
            _ => return Ok(()),
        };
        self.patch(&path, vec![patch(op, "/systemPermissions", "ADMINISTER")])
    }

    /// Returns the names and IDs of the connections.
    fn apply_range(
        &mut self,
        folder: &TreeGroup,
        range: &WantedRange,
        s: &Settings,
    ) -> anyhow::Result<Vec<(String, String)>> {
        let mut have = HashMap::new();
        for c in &folder.child_connections {
            if range.connections.contains_key(&c.name) {
                have.insert(c.name.as_str(), c);
            } else {
                self.delete(&format!("connections/{}", c.identifier))?;
                self.written.remove(&c.identifier);
            }
        }
        let (mut ids, mut profiles) = (Vec::new(), Vec::new());
        for (name, c) in &range.connections {
            let mut body = json!({"name": name, "parentIdentifier": folder.identifier, "protocol": c.protocol,
                "parameters": c.params, "attributes": {}});
            let old = have.get(name.as_str());
            let id = match old {
                None => self.create("connections", &body)?,
                Some(old) => {
                    let id = old.identifier.clone();
                    if self.written.get(&id) != Some(c) {
                        body["identifier"] = id.as_str().into();
                        self.call(Method::PUT, &format!("connections/{id}"), Some(&body))?;
                    }
                    id
                }
            };
            self.written.insert(id.clone(), c.clone());
            let old_profiles = old.map_or(&[][..], |old| &old.sharing_profiles);
            if s.sharing && old_profiles.is_empty() {
                let body = json!({"name": SHARING_NAME, "primaryConnectionIdentifier": id,
                    "parameters": {}, "attributes": {}});
                profiles.push(self.create("sharingProfiles", &body)?);
            }
            for p in old_profiles {
                if s.sharing {
                    profiles.push(p.identifier.clone());
                } else {
                    self.delete(&format!("sharingProfiles/{}", p.identifier))?;
                }
            }
            ids.push((name.clone(), id));
        }

        let path = format!("userGroups/{}/permissions", part(&range.group));
        let has: Permissions = self.get(&path)?;
        let connections = ids.iter().map(|(_, id)| id.clone()).collect();
        let mut changes = Vec::new();
        for (kind, has, want) in [
            (
                "connectionGroupPermissions",
                has.connection_group_permissions,
                vec![folder.identifier.clone()],
            ),
            (
                "connectionPermissions",
                has.connection_permissions,
                connections,
            ),
            (
                "sharingProfilePermissions",
                has.sharing_profile_permissions,
                profiles,
            ),
        ] {
            // The group of a deleted range can come back with another range's number
            for id in has.keys().filter(|id| !want.contains(id)) {
                changes.push(patch("remove", &format!("/{kind}/{id}"), "READ"));
            }
            for id in &want {
                if !has.get(id).is_some_and(|p| p.iter().any(|p| p == "READ")) {
                    changes.push(patch("add", &format!("/{kind}/{id}"), "READ"));
                }
            }
        }
        self.patch(&path, changes)?;
        Ok(ids)
    }

    /// Ends the sessions of people who may no longer use the machine. A guest, who joined with the link of somebody
    /// who may, stays. Guacamole ends the session of a guest together with that of the host.
    fn disconnect(&self, root: &TreeGroup, want: &Wanted, sharing: bool) -> anyhow::Result<()> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Past {
            uuid: String,
            #[serde(rename = "sharingProfileName")]
            sharing_profile_name: String,
        }
        let mut range_of = HashMap::new();
        for folder in &root.child_connection_groups {
            for c in &folder.child_connections {
                range_of.insert(c.identifier.as_str(), &folder.name);
            }
        }
        let mut active: BTreeMap<String, ActiveConnection> = self.get("activeConnections")?;
        active.retain(|_, c| {
            let range = range_of.get(c.connection_identifier.as_str());
            let range = range.and_then(|id| want.ranges.get(*id));
            !range.is_some_and(|r| r.members.contains(&c.username))
        });
        if active.is_empty() {
            return Ok(());
        }
        let mut guests = HashMap::new();
        if sharing {
            let history: Vec<Past> = self.get("history/connections?order=-startDate")?;
            guests.extend(
                history
                    .into_iter()
                    .map(|h| (h.uuid, !h.sharing_profile_name.is_empty())),
            );
        }
        let is_guest = |id: &String, c: &ActiveConnection| {
            want.users.contains_key(&c.username) && guests.get(id) == Some(&true)
        };
        let gone = active.iter().filter(|(id, c)| !is_guest(id, c));
        self.patch(
            "activeConnections",
            gone.map(|(id, _)| json!({"op": "remove", "path": format!("/{id}")}))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests;
