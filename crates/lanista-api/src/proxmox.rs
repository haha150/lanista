//! What Lanista does in Proxmox: users, tokens, pools and rights, and finding VMs.

use crate::app::App;
use crate::http::{ApiError, Ctx, fail};
use crate::models::Range;
use crate::programs::{check, run};
use anyhow::{Context, bail, ensure};
use http::StatusCode;
use lanista_core::Proxmox;
use lanista_core::proxmox::{PveError, Resource, Vm};
use serde::Deserialize;
use std::io::Write;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PVEUM: &str = "/usr/sbin/pveum";
const TOKEN: &str = "lanista-token";
const TOKEN_COMMENT: &str = "Lanista Token - Do not modify or delete";
pub const CREATED_BY: &str = "Created by Lanista";

fn root(app: &App) -> anyhow::Result<Proxmox> {
    app.root_proxmox()
        .context("unable to create proxmox client")
}

/// Proxmox with the rights of the user the request is for.
pub fn client_for_user(ctx: &Ctx) -> Result<Proxmox, ApiError> {
    if let Some(client) = ctx.proxmox.get() {
        return Ok(client.clone());
    }
    let client = ctx.app.proxmox_for(ctx.user()?).map_err(|e| {
        tracing::error!("cannot decrypt the Proxmox token: {e:#}");
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unable to decrypt proxmox token secret",
        )
    })?;
    Ok(ctx.proxmox.get_or_init(|| client).clone())
}

/// Changes the password of a user of the system. The API cannot do this with a token, only `pveum` can.
pub fn set_system_password(
    app: &App,
    username: &str,
    realm: &str,
    password: &str,
) -> anyhow::Result<()> {
    ensure!(realm == "pam", "only PAM realm is supported for now");
    // The password goes to the standard input: everybody can see the arguments of a program
    let set = || -> anyhow::Result<()> {
        let mut child = app
            .command(PVEUM)
            .args(["passwd", &format!("{username}@{realm}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context("no standard input")?;
        let written = { input }.write_all(format!("{password}\n{password}\n").as_bytes());
        check(child.wait()?)?;
        Ok(written?)
    };
    set().context("unable to set proxmox system password")
}

pub fn create_pool(app: &App, name: &str) -> anyhow::Result<()> {
    root(app)?
        .create_pool(name, CREATED_BY)
        .context("unable to create pool")
}

/// Not an error when there is no such pool.
pub fn remove_pool(app: &App, name: &str) -> anyhow::Result<()> {
    let proxmox = root(app)?;
    match proxmox.pool(name, "") {
        Err(e) if pool_is_missing(&e) => return Ok(()),
        found => found.context("unable to get pool object")?,
    };
    proxmox.delete_pool(name).context("unable to delete pool")
}

fn pool_is_missing(e: &PveError) -> bool {
    e.is_not_found() || matches!(e, PveError::Other(text) if text == "pool not found")
}

pub fn pool_exists(app: &App, name: &str) -> bool {
    let pools = root(app).and_then(|p| p.pools().context("unable to get proxmox pools"));
    match pools {
        Ok(pools) => pools.iter().any(|p| p.poolid == name),
        Err(e) => {
            tracing::error!("{e:#}");
            false
        }
    }
}

/// Returns the ID and the secret of a new API token.
pub fn create_user_token(
    app: &App,
    username: &str,
    realm: &str,
    password: &str,
) -> anyhow::Result<(String, String)> {
    let config = app.config();
    let user = format!("{username}@{realm}");
    let insecure = config.proxmox_invalid_cert;
    let proxmox = Proxmox::with_password(&config.proxmox_url, insecure, &user, password);
    if let Err(e) = proxmox.user(&user) {
        tracing::error!("Failed to retrieve created user {user}: {e}");
        bail!("failed to retrieve created user");
    }
    let create = || proxmox.create_token(&user, TOKEN, TOKEN_COMMENT);
    match create() {
        Err(e) if e.to_string().contains("already exists") => {
            // Nobody knows its secret any more
            run(app
                .command(PVEUM)
                .args(["user", "token", "del", &user, TOKEN]))
            .context("unable to remove existing API token")?;
            create()
        }
        other => other,
    }
    .context("failed to create API token")
}

pub fn create_root_token(app: &App) -> anyhow::Result<(String, String)> {
    #[derive(Deserialize)]
    struct New {
        #[serde(rename = "full-tokenid")]
        id: String,
        value: String,
    }
    let pveum = |arguments: &[&str]| run(app.command(PVEUM).args(arguments));
    let create = || {
        let mut add = vec!["user", "token", "add", "root@pam", TOKEN, "-privsep", "0"];
        add.extend(["-comment", TOKEN_COMMENT, "--output-format", "json"]);
        pveum(&add)
    };
    let created = match create() {
        Err(e) if e.output.contains("already exists") => {
            pveum(&["user", "token", "del", "root@pam", TOKEN])
                .context("unable to remove existing root API token")?;
            create()
        }
        other => other,
    };
    let text = created
        .map_err(|e| anyhow::anyhow!("unable to create root API token: {e} |{}|", e.output))?;
    let new: New = serde_json::from_str(&text).context("unable to unmarshal token response")?;
    Ok((new.id, new.value))
}

/// Gives or takes the rights on the pool of a range and, on a cluster, on its network.
/// `who` is `("users", "jd@pam")` or `("groups", "red")`.
fn change_access(app: &App, who: (&str, &str), range: &Range, revoke: bool) -> anyhow::Result<()> {
    let proxmox = root(app)?;
    let (network_error, pool_error) = if who.0 == "users" {
        (
            "unable to set SDN permissions for user",
            "unable to set pool permissions for user",
        )
    } else {
        let text = "unable to set permissions for group";
        (text, text)
    };
    if app.use_sdn() {
        let zone = crate::sdn::zone(app);
        let path = format!("/sdn/zones/{zone}/r{}", range.range_number());
        proxmox
            .update_acl(&path, "PVESDNUser", who, revoke)
            .context(network_error)?;
    }
    let (path, roles) = (
        format!("/pool/{}", range.range_id()),
        "PVEVMAdmin,PVESDNAdmin,PVEPoolUser",
    );
    proxmox
        .update_acl(&path, roles, who, revoke)
        .context(pool_error)
}

pub fn grant_user_access(
    app: &App,
    username: &str,
    realm: &str,
    range: &Range,
) -> anyhow::Result<()> {
    change_access(app, ("users", &format!("{username}@{realm}")), range, false)
}

pub fn revoke_user_access(
    app: &App,
    username: &str,
    realm: &str,
    range: &Range,
) -> anyhow::Result<()> {
    change_access(app, ("users", &format!("{username}@{realm}")), range, true)
}

pub fn grant_group_access(app: &App, group: &str, range: &Range) -> anyhow::Result<()> {
    change_access(app, ("groups", group), range, false)
}

pub fn revoke_group_access(app: &App, group: &str, range: &Range) -> anyhow::Result<()> {
    change_access(app, ("groups", group), range, true)
}

pub fn create_group(app: &App, name: &str) -> anyhow::Result<()> {
    ensure!(
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)),
        "group name must be alphanumeric, hyphens, and underscores only"
    );
    root(app)?
        .create_group(name, CREATED_BY)
        .context("unable to create group")
}

/// Not an error when there is no such group.
pub fn remove_group(app: &App, name: &str) -> anyhow::Result<()> {
    let proxmox = root(app)?;
    let exists = proxmox.group_exists(name);
    if !exists.context("unable to get group object")? {
        return Ok(());
    }
    proxmox.delete_group(name).context("unable to delete group")
}

pub fn add_to_group(app: &App, username: &str, realm: &str, group: &str) -> anyhow::Result<()> {
    change_groups(app, username, realm, |groups| {
        if !groups.iter().any(|g| g == group) {
            groups.push(group.into());
        }
    })
    .context("unable to add user to group")
}

pub fn remove_from_group(
    app: &App,
    username: &str,
    realm: &str,
    group: &str,
) -> anyhow::Result<()> {
    change_groups(app, username, realm, |groups| groups.retain(|g| g != group))
        .context("unable to remove user from group")
}

fn change_groups(
    app: &App,
    username: &str,
    realm: &str,
    change: impl FnOnce(&mut Vec<String>),
) -> anyhow::Result<()> {
    // Proxmox takes only the whole list, so two changes at once would lose one
    static ONE_AT_A_TIME: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock();
    let (proxmox, id) = (root(app)?, format!("{username}@{realm}"));
    let mut user = proxmox.user(&id).context("unable to get user object")?;
    change(&mut user.groups);
    Ok(proxmox.update_user(&id, &user)?)
}

/// Not an error when there is no such user.
pub fn remove_user(app: &App, username: &str, realm: &str) -> anyhow::Result<()> {
    let (proxmox, id) = (root(app)?, format!("{username}@{realm}"));
    match proxmox.user(&id) {
        Err(e) if e.is_not_found() || e.to_string().contains("no such user") => return Ok(()),
        found => found.context("unable to get user object")?,
    };
    proxmox.delete_user(&id).context("unable to delete user")
}

/// A VM by its ID, on whatever node it is.
pub fn find_vm(proxmox: &Proxmox, vmid: i64) -> anyhow::Result<Vm> {
    let all = proxmox.resources("vm")?;
    let found = all.iter().find(|r| r.vmid == vmid);
    let found = found.with_context(|| format!("VMID {vmid} not found in cluster"))?;
    Ok(proxmox.vm(&found.node, vmid)?)
}

/// The node of a VM. `None` when there is no VM with this name.
pub fn node_of_vm_named(proxmox: &Proxmox, name: &str) -> anyhow::Result<Option<String>> {
    let all = proxmox.resources("vm")?;
    Ok(all.into_iter().find(|r| r.name == name).map(|r| r.node))
}

/// The VMs in a pool without templates. The same request asks Proxmox only once.
pub fn vms_for_pool(ctx: &Ctx, pool: &str) -> anyhow::Result<Arc<Vec<Resource>>> {
    if let Some(vms) = ctx.pools.lock().get(pool) {
        return Ok(vms.clone());
    }
    let vms = Arc::new(read_vms_for_pool(&client_for_user(ctx)?, pool)?);
    ctx.pools.lock().insert(pool.into(), vms.clone());
    Ok(vms)
}

/// Like `vms_for_pool`, always asks Proxmox.
pub fn read_vms_for_pool(proxmox: &Proxmox, pool: &str) -> anyhow::Result<Vec<Resource>> {
    let pool = proxmox
        .pool(pool, "qemu")
        .context("unable to get pool by ID")?;
    Ok(vms_in(pool.members))
}

fn vms_in(members: Vec<Resource>) -> Vec<Resource> {
    members
        .into_iter()
        .filter(|m| m.r#type == "qemu" && !m.template)
        .collect()
}

/// Waits until a pool has no VMs any more, or is gone.
pub fn wait_for_pool_empty(proxmox: &Proxmox, pool: &str, max: Duration) -> anyhow::Result<()> {
    let end = Instant::now() + max;
    loop {
        match proxmox.pool(pool, "qemu").map(|p| vms_in(p.members)) {
            Ok(vms) if vms.is_empty() => return Ok(()),
            Ok(_) => {}
            Err(e) if pool_is_missing(&e) => return Ok(()),
            Err(e) => return Err(e).context("unable to get pool by ID while waiting for empty"),
        }
        let left = end.saturating_duration_since(Instant::now());
        ensure!(
            !left.is_zero(),
            "timeout waiting for pool {pool} to be empty"
        );
        std::thread::sleep(left.min(Duration::from_secs(5)));
    }
}

/// A Proxmox for tests that answers as a function says.
#[cfg(test)]
pub mod pretend {
    use crate::app::testing::{self, TestApp};
    use parking_lot::Mutex;
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    pub struct Pretend {
        pub url: String,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl Pretend {
        /// The requests so far that change something: `PUT /access/acl {"path":…}`.
        pub fn changes(&self) -> Vec<String> {
            let all = self.requests.lock();
            all.iter()
                .filter(|r| !r.starts_with("GET"))
                .cloned()
                .collect()
        }

        /// The service that runs as root, with this Proxmox and a ROOT user.
        pub fn root_app(&self, config: &str) -> TestApp {
            let t = testing::root_app(&format!("proxmox_url: {}\n{config}", self.url));
            t.user("ROOT", 1, true);
            t
        }

        pub fn app(&self, config: &str) -> TestApp {
            let t = testing::app(&format!("proxmox_url: {}\n{config}", self.url));
            t.user("ROOT", 1, true);
            t
        }
    }

    /// `answer` gets `GET /pools` and the body, and returns the data or the text of an error (status 500). Paths are
    /// those below `/api2/json`. Signing in always works, and so do tasks, except those of a user `FAILED_the_reason`.
    pub fn start(
        answer: impl Fn(&str, &Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Pretend {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (log, answer) = (requests.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, answer) = (log.clone(), answer.clone());
                std::thread::spawn(move || serve(stream, &log, &*answer));
            }
        });
        Pretend { url, requests }
    }

    fn serve(
        mut stream: TcpStream,
        log: &Mutex<Vec<String>>,
        answer: &dyn Fn(&str, &Value) -> Result<Value, String>,
    ) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut lines, mut length) = (Vec::new(), 0);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
            lines.push(line);
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let mut words = lines[0].split(' ');
        let (method, path) = (words.next().unwrap(), words.next().unwrap());
        let what = format!("{method} {}", path.strip_prefix("/api2/json").unwrap());
        let result = if what == "POST /access/ticket" {
            Ok(json!({"ticket": "T", "CSRFPreventionToken": "C"}))
        } else if what.contains("/tasks/") {
            let user = what.split(':').nth(7).unwrap_or_default();
            let result = match user.strip_prefix("FAILED_") {
                Some(reason) => reason.replace('_', " "),
                None => "OK".into(),
            };
            Ok(json!({"status": "stopped", "exitstatus": result}))
        } else {
            let text = if body.is_null() {
                what.clone()
            } else {
                format!("{what} {body}")
            };
            log.lock().push(text);
            answer(&what, &body)
        };
        let (status, body) = match result {
            Ok(data) => ("200 OK".into(), json!({ "data": data }).to_string()),
            Err(e) => (format!("500 {e}"), json!({"data": null}).to_string()),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn things_that_are_gone_are_removed() {
        let pve = pretend::start(|what, _| {
            Err(match what {
                "GET /pools/?poolid=JD" => "pool 'JD' does not exist",
                "GET /access/users/jd@pam" => "no such user ('jd@pam')",
                _ => "something else",
            }
            .into())
        });
        let t = pve.app("");
        remove_pool(&t, "JD").unwrap();
        remove_user(&t, "jd", "pam").unwrap();
        let e = remove_pool(&t, "XX").unwrap_err();
        assert_eq!(
            format!("{e:#}"),
            "unable to get pool object: 500 something else"
        );
        assert!(!pool_exists(&t, "JD"));
        assert!(pve.changes().is_empty());
    }

    #[test]
    fn access() {
        let pve = pretend::start(|_, _| Ok(json!(null)));
        let t = pve.app("sdn_zone: z\n");
        let range = t.range("JD", 7);
        grant_user_access(&t, "jd", "pam", &range).unwrap();
        t.set_use_sdn(true);
        revoke_group_access(&t, "red", &range).unwrap();
        let changes = pve.changes();
        assert_eq!(changes.len(), 3);
        assert!(changes[0].contains(r#""path":"/pool/JD""#) && !changes[0].contains("delete"));
        assert!(changes[1].contains(r#""path":"/sdn/zones/z/r7""#));
        assert!(changes[2].contains(r#""groups":"red""#) && changes[2].contains(r#""delete":1"#));
        assert!(create_group(&t, "a b").is_err() && create_group(&t, "").is_err());
    }

    #[test]
    fn an_old_token_is_replaced() {
        let pve = pretend::start({
            let tries = std::sync::atomic::AtomicUsize::new(0);
            move |what, _| match what {
                "GET /access/users/jd@pam" => Ok(json!({"enable": 1})),
                _ if tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 => {
                    Err("Token already exists.".into())
                }
                _ => Ok(json!({"full-tokenid": "jd@pam!lanista-token", "value": "s"})),
            }
        });
        let t = pve.app("");
        let log = t.dir.path().join("log");
        t.program("pveum", &format!("echo \"$@\" >> {}", log.display()));
        let token = create_user_token(&t, "jd", "pam", "pw").unwrap();
        assert_eq!(token, ("jd@pam!lanista-token".into(), "s".into()));
        assert_eq!(
            std::fs::read_to_string(log).unwrap(),
            "user token del jd@pam lanista-token\n"
        );
    }

    #[test]
    fn root_token() {
        let t = crate::app::testing::app("");
        let old = t.dir.path().join("old");
        std::fs::write(&old, "").unwrap();
        t.program(
            "pveum",
            &format!(
                "old={}\ncase $3 in\ndel) rm $old;;\nadd) [ -e $old ] && {{ echo 'Token already exists.' >&2; exit 255; }}\n\
                 echo 'perl: warning' >&2; echo '{{\"full-tokenid\":\"root@pam!lanista-token\",\"value\":\"v\"}}';;\nesac",
                old.display()
            ),
        );
        assert_eq!(create_root_token(&t).unwrap().1, "v");
        t.program("pveum", "echo no; exit 2");
        assert_eq!(
            create_root_token(&t).unwrap_err().to_string(),
            "unable to create root API token: exit status 2 |no\n|"
        );
    }

    #[test]
    fn the_password_is_not_an_argument() {
        let t = crate::app::testing::app("");
        let log = t.dir.path().join("log");
        t.program(
            "pveum",
            &format!("echo \"$@\" > {0}; cat >> {0}", log.display()),
        );
        set_system_password(&t, "jd", "pam", "a 'b\" $c").unwrap();
        assert_eq!(
            std::fs::read_to_string(log).unwrap(),
            "passwd jd@pam\na 'b\" $c\na 'b\" $c\n"
        );
        t.program("pveum", "exit 3");
        let e = set_system_password(&t, "jd", "pam", "x").unwrap_err();
        assert_eq!(
            format!("{e:#}"),
            "unable to set proxmox system password: exit status 3"
        );
        assert!(set_system_password(&t, "jd", "pve", "x").is_err());
    }

    #[test]
    fn vms_without_templates() {
        let pve = pretend::start(|what, _| match what {
            "GET /pools/?poolid=JD&type=qemu" => Ok(json!([{"poolid": "JD", "members": [
                {"type": "qemu", "vmid": 100, "name": "a"}, {"type": "qemu", "vmid": 101, "template": 1},
                {"type": "storage"}]}])),
            "GET /pools/?poolid=T&type=qemu" => {
                Ok(json!([{"members": [{"type": "qemu", "template": 1}]}]))
            }
            "GET /cluster/resources?type=vm" => {
                Ok(json!([{"vmid": 100, "name": "a", "node": "n2"}]))
            }
            _ => Err("pool 'X' does not exist".into()),
        });
        let t = pve.app("");
        let p = t.root_proxmox().unwrap();
        assert_eq!(read_vms_for_pool(&p, "JD").unwrap().len(), 1);
        assert_eq!(node_of_vm_named(&p, "a").unwrap().as_deref(), Some("n2"));
        assert_eq!(node_of_vm_named(&p, "b").unwrap(), None);
        assert_eq!(
            find_vm(&p, 7).err().unwrap().to_string(),
            "VMID 7 not found in cluster"
        );
        wait_for_pool_empty(&p, "T", Duration::ZERO).unwrap();
        wait_for_pool_empty(&p, "X", Duration::ZERO).unwrap();
        assert!(wait_for_pool_empty(&p, "JD", Duration::ZERO).is_err());
    }
}
