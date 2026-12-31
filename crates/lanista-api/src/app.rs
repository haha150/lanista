//! What lives as long as the server.

use crate::models::{Table, User};
use anyhow::Context;
use lanista_core::{Config, Db, Proxmox, Scheduler, crypto};
use parking_lot::{Mutex, RwLock};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Where Lanista is installed. Use `App::path`, so that tests can work somewhere else.
pub const INSTALL_PATH: &str = "/opt/lanista";

pub struct App {
    pub db: Db,
    /// With the commit: `v1.0.0+abc1234`.
    pub version: String,
    /// The service that runs as root (`lanista-admin`), or the one everybody talks to?
    pub is_root: bool,
    pub scheduler: Scheduler,
    root: PathBuf,
    /// In tests, programs come from here.
    programs: Option<PathBuf>,
    config: RwLock<LoadedConfig>,
    use_sdn: AtomicBool,
    root_proxmox: Mutex<Option<Proxmox>>,
    states: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

struct LoadedConfig {
    config: Arc<Config>,
    modified: Option<SystemTime>,
    checked: Instant,
}

impl App {
    /// Opens the database and reads the configuration in `root`, normally `INSTALL_PATH`.
    pub fn open(root: &Path, version: &str) -> anyhow::Result<Arc<Self>> {
        let config = Config::load(&root.join("config.yml"))?;
        let db = Db::open(Path::new(&config.data_directory)).context("cannot open the database")?;
        Ok(Arc::new(Self::new(
            db,
            config,
            root,
            version,
            nix::unistd::geteuid().is_root(),
            None,
        )))
    }

    fn new(
        db: Db,
        config: Config,
        root: &Path,
        version: &str,
        is_root: bool,
        programs: Option<PathBuf>,
    ) -> Self {
        let modified = modified(&root.join("config.yml"));
        Self {
            db,
            version: version.into(),
            is_root,
            scheduler: Scheduler::new(),
            root: root.into(),
            programs,
            config: RwLock::new(LoadedConfig {
                config: Arc::new(config),
                modified,
                checked: Instant::now(),
            }),
            use_sdn: AtomicBool::new(false),
            root_proxmox: Mutex::new(None),
            states: Mutex::default(),
        }
    }

    /// The configuration. Changes to the file count after a second at the latest.
    pub fn config(&self) -> Arc<Config> {
        {
            let loaded = self.config.read();
            if loaded.checked.elapsed() < Duration::from_secs(1) {
                return loaded.config.clone();
            }
        }
        let mut loaded = self.config.write();
        loaded.checked = Instant::now();
        let path = self.root.join("config.yml");
        let modified = modified(&path);
        if modified != loaded.modified {
            loaded.modified = modified;
            match Config::load(&path) {
                Ok(c) => {
                    tracing::info!("Configuration reloaded from file");
                    loaded.config = Arc::new(c);
                }
                Err(e) => tracing::error!("Error reloading config: {e:#}"),
            }
        }
        loaded.config.clone()
    }

    /// A path below the installation: `app.path("ranges/JD")`.
    pub fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        debug_assert!(relative.as_ref().is_relative());
        self.root.join(relative)
    }

    /// A program of the system, given with its full path. Tests replace it with one of their own.
    pub fn command(&self, program: &str) -> Command {
        let mut command = match (&self.programs, Path::new(program).file_name()) {
            (Some(directory), Some(name)) => Command::new(directory.join(name)),
            _ => Command::new(program),
        };
        command.envs(lanista_core::web_proxy::environment());
        // Also for Packer, which starts Ansible
        if self.programs.is_none()
            && let Some(ansible) = lanista_core::ansible::newer()
        {
            lanista_core::ansible::use_from(&mut command, &ansible);
        }
        command
    }

    /// A file of the system outside the installation, for example `/etc/network/interfaces`. In tests it is below
    /// `host/` in the test directory.
    pub fn host_path(&self, path: &str) -> PathBuf {
        match self.programs {
            Some(_) => self.root.join("host").join(path.trim_start_matches('/')),
            None => path.into(),
        }
    }

    /// Does Proxmox run as a cluster, so that ranges use its software-defined networks?
    pub fn use_sdn(&self) -> bool {
        self.use_sdn.load(Ordering::Relaxed)
    }

    pub fn set_use_sdn(&self, yes: bool) {
        self.use_sdn.store(yes, Ordering::Relaxed);
    }

    /// What a module keeps between requests: `app.state::<Tickets>()`. It is made with `default()` at the first use.
    pub fn state<T: Any + Send + Sync + Default>(&self) -> Arc<T> {
        let mut states = self.states.lock();
        let state = states
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Arc::new(T::default()));
        state
            .clone()
            .downcast()
            .unwrap_or_else(|_| unreachable!("the key is the type"))
    }

    /// Proxmox with all rights.
    pub fn root_proxmox(&self) -> anyhow::Result<Proxmox> {
        let mut cached = self.root_proxmox.lock();
        if let Some(p) = &*cached {
            return Ok(p.clone());
        }
        let root =
            User::find(&self.db, "userID", "ROOT").context("unable to get root user object")?;
        let root = root.context("unable to get root user object: there is none")?;
        let proxmox = self
            .proxmox_for(&root)
            .context("unable to decrypt proxmox token secret for root user")?;
        Ok(cached.insert(proxmox).clone())
    }

    /// Proxmox with the rights of a user.
    pub fn proxmox_for(&self, user: &User) -> anyhow::Result<Proxmox> {
        let config = self.config();
        let secret = crypto::decrypt(user.proxmox_token_secret(), &config.database_encryption_key)?;
        Ok(Proxmox::with_token(
            &config.proxmox_url,
            config.proxmox_invalid_cert,
            user.proxmox_token_id(),
            &secret,
        ))
    }

    /// Encrypts a secret for the database.
    pub fn encrypt(&self, text: &str) -> anyhow::Result<String> {
        anyhow::ensure!(!text.is_empty(), "there is nothing to encrypt");
        crypto::encrypt(text, &self.config().database_encryption_key)
    }

    pub fn decrypt(&self, encrypted: &str) -> anyhow::Result<String> {
        anyhow::ensure!(!encrypted.is_empty(), "there is nothing to decrypt");
        crypto::decrypt(encrypted, &self.config().database_encryption_key)
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// A server without Proxmox in a temporary directory, for tests.
#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::models::Range;
    use axum::body::Body;
    use http::{Method, Request, StatusCode};
    use serde_json::Value;
    use std::os::unix::fs::PermissionsExt;

    pub struct TestApp {
        pub app: Arc<App>,
        pub dir: tempfile::TempDir,
        runtime: tokio::runtime::Runtime,
    }

    impl std::ops::Deref for TestApp {
        type Target = Arc<App>;
        fn deref(&self) -> &Arc<App> {
            &self.app
        }
    }

    /// The service of everybody. `config` is the text of config.yml.
    pub fn app(config: &str) -> TestApp {
        start(config, false)
    }

    /// The service that runs as root.
    pub fn root_app(config: &str) -> TestApp {
        start(config, true)
    }

    fn start(config: &str, is_root: bool) -> TestApp {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.yml"), config).unwrap();
        std::fs::create_dir(dir.path().join("programs")).unwrap();
        let config = Config::load(&dir.path().join("config.yml")).unwrap();
        let db = Db::open(&dir.path().join("db")).unwrap();
        let app = App::new(
            db,
            config,
            dir.path(),
            "v0.0.0-test",
            is_root,
            Some(dir.path().join("programs")),
        );
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        TestApp {
            app: Arc::new(app),
            dir,
            runtime,
        }
    }

    impl TestApp {
        /// Adds a user with a default range of the same name, and returns the user and the API key.
        pub fn user(&self, id: &str, number: i64, admin: bool) -> (User, String) {
            let range = self.range(id, number);
            let key = crypto::new_api_key(id);
            let mut user = User::create();
            user.set("userID", id)
                .set("name", id)
                .set("userNumber", number)
                .set("isAdmin", admin);
            user.set("email", format!("{id}@example.com"))
                .set("defaultRangeID", id);
            user.set("proxmoxUsername", id.to_lowercase())
                .set("proxmoxRealm", "pam");
            user.set(
                "proxmoxTokenID",
                format!("{}@pam!lanista-token", id.to_lowercase()),
            );
            user.set("proxmoxTokenSecret", self.app.encrypt("secret").unwrap());
            user.set("password", crypto::hash_api_key("password").unwrap());
            user.set("hashedAPIKey", crypto::hash_api_key(&key).unwrap());
            user.add_to("ranges", range.id());
            self.app.db.save(&mut user).unwrap();
            (user, key)
        }

        pub fn range(&self, id: &str, number: i64) -> Range {
            let mut range = Range::create();
            range
                .set("rangeID", id)
                .set("name", id)
                .set("rangeNumber", number);
            self.app.db.save(&mut range).unwrap();
            range
        }

        /// Puts a shell script in the place of a program, see `App::command`.
        pub fn program(&self, name: &str, script: &str) {
            let path = self.dir.path().join("programs").join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// Sends a request through the middleware and the route table. `path` is what follows `/api/v2`, or the whole
        /// path when it starts with `//`. Returns the status and the JSON (or the text as a JSON string).
        pub fn call(
            &self,
            method: &str,
            path: &str,
            key: &str,
            body: Value,
        ) -> (StatusCode, Value) {
            let body = if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            };
            let path = path
                .strip_prefix('/')
                .filter(|p| p.starts_with('/'))
                .map_or(format!("/api/v2{path}"), Into::into);
            let mut request = Request::builder()
                .method(Method::from_bytes(method.as_bytes()).unwrap())
                .uri(path);
            if !key.is_empty() {
                request = request.header("X-API-KEY", key);
            }
            let request = request
                .header("Content-Type", "application/json")
                .body(body)
                .unwrap();
            let (status, content) = self.send(request);
            let text = String::from_utf8_lossy(&content);
            (
                status,
                serde_json::from_str(&text).unwrap_or_else(|_| text.into()),
            )
        }

        pub fn send(&self, request: axum::extract::Request) -> (StatusCode, Vec<u8>) {
            let remote = ([127, 0, 0, 1], 1).into();
            self.runtime.block_on(async {
                let response = crate::server::handle(self.app.clone(), remote, request).await;
                let status = response.status();
                (
                    status,
                    crate::http::read_all(response.into_body())
                        .await
                        .unwrap()
                        .to_vec(),
                )
            })
        }

        /// Runs blocking code that needs the threads of the server, for example handlers called directly.
        pub fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
            self.runtime
                .block_on(async { tokio::task::spawn_blocking(work).await.unwrap() })
        }
    }
}
