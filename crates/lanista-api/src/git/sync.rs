//! Keeps the accounts and organizations of the Git server the same as Lanista's users and groups.
//!
//! A user has an account, and a group has an organization with the teams `managers` and `members`. When a user or group
//! is gone, the repositories stay: an admin decides about them.

use super::{ADMIN, Service, State};
use crate::app::App;
use crate::http::drop_nulls;
use crate::models::{Group, Table, User};
use crate::web_proxy::secret;
use anyhow::{Context, bail, ensure};
use chrono::Utc;
use http::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const REQUEST_TIME: Duration = Duration::from_secs(20);
const SYNC_TIME: Duration = Duration::from_secs(120);
/// How many things Forgejo gives in one answer.
const PAGE: usize = 50;
/// The parts of a repository. Not the wiki of another server and other things that Lanista does not set up.
const UNITS: [&str; 7] = [
    "repo.code",
    "repo.issues",
    "repo.pulls",
    "repo.releases",
    "repo.wiki",
    "repo.projects",
    "repo.packages",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Account {
    login: String,
    full_name: String,
    source_id: i64,
    is_admin: bool,
    prohibit_login: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Named {
    id: i64,
    name: String,
    token_last_eight: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Login {
    login: String,
}

/// A name for Forgejo: letters, digits and single dashes.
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

/// The names to try: people should have a short one, but Forgejo keeps some for itself.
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
        let api = Api::new(&self.address(), &saved.auth_header, &saved.token);
        // Any error stops this: a wrong answer would lock people out or let them in
        let users: Vec<User> = User::all(&app.db)?
            .into_iter()
            .filter(|u| u.user_id() != "ROOT")
            .collect();
        let groups = Group::all(&app.db)?;
        let existing: BTreeMap<String, Account> = api
            .all::<Account>("admin/users")?
            .into_iter()
            .map(|a| (a.login.to_lowercase(), a))
            .collect();

        // 1. Who is gone, or has less access now
        api.delete_tokens(ADMIN, |t| !saved.token.ends_with(&t.token_last_eight))?;
        let current: BTreeSet<&str> = users
            .iter()
            .filter_map(|u| saved.accounts.get(u.id()))
            .map(String::as_str)
            .collect();
        for (name, account) in &existing {
            if name != ADMIN && !current.contains(name.as_str()) && !account.prohibit_login {
                api.shut_out(name, account)
                    .with_context(|| format!("account {name}"))?;
            }
        }
        let mut accounts = saved.accounts.clone();
        accounts.retain(|id, _| users.iter().any(|u| u.id() == id));

        // 2. Accounts
        let organizations: Vec<Named> = api.all("admin/orgs")?;
        let mut taken: BTreeSet<String> = existing.keys().cloned().collect();
        taken.extend(organizations.iter().map(|o| o.name.to_lowercase()));
        taken.extend(saved.organizations.values().cloned());
        let source = api.source;
        for user in &users {
            let known = accounts.get(user.id()).and_then(|n| existing.get(n));
            if let Some(account) = known {
                api.update(account, user)?;
                continue;
            }
            let create = |name: &str| {
                api.call::<Value>(
                    Method::POST,
                    "admin/users",
                    Some(&json!({
                        "username": name, "email": format!("{name}@lanista.invalid"),
                        "full_name": user.name(), "password": secret(), "must_change_password": false,
                        "source_id": source, "login_name": name, "visibility": "limited",
                    })),
                )
            };
            let name = first(names(user.user_id(), &taken), create)
                .with_context(|| format!("account for {}", user.user_id()))?;
            // At once: without the note, the next sync would shut out the new account
            taken.insert(name.clone());
            accounts.insert(user.id().into(), name.clone());
            self.change(app, |saved| saved.accounts = accounts.clone())?;
            let new = Account {
                login: name,
                source_id: source,
                full_name: user.name().into(),
                ..Account::default()
            };
            api.update(&new, user)?;
        }
        if accounts != saved.accounts {
            self.change(app, |saved| saved.accounts = accounts.clone())?;
        }

        // 3. Groups
        let mut known = saved.organizations.clone();
        for (id, name) in &saved.organizations {
            if !groups.iter().any(|g| g.id() == id) {
                api.set_teams(name, &BTreeSet::new(), &BTreeSet::new())?;
                known.remove(id);
            }
        }
        for group in &groups {
            let exists = |n: &String| organizations.iter().any(|o| o.name.to_lowercase() == *n);
            let name = match known.get(group.id()).filter(|n| exists(n)) {
                Some(name) => name.clone(),
                None => {
                    let create = |name: &str| {
                        let body = json!({"username": name, "full_name": group.name(), "visibility": "private"});
                        api.call::<Value>(Method::POST, "orgs", Some(&body))
                    };
                    let name = first(names(group.name(), &taken), create)
                        .with_context(|| format!("organization for {}", group.name()))?;
                    taken.insert(name.clone());
                    known.insert(group.id().into(), name.clone());
                    self.change(app, |saved| saved.organizations = known.clone())?;
                    name
                }
            };
            let accounts_of = |ids: Vec<String>| -> BTreeSet<String> {
                ids.iter()
                    .filter_map(|id| accounts.get(id))
                    .cloned()
                    .collect()
            };
            let managers = accounts_of(group.managers());
            let members = accounts_of(group.members());
            api.set_teams(&name, &managers, &members)
                .with_context(|| format!("group {}", group.name()))?;
        }
        if known != saved.organizations {
            self.change(app, |saved| saved.organizations = known)?;
        }
        Ok(())
    }
}

/// The first name that works.
fn first<T>(
    names: impl Iterator<Item = String>,
    create: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<String> {
    let mut error = anyhow::anyhow!("no name is free");
    for name in names {
        match create(&name) {
            Ok(_) => return Ok(name),
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// Talks to Forgejo as Lanista's account.
struct Api {
    base: String,
    header: String,
    token: String,
    /// Of the sign-in source of all accounts. Forgejo lets such users change neither their name nor their password.
    source: i64,
    agent: ureq::Agent,
    /// No request goes on after this.
    end: Instant,
}

impl Api {
    fn new(address: &str, header: &str, token: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None); // the VM is on a bridge of this server
        Self {
            base: format!("http://{address}"),
            header: header.into(),
            token: token.into(),
            source: 1, // the playbook makes the only one
            agent: config.build().into(),
            end: Instant::now() + SYNC_TIME,
        }
    }

    fn send(&self, request: http::request::Builder, body: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        let time = self.end.saturating_duration_since(Instant::now());
        ensure!(!time.is_zero(), "The Git server takes too long");
        let request = self.agent.configure_request(request.body(body)?);
        let request = request.timeout_global(Some(time.min(REQUEST_TIME)));
        let mut answer = self.agent.run(request.build())?;
        let data = answer.body_mut().with_config().limit(16 << 20);
        let data = data.read_to_vec()?;
        if !answer.status().is_success() {
            let message = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            let message = message["message"].as_str().unwrap_or("").to_owned();
            bail!(
                "The Git server says {}: {message}",
                answer.status().as_u16()
            );
        }
        Ok(data)
    }

    fn call<T: DeserializeOwned + Default>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> anyhow::Result<T> {
        let request = http::Request::builder()
            .method(method)
            .uri(format!("{}/api/v1/{path}", self.base))
            .header("Content-Type", "application/json")
            .header("Authorization", format!("token {}", self.token));
        let body = body.map(serde_json::to_vec).transpose()?;
        let answer = self.send(request, body.unwrap_or_default())?;
        if answer.is_empty() {
            return Ok(T::default());
        }
        let unreadable = "cannot read the answer of the Git server";
        let mut value = serde_json::from_slice(&answer).context(unreadable)?;
        drop_nulls(&mut value);
        serde_json::from_value(value).context(unreadable)
    }

    /// All pages of a list.
    fn all<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<Vec<T>> {
        let mut all = Vec::new();
        for page in 1.. {
            let path = format!("{path}?limit={PAGE}&page={page}");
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
    fn update(&self, account: &Account, user: &User) -> anyhow::Result<()> {
        if account.is_admin == user.is_admin()
            && !account.prohibit_login
            && account.full_name == user.name()
            && account.source_id == self.source
        {
            return Ok(());
        }
        let change =
            json!({"admin": user.is_admin(), "prohibit_login": false, "full_name": user.name()});
        self.patch(&account.login, change)
    }

    fn patch(&self, name: &str, mut change: Value) -> anyhow::Result<()> {
        // Forgejo wants these with every change
        change["source_id"] = self.source.into();
        change["login_name"] = name.into();
        let path = format!("admin/users/{name}");
        self.call::<Value>(Method::PATCH, &path, Some(&change))?;
        Ok(())
    }

    /// Takes away all ways in. A blocked account is not enough: its tokens would still work for Git. The account stays,
    /// because the repositories do.
    fn shut_out(&self, name: &str, account: &Account) -> anyhow::Result<()> {
        // The other order is not possible: a blocked account cannot delete its tokens
        self.delete_tokens(name, |_| true)?;
        self.patch(name, json!({"admin": false, "prohibit_login": true}))?;
        // One that was made in between
        let left: Vec<Named> = self.all(&format!("users/{name}/tokens"))?;
        if !left.is_empty() {
            let open = json!({"admin": account.is_admin, "prohibit_login": false});
            self.patch(name, open)?; // so that the next sync tries again
            bail!("there is a new token");
        }
        Ok(())
    }

    /// As the owner, in the way of the web page: the API does not let an admin do it.
    fn delete_tokens(&self, name: &str, which: impl Fn(&Named) -> bool) -> anyhow::Result<()> {
        let tokens: Vec<Named> = self.all(&format!("users/{name}/tokens"))?;
        for token in tokens.iter().filter(|t| which(t)) {
            let page = "user/settings/applications/tokens/delete";
            let request = http::Request::post(format!("{}/{page}", self.base))
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header(&self.header, name);
            self.send(request, format!("id={}", token.id).into_bytes())?;
        }
        let left: Vec<Named> = self.all(&format!("users/{name}/tokens"))?;
        ensure!(!left.iter().any(which), "a token was not deleted");
        Ok(())
    }

    fn set_teams(
        &self,
        organization: &str,
        managers: &BTreeSet<String>,
        members: &BTreeSet<String>,
    ) -> anyhow::Result<()> {
        let teams: Vec<Named> = self.all(&format!("orgs/{organization}/teams"))?;
        for (name, permission, wanted) in [
            ("managers", "admin", managers),
            ("members", "write", members),
        ] {
            let id = match teams.iter().find(|t| t.name == name) {
                Some(team) => team.id,
                None => {
                    let body = json!({"name": name, "permission": permission, "units": UNITS,
                        "can_create_org_repo": true, "includes_all_repositories": true});
                    let path = format!("orgs/{organization}/teams");
                    self.call::<Named>(Method::POST, &path, Some(&body))?.id
                }
            };
            let has: BTreeSet<String> = self
                .all::<Login>(&format!("teams/{id}/members"))?
                .into_iter()
                .map(|l| l.login.to_lowercase())
                .collect();
            for (method, names) in [
                (Method::DELETE, has.difference(wanted)),
                (Method::PUT, wanted.difference(&has)),
            ] {
                for name in names {
                    let path = format!("teams/{id}/members/{name}");
                    self.call::<Value>(method.clone(), &path, None)?;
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
    }
}
