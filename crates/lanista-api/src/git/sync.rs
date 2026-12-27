//! Keeps the accounts and groups in GitLab the same as Lanista's users and groups.
//!
//! When a user or group is gone, the repositories stay: an admin decides about them.

use super::{Account, Service, State, Team};
use crate::app::App;
use crate::http::drop_nulls;
use crate::models::{Group, Table, User};
use anyhow::{Context, bail, ensure};
use chrono::Utc;
use http::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const REQUEST_TIME: Duration = Duration::from_secs(30);
const SYNC_TIME: Duration = Duration::from_secs(300);
/// How many things GitLab gives in one answer.
const PAGE: usize = 100;
/// The name of the tokens that Lanista uses for git.
const TOKEN: &str = "lanista";
const DEVELOPER: i64 = 30;
const MAINTAINER: i64 = 40;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Person {
    id: i64,
    username: String,
    name: String,
    state: String,
    is_admin: bool,
    /// The account of a project's or group's token.
    bot: bool,
    created_by: Creator,
    identities: Vec<Identity>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Creator {
    id: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Identity {
    provider: String,
    extern_uid: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Token {
    id: i64,
    token: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Namespace {
    id: i64,
    path: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Member {
    id: i64,
    access_level: i64,
}

impl Person {
    fn is_open(&self) -> bool {
        self.state == "active" || self.state == "deactivated"
    }

    fn signs_in_as(&self, user: &User) -> bool {
        let own = |i: &Identity| i.provider == "jwt" && i.extern_uid == user.id();
        self.identities.iter().any(own)
    }
}

/// A name for GitLab: letters, digits and single dashes.
fn clean(name: &str) -> String {
    let mut clean = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => clean.push(c),
            _ if clean.is_empty() || clean.ends_with('-') => {}
            _ => clean.push('-'),
        }
    }
    clean.truncate(30);
    clean.trim_end_matches('-').to_owned()
}

/// The names to try: people should have a short one, but GitLab keeps some for itself.
fn names(name: &str, taken: &BTreeSet<String>) -> impl Iterator<Item = String> {
    let name = Some(clean(name)).filter(|n| !n.is_empty());
    let name = name.unwrap_or_else(|| "group".into());
    let numbered = (2..100).map({
        let name = name.clone();
        move |n| format!("{name}-{n}")
    });
    let free: Vec<_> = std::iter::once(name)
        .chain(numbered)
        .filter(|n| !taken.contains(n))
        .take(3)
        .collect();
    free.into_iter()
}

/// GitLab allows fewer characters in the name of a group than Lanista.
fn title(name: &str) -> String {
    let allowed = |c: char| c.is_alphanumeric() || "_-.() ".contains(c);
    let name: String = name
        .chars()
        .map(|c| if allowed(c) { c } else { '-' })
        .collect();
    name.trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim()
        .to_owned()
}

impl Service {
    pub(super) fn sync(&self, app: &App) -> anyhow::Result<()> {
        let _one = self.syncing.lock();
        let done = self.sync_now(app);
        let mut now = self.now.lock();
        match &done {
            Ok(()) => {
                now.sync_error.clear();
                now.last_sync = Some(Utc::now());
            }
            Err(e) => now.sync_error = format!("{e:#}"),
        }
        done
    }

    fn sync_now(&self, app: &App) -> anyhow::Result<()> {
        let saved = self.saved(app)?;
        ensure!(
            saved.state == State::Running,
            "The Git server is not running"
        );
        let api = Api::new(&self.address(), &saved.token);
        // Any error stops this: a wrong answer would lock people out or let them in
        let users: Vec<User> = User::all(&app.db)?
            .into_iter()
            .filter(|u| u.user_id() != "ROOT")
            .collect();
        let groups = Group::all(&app.db)?;
        let me = api.call::<Person>(Method::GET, "user", None)?.id;
        ensure!(me != 0, "GitLab does not say who Lanista is");
        let existing: BTreeMap<i64, Person> = api
            .all::<Person>("users?exclude_internal=true")?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
        let mut accounts = saved.accounts.clone();
        accounts.retain(|id, a| users.iter().any(|u| u.id() == id) && existing.contains_key(&a.id));

        // 1. Who is gone. The account stays, because the repositories do.
        let current: BTreeSet<i64> = accounts.values().map(|a| a.id).chain([me]).collect();
        for person in existing.values().filter(|p| p.is_open()) {
            // A project's token must not outlive the account of whoever made it
            let who = if person.bot {
                person.created_by.id
            } else {
                person.id
            };
            if !current.contains(&who) {
                api.call::<Value>(Method::POST, &format!("users/{}/block", person.id), None)
                    .with_context(|| format!("account {}", person.username))?;
            }
        }

        // 2. Accounts
        let namespaces: Vec<Namespace> =
            api.all("groups?top_level_only=true&all_available=true")?;
        let mut taken: BTreeSet<String> = existing
            .values()
            .map(|p| p.username.to_lowercase())
            .chain(namespaces.iter().map(|n| n.path.to_lowercase()))
            .collect();
        let tokens: BTreeSet<i64> = api
            .all::<Token>("personal_access_tokens?state=active")?
            .into_iter()
            .map(|t| t.id)
            .collect();
        for user in &users {
            let mut account = match accounts.get(user.id()) {
                Some(account) => {
                    if let Some(person) = existing.get(&account.id) {
                        api.update(person, user)?;
                    }
                    account.clone()
                }
                None => {
                    let create = |name: &str| {
                        let body = json!({
                            "username": name, "name": user.name(), "email": super::email(name),
                            "admin": user.is_admin(), "can_create_group": false,
                            "provider": "jwt", "extern_uid": user.id(),
                            "force_random_password": true, "skip_confirmation": true,
                        });
                        api.call::<Person>(Method::POST, "users", Some(&body))
                    };
                    let made = first(names(user.user_id(), &taken), create)
                        .with_context(|| format!("account for {}", user.user_id()))?;
                    taken.insert(made.username.clone());
                    Account {
                        id: made.id,
                        name: made.username,
                        ..Account::default()
                    }
                }
            };
            // Without the note, the next sync would shut out a new account
            let mut note = |account: &Account| {
                accounts.insert(user.id().into(), account.clone());
                self.change(app, |saved| saved.accounts = accounts.clone())
            };
            if account.token_id == 0 {
                note(&account)?;
            }
            if account.token_id == 0 || !tokens.contains(&account.token_id) {
                let body = json!({"name": TOKEN, "description": "Lanista uses this for git with your API key",
                    "scopes": ["api", "read_repository", "write_repository"]});
                let path = format!("users/{}/personal_access_tokens", account.id);
                let made: Token = api.call(Method::POST, &path, Some(&body))?;
                ensure!(!made.token.is_empty(), "GitLab made no token");
                (account.token_id, account.token) = (made.id, made.token);
                note(&account)?;
            }
        }
        if accounts != saved.accounts {
            self.change(app, |saved| saved.accounts = accounts.clone())?;
        }

        // 3. Groups
        let mut known = saved.groups.clone();
        for (id, team) in &saved.groups {
            let exists = namespaces.iter().any(|n| n.id == team.id);
            if exists && !groups.iter().any(|g| g.id() == id) {
                api.set_members(team.id, me, &BTreeMap::new())
                    .with_context(|| format!("group {}", team.name))?;
            }
        }
        known.retain(|id, team| {
            groups.iter().any(|g| g.id() == id) && namespaces.iter().any(|n| n.id == team.id)
        });
        for group in &groups {
            let team = match known.get(group.id()) {
                Some(team) => team.clone(),
                None => {
                    let short = clean(group.name());
                    let create = |path: &str| {
                        // Two groups cannot have the same name, also when the first one is gone from Lanista
                        let name = match title(group.name()) {
                            name if name.is_empty() => path.to_owned(),
                            name if path == short => name,
                            name => format!("{name} ({path})"),
                        };
                        let body = json!({"path": path, "name": name, "visibility": "private",
                            "project_creation_level": "developer"});
                        api.call::<Namespace>(Method::POST, "groups", Some(&body))
                    };
                    let made = first(names(group.name(), &taken), create)
                        .with_context(|| format!("group for {}", group.name()))?;
                    taken.insert(made.path.clone());
                    let team = Team {
                        id: made.id,
                        name: made.path,
                    };
                    known.insert(group.id().into(), team.clone());
                    self.change(app, |saved| saved.groups = known.clone())?;
                    team
                }
            };
            let with = |ids: Vec<String>, level: i64| -> Vec<(i64, i64)> {
                let ids = ids.iter().filter_map(|id| accounts.get(id));
                ids.map(|a| (a.id, level)).collect()
            };
            let mut members: BTreeMap<i64, i64> = BTreeMap::new();
            members.extend(with(group.members(), DEVELOPER));
            members.extend(with(group.managers(), MAINTAINER));
            api.set_members(team.id, me, &members)
                .with_context(|| format!("group {}", group.name()))?;
        }
        if known != saved.groups {
            self.change(app, |saved| saved.groups = known)?;
        }
        Ok(())
    }
}

/// The first name that works.
fn first<T>(
    names: impl Iterator<Item = String>,
    create: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let mut error = anyhow::anyhow!("no name is free");
    for name in names {
        match create(&name) {
            Ok(made) => return Ok(made),
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// Talks to GitLab as its administrator.
struct Api {
    base: String,
    token: String,
    agent: ureq::Agent,
    /// No request goes on after this.
    end: Instant,
}

/// The VM is on a bridge of this server, so there is no proxy in between.
pub(super) fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .timeout_global(Some(REQUEST_TIME));
    config.build().into()
}

impl Api {
    fn new(address: &str, token: &str) -> Self {
        Self {
            base: format!("http://{address}/api/v4"),
            token: token.into(),
            agent: agent(),
            end: Instant::now() + SYNC_TIME,
        }
    }

    fn call<T: DeserializeOwned + Default>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> anyhow::Result<T> {
        ensure!(Instant::now() < self.end, "The Git server takes too long");
        let mut request = http::Request::builder()
            .method(method)
            .uri(format!("{}/{path}", self.base))
            .header("PRIVATE-TOKEN", &self.token);
        if body.is_some() {
            request = request.header("Content-Type", "application/json");
        }
        let body = body.map(serde_json::to_vec).transpose()?;
        let mut answer = self.agent.run(request.body(body.unwrap_or_default())?)?;
        let data = answer.body_mut().with_config().limit(16 << 20);
        let data = data.read_to_vec()?;
        if !answer.status().is_success() {
            let said = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            let message = match (&said["message"], &said["error"]) {
                (Value::Null, Value::String(text)) | (Value::String(text), _) => text.clone(),
                (Value::Null, _) => String::new(),
                (what, _) => what.to_string(),
            };
            bail!(
                "The Git server says {}: {message}",
                answer.status().as_u16()
            );
        }
        if answer.status() == http::StatusCode::NO_CONTENT || data.is_empty() {
            return Ok(T::default());
        }
        let unreadable = "cannot read the answer of the Git server";
        let mut value = serde_json::from_slice(&data).context(unreadable)?;
        drop_nulls(&mut value);
        serde_json::from_value(value).context(unreadable)
    }

    /// All pages of a list. `path` has a question mark.
    fn all<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<Vec<T>> {
        let mut all = Vec::new();
        for page in 1.. {
            // Without an order, something new during this could hide something old
            let path = format!("{path}&order_by=id&sort=asc&per_page={PAGE}&page={page}");
            let part: Vec<Value> = self.call(Method::GET, &path, None)?;
            let last = part.len() < PAGE;
            for value in part {
                all.push(serde_json::from_value(value)?);
            }
            if last {
                break;
            }
        }
        Ok(all)
    }

    /// Changes what is different.
    fn update(&self, person: &Person, user: &User) -> anyhow::Result<()> {
        let path = format!("users/{}", person.id);
        let undo = match person.state.as_str() {
            "active" => "",
            "deactivated" => "/activate",
            "banned" => "/unban",
            _ => "/unblock",
        };
        if !undo.is_empty() {
            self.call::<Value>(Method::POST, &format!("{path}{undo}"), None)?;
        }
        if person.is_admin != user.is_admin()
            || person.name != user.name()
            || !person.signs_in_as(user)
        {
            let change = json!({"admin": user.is_admin(), "name": user.name(),
                "provider": "jwt", "extern_uid": user.id()});
            self.call::<Value>(Method::PUT, &path, Some(&change))?;
        }
        Ok(())
    }

    /// `wanted` has the access level of each account. Lanista's own account made the group and stays in it.
    fn set_members(&self, group: i64, me: i64, wanted: &BTreeMap<i64, i64>) -> anyhow::Result<()> {
        let has: BTreeMap<i64, i64> = self
            .all::<Member>(&format!("groups/{group}/members?"))?
            .into_iter()
            .map(|m| (m.id, m.access_level))
            .filter(|(id, _)| *id != me)
            .collect();
        let path = format!("groups/{group}/members");
        for id in has.keys().filter(|id| !wanted.contains_key(id)) {
            self.call::<Value>(Method::DELETE, &format!("{path}/{id}"), None)?;
        }
        for (id, level) in wanted {
            match has.get(id) {
                Some(now) if now == level => {}
                Some(_) => {
                    let body = json!({"access_level": level});
                    self.call::<Value>(Method::PUT, &format!("{path}/{id}"), Some(&body))?;
                }
                None => {
                    let body = json!({"user_id": id, "access_level": level});
                    self.call::<Value>(Method::POST, &path, Some(&body))?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        for (from, to) in [
            ("BOB", "bob"),
            ("Red Team", "red-team"),
            ("a__b..c", "a-b-c"),
            ("--x--", "x"),
            ("Ä", ""),
        ] {
            assert_eq!(clean(from), to, "{from}");
        }
        let taken = BTreeSet::from(["bob".to_owned(), "bob-3".to_owned()]);
        let free: Vec<_> = names("BOB", &taken).collect();
        assert_eq!(free, ["bob-2", "bob-4", "bob-5"]);
        assert_eq!(names("Ä", &taken).next().as_deref(), Some("group"));
        assert_eq!(title("(a) R&D: Red Team"), "a) R-D- Red Team");
        assert_eq!(title("--"), "");
    }
}
