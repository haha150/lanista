//! The Headscale servers behind the tailnets.
//!
//! Making and removing one needs root (systemd). Everything else goes through its REST API with a key for each tailnet,
//! so the service without rights can do it.

use crate::app::App;
use anyhow::{Context, bail, ensure};
use http::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

// The Makefile reads these two
pub const HEADSCALE_VERSION: &str = "0.29.9";
/// For linux/amd64.
pub const HEADSCALE_SHA256: &str =
    "b40becb5d94675a05fa7ec11a5ccd0c5c92ecaf03aee80afd3b0c05ef1cfe746";

/// The address of this server for the routers of ranges. It is on the loopback interface; routers reach it because the
/// server is their gateway. It has to be a private address, see `plain_http_works`.
pub const HOST_IP: &str = "172.31.255.254";

const UNIT: &str = "etc/systemd/system/lanista-tailnet@.service";

/// The way to the list of relays. In a file of its own, which others can't read: it can have a password.
const WEB_PROXY: &str = "etc/lanista/web-proxy.env";

/// The configuration of a server. Both directories belong to it alone.
pub fn config(listen: &str, url: &str, state_dir: &Path, run_dir: &Path) -> String {
    format!(
        r#"# Managed by Lanista: one tailnet. Changes are overwritten.
server_url: {url:?}
listen_addr: {listen:?}
metrics_listen_addr: ""
grpc_listen_addr: ""
noise: {{private_key_path: {:?}}}
prefixes: {{v4: 100.64.0.0/10, v6: "fd7a:115c:a1e0::/48", allocation: sequential}}
# Devices connect directly when they can. Otherwise Tailscale's public relays pass on the encrypted traffic.
derp:
  server: {{enabled: false}}
  urls: ["https://controlplane.tailscale.com/derpmap/default"]
  auto_update_enabled: true
  update_frequency: 24h
database: {{type: sqlite, sqlite: {{path: {:?}}}}}
dns: {{magic_dns: false, override_local_dns: false, base_domain: tailnet.internal, nameservers: {{global: []}}}}
unix_socket: {:?}
policy: {{mode: database}}
disable_check_updates: true
log: {{level: warn}}
"#,
        state_dir.join("noise.key"),
        state_dir.join("db.sqlite"),
        run_dir.join("hs.sock")
    )
}

fn unit(program: &Path) -> String {
    format!(
        r#"# Managed by Lanista: a tailnet (Headscale). Instance name = tailnet name.
[Unit]
Description=Lanista tailnet %i
After=network-online.target
Wants=network-online.target

[Service]
# the address range routers use ("+": as root)
ExecStartPre=+/sbin/ip address replace {HOST_IP}/32 dev lo
EnvironmentFile=-/{WEB_PROXY}
ExecStart={} -c /etc/lanista/tailnets/%i.yaml serve
DynamicUser=yes
StateDirectory=lanista-tailnets/%i
RuntimeDirectory=lanista-tailnets/%i
Restart=always
RestartSec=3
ProtectHome=yes
PrivateDevices=yes
CapabilityBoundingSet=
SystemCallFilter=@system-service

[Install]
WantedBy=multi-user.target
"#,
        program.display()
    )
}

/// Do the Tailscale programs work reliably with an `http://` address of this server? When they connect again within two
/// minutes, they do not trust plain HTTP and only try HTTPS on port 443, and every attempt starts the two minutes again,
/// so they never come back. They make an exception for private addresses (tailscale: control/ts2021 NewClient,
/// control/controlhttp forceNoise443).
pub fn plain_http_works(host: &str) -> bool {
    host == "localhost"
        || match host.parse::<IpAddr>().map(|a| a.to_canonical()) {
            Ok(IpAddr::V4(a)) => a.is_private() || a.is_loopback(),
            Ok(IpAddr::V6(a)) => a.is_unique_local() || a.is_loopback(),
            Err(_) => false,
        }
}

/// Makes and removes the servers of tailnets. Tests have one without systemd.
pub trait Host {
    /// Returns a key for the API of the new server.
    fn create(&self, name: &str, port: i64, url: &str) -> anyhow::Result<String>;
    /// Not an error when there is none.
    fn remove(&self, name: &str) -> anyhow::Result<()>;
    /// Brings a server to what this version of Lanista expects, and starts it if needed.
    fn repair(&self, name: &str, port: i64, url: &str) -> anyhow::Result<()>;
}

pub struct Systemd<'a> {
    app: &'a App,
    /// `/`, except in tests.
    root: PathBuf,
}

fn run(mut command: Command) -> anyhow::Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().with_context(|| name.clone())?;
    ensure!(
        output.status.success(),
        "{name}: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Loads a program from `url`, unless it is there already, and refuses everything with another checksum.
fn download(url: &str, sha256: &str, path: &Path) -> anyhow::Result<()> {
    if crate::isos::file_sha256(path).is_ok_and(|have| have == sha256) {
        return Ok(());
    }
    let directory = path.parent().context("a path without a directory")?;
    fs::create_dir_all(directory)?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15 * 60)))
        .proxy(lanista_core::web_proxy::for_ureq())
        .tls_config(lanista_core::tls::ureq_config(false))
        .build()
        .new_agent();
    let mut body = agent
        .get(url)
        .call()
        .with_context(|| format!("GET {url}"))?
        .into_body()
        .into_reader();
    let mut file = tempfile::Builder::new()
        .prefix(".download-")
        .tempfile_in(directory)?;
    let (mut hash, mut buffer) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        let n = body.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n])?;
    }
    let got = hex::encode(hash.finalize());
    ensure!(got == sha256, "{url} has checksum {got}, expected {sha256}");
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    file.persist(path)?;
    Ok(())
}

/// Replaces a file so that a crash or power cut leaves the old or the new content, never an empty file. Returns whether
/// the content changed.
fn write_durably(path: &Path, content: &str) -> anyhow::Result<bool> {
    if fs::read(path).is_ok_and(|have| have == content.as_bytes()) {
        return Ok(false);
    }
    let directory = path.parent().context("a path without a directory")?;
    let mut file = tempfile::Builder::new()
        .prefix(".lanista-")
        .tempfile_in(directory)?;
    file.write_all(content.as_bytes())?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    fs::File::open(directory)?.sync_all()?;
    Ok(true)
}

impl<'a> Systemd<'a> {
    pub fn new(app: &'a App) -> Self {
        Self {
            app,
            root: "/".into(),
        }
    }

    fn program(&self) -> PathBuf {
        self.app
            .path(format!("resources/headscale/headscale-{HEADSCALE_VERSION}"))
    }

    fn config_file(&self, name: &str) -> PathBuf {
        self.root.join(format!("etc/lanista/tailnets/{name}.yaml"))
    }

    fn systemctl(&self, args: &[&str]) -> anyhow::Result<()> {
        let mut command = self.app.command("/usr/bin/systemctl");
        command.args(args);
        run(command).map(drop)
    }

    /// Puts Headscale itself, the unit and the configuration in place. Returns whether something changed.
    fn write_files(&self, name: &str, port: i64, url: &str) -> anyhow::Result<bool> {
        let from = format!(
            "https://github.com/juanfont/headscale/releases/download/v{HEADSCALE_VERSION}/headscale_{HEADSCALE_VERSION}_linux_amd64"
        );
        download(&from, HEADSCALE_SHA256, &self.program()).context("getting Headscale")?;
        self.write_settings(name, port, url)
    }

    fn write_settings(&self, name: &str, port: i64, url: &str) -> anyhow::Result<bool> {
        let file = self.config_file(name);
        fs::create_dir_all(file.parent().context("a path without a directory")?)?;
        let content = config(
            &format!("0.0.0.0:{port}"),
            url,
            &Path::new("/var/lib/lanista-tailnets").join(name),
            &Path::new("/run/lanista-tailnets").join(name),
        );
        let config = write_durably(&file, &content)?;
        let unit = write_durably(&self.root.join(UNIT), &unit(&self.program()))?;
        if unit {
            self.systemctl(&["daemon-reload"])?;
        }
        let proxy: String = lanista_core::web_proxy::environment()
            .iter()
            .map(|(name, value)| format!("{name}='{value}'\n"))
            .collect();
        let path = self.root.join(WEB_PROXY);
        let same = fs::read_to_string(&path).unwrap_or_default() == proxy;
        if !same {
            fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&path)?
                .write_all(proxy.as_bytes())?;
        }
        Ok(config || unit || !same)
    }

    fn start(&self, name: &str, changed: bool) -> anyhow::Result<()> {
        let unit = format!("lanista-tailnet@{name}");
        self.systemctl(&["enable", &unit])?;
        if changed {
            tracing::info!("tailnet {name}: settings updated, restarting it");
        }
        self.systemctl(&[if changed { "restart" } else { "start" }, &unit])
    }
}

/// Makes a key for the API of a server that runs on this computer.
pub fn new_api_key(program: &Path, config: &Path) -> anyhow::Result<String> {
    let mut command = Command::new(program);
    command.arg("-c").arg(config);
    command.args(["apikeys", "create", "-e", "87600h", "-o", "json"]);
    serde_json::from_str::<String>(&run(command)?)
        .ok()
        .filter(|key| !key.is_empty())
        .context("unexpected output of headscale apikeys create")
}

impl Host for Systemd<'_> {
    fn create(&self, name: &str, port: i64, url: &str) -> anyhow::Result<String> {
        self.write_files(name, port, url)?;
        self.systemctl(&["enable", "--now", &format!("lanista-tailnet@{name}")])?;
        let mut tries = 0;
        loop {
            // The socket appears shortly after the start
            match new_api_key(&self.program(), &self.config_file(name)) {
                Ok(key) => return Ok(key),
                Err(e) if tries == 29 => {
                    return Err(e.context("the tailnet server did not start"));
                }
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
            tries += 1;
        }
    }

    fn remove(&self, name: &str) -> anyhow::Result<()> {
        // The name becomes a part of the paths below
        ensure!(
            crate::tailnets::is_name(name),
            "invalid tailnet name {name:?}"
        );
        let file = self.config_file(name);
        if let Err(e) = self.systemctl(&["disable", "--now", &format!("lanista-tailnet@{name}")])
            && file.exists()
        {
            return Err(e);
        }
        let gone = |result: std::io::Result<()>| match result {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            other => other,
        };
        // DynamicUser keeps the state in /var/lib/private, with a link from /var/lib
        let private = self.root.join("var/lib/private/lanista-tailnets");
        gone(fs::remove_dir_all(private.join(name)))?;
        let public = self.root.join("var/lib/lanista-tailnets").join(name);
        if public.is_symlink() {
            fs::remove_file(public)?;
        } else {
            gone(fs::remove_dir_all(public))?;
        }
        Ok(gone(fs::remove_file(file))?)
    }

    fn repair(&self, name: &str, port: i64, url: &str) -> anyhow::Result<()> {
        let changed = self.write_files(name, port, url)?;
        self.start(name, changed)
    }
}

/// Talks to the REST API of one server.
#[derive(Clone)]
pub struct Client {
    base: String,
    key: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub given_name: String,
    pub user: User,
    pub tags: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub online: bool,
    pub last_seen: String,
    pub approved_routes: Vec<String>,
    pub available_routes: Vec<String>,
}

impl Client {
    pub fn new(port: i64, key: String) -> Self {
        Self {
            base: format!("http://127.0.0.1:{port}"),
            key,
        }
    }

    /// `name` is the field with the answer.
    pub fn call<T: DeserializeOwned + Default>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        name: &str,
    ) -> anyhow::Result<T> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .proxy(None) // it is on this computer
            .build()
            .new_agent();
        let request = http::Request::builder()
            .method(method)
            .uri(format!("{}/api/v1/{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json");
        let answer = match body {
            Some(body) => agent.run(request.body(body.to_string())?),
            None => agent.run(request.body(())?),
        };
        let mut answer = answer.context("the tailnet server does not answer")?;
        let content = answer
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_to_vec()?;
        let value = serde_json::from_slice::<Value>(&content);
        if answer.status() != 200 {
            match value.as_ref().ok().and_then(|v| v["message"].as_str()) {
                Some(message) if !message.is_empty() => bail!("tailnet server: {message}"),
                _ => bail!("tailnet server: {}", answer.status()),
            }
        }
        if name.is_empty() {
            return Ok(T::default());
        }
        let mut value = value?[name].take();
        if value.is_null() {
            return Ok(T::default());
        }
        crate::http::drop_nulls(&mut value);
        Ok(serde_json::from_value(value)?)
    }

    fn change(&self, method: Method, path: &str, body: Option<&Value>) -> anyhow::Result<()> {
        self.call::<Value>(method, path, body, "").map(drop)
    }

    pub fn users(&self) -> anyhow::Result<Vec<User>> {
        self.call(Method::GET, "user", None, "users")
    }

    /// Returns the ID of a user, who is added when needed.
    pub fn ensure_user(&self, name: &str) -> anyhow::Result<String> {
        if let Some(user) = self.users()?.into_iter().find(|u| u.name == name) {
            return Ok(user.id);
        }
        let user: User = self.call(Method::POST, "user", Some(&json!({"name": name})), "user")?;
        Ok(user.id)
    }

    pub fn delete_user(&self, id: &str) -> anyhow::Result<()> {
        self.change(Method::DELETE, &format!("user/{id}"), None)
    }

    pub fn nodes(&self) -> anyhow::Result<Vec<Node>> {
        self.call(Method::GET, "node", None, "nodes")
    }

    pub fn delete_node(&self, id: &str) -> anyhow::Result<()> {
        self.change(Method::DELETE, &format!("node/{id}"), None)
    }

    pub fn set_policy(&self, policy: &str) -> anyhow::Result<()> {
        self.change(Method::PUT, "policy", Some(&json!({"policy": policy})))
    }

    /// Makes a key that works once, within an hour. With tags, the device belongs to nobody.
    pub fn join_key(&self, user_id: &str, tags: &[String]) -> anyhow::Result<String> {
        #[derive(Default, Deserialize, Serialize)]
        #[serde(default)]
        struct Key {
            key: String,
        }
        let end = chrono::Utc::now() + chrono::TimeDelta::hours(1);
        let body = json!({
            "user": user_id, "reusable": false, "aclTags": tags,
            "expiration": end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
        let key: Key = self.call(Method::POST, "preauthkey", Some(&body), "preAuthKey")?;
        ensure!(!key.key.is_empty(), "the tailnet server returned no key");
        Ok(key.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use std::net::TcpListener;

    #[test]
    fn a_wrong_checksum_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let answer =
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 8\r\n\r\ntampered";
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/bin");
        let e = download(&url, &"0".repeat(64), &path).unwrap_err();
        assert!(e.to_string().contains("has checksum"), "{e:#}");
        assert_eq!(fs::read_dir(dir.path().join("sub")).unwrap().count(), 0);
        let right = lanista_core::crypto::sha256_hex(b"tampered");
        download(&url, &right, &path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o755
        );
        download("http://127.0.0.1:1", &right, &path).unwrap(); // it is there
    }

    #[test]
    fn files_change_completely() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.yaml");
        for (content, changed) in [("a", true), ("a", false), ("b", true)] {
            assert_eq!(write_durably(&path, content).unwrap(), changed);
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn where_plain_http_works() {
        for (host, works) in [
            ("192.168.1.5", true),
            ("10.0.2.15", true),
            (HOST_IP, true),
            ("127.0.0.1", true),
            ("localhost", true),
            ("fd00::1", true),
            ("192.0.2.254", false),
            ("198.51.100.1", false),
            ("8.8.8.8", false),
            ("vpn.example.com", false),
            ("100.64.0.1", false),
            ("2001:db8::1", false),
        ] {
            assert_eq!(plain_http_works(host), works, "{host}");
        }
    }

    #[test]
    fn services() {
        let t = testing::app("");
        t.program("systemctl", r#"echo "$*" >> "${0%/*}/calls""#);
        let calls = || {
            let path = t.path("programs/calls");
            let text = fs::read_to_string(&path).unwrap_or_default();
            let _ = fs::remove_file(path);
            text
        };
        let host = Systemd {
            app: &t,
            root: t.path("root"),
        };
        fs::create_dir_all(t.path("root/etc/systemd/system")).unwrap();
        let set = |url: &str| {
            let changed = host.write_settings("team", 8480, url).unwrap();
            host.start("team", changed).unwrap();
            calls()
        };
        let unit = "lanista-tailnet@team";
        assert_eq!(
            set("http://a"),
            format!("daemon-reload\nenable {unit}\nrestart {unit}\n")
        );
        assert_eq!(set("http://a"), format!("enable {unit}\nstart {unit}\n"));
        assert_eq!(set("http://b"), format!("enable {unit}\nrestart {unit}\n"));
        let config = fs::read_to_string(host.config_file("team")).unwrap();
        let config = crate::range_config::parse(config.as_bytes()).unwrap();
        assert_eq!(config["server_url"], "http://b");
        assert_eq!(config["listen_addr"], "0.0.0.0:8480");
        assert_eq!(
            config["database"]["sqlite"]["path"],
            "/var/lib/lanista-tailnets/team/db.sqlite"
        );

        let state = t.path("root/var/lib/private/lanista-tailnets/team");
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(t.path("root/var/lib/lanista-tailnets")).unwrap();
        let link = t.path("root/var/lib/lanista-tailnets/team");
        std::os::unix::fs::symlink(&state, &link).unwrap();
        host.remove("team").unwrap();
        assert_eq!(calls(), format!("disable --now {unit}\n"));
        assert!(!state.exists() && !link.is_symlink() && !host.config_file("team").exists());
        host.remove("team").unwrap();
        assert!(host.remove("../team").is_err());
    }
}
