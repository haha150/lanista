//! What happens before the server answers requests.

use crate::app::App;
use crate::models::{Table, User};
use crate::sources::sync;
use crate::{
    activity, address_check, alerts, antisandbox, auto_shutdown, backup, default_roles, expiry,
    files, git, guacamole, host_users, inbound_wireguard, log_history, processes, provisioning,
    proxmox, ranges, schedule, sdn, signup, tailnets, templates, updates, users,
};
use anyhow::{Context, bail, ensure};
use lanista_core::crypto;
use serde::Deserialize;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;

/// The user of the main service.
const SERVICE_USER: &str = "lanista";

/// Does what has to be done before the first request, and registers the jobs without starting them.
pub fn prepare(app: &Arc<App>) -> anyhow::Result<()> {
    auto_shutdown::register_job(app);
    schedule::register_job(app);
    expiry::register_job(app);
    signup::register_job(app);
    updates::register_job(app);
    alerts::register_job(app);
    activity::register_job(app);
    backup::register_job(app);
    tailnets::register_job(app);
    git::register_job(app);
    guacamole::register_job(app);
    antisandbox::register_job(app);
    inbound_wireguard::apply_port_forwards(app);

    if app.is_root {
        give_to_service(app);
        if !app.path("install/root-api-key").exists() {
            tracing::info!("Creating root user in database");
            create_root(app).context("cannot create the root user")?;
        }
    }
    // This asks Proxmox as the root user, who has to exist
    match sdn::is_cluster(app) {
        Ok(yes) => app.set_use_sdn(yes),
        Err(e) => tracing::debug!("Unable to check for cluster mode: {e:#}"),
    }
    address_check::register_job(app); // not in a cluster
    crate::vm_proxy::start(app);
    if app.is_root {
        create_first_admin(app, &users::create)?;
    } else {
        for (what, done) in [
            (
                "syncing templates collection",
                templates::sync_at_start(app),
            ),
            (
                "reconciling orphaned running log history",
                log_history::reconcile_at_start(app),
            ),
            (
                "reconciling orphaned range states",
                ranges::reconcile_at_start(app),
            ),
            (
                "reconciling anti-sandbox states",
                antisandbox::reconcile_at_start(app),
            ),
        ] {
            if let Err(e) = done {
                tracing::error!("Error {what} on startup: {e:#}");
            }
        }
    }
    if let Err(e) = sdn::setup_nat_vnet(app) {
        tracing::error!("Error setting up the NAT network of the cluster: {e:#}");
    }
    Ok(())
}

/// Starts what runs beside the requests. `server::serve` calls this.
pub fn begin(app: &Arc<App>) {
    if app.is_root {
        let app = app.clone();
        std::thread::spawn(move || tailnets::repair(&app));
        return;
    }
    // Only the main service works with the files of sources: what root fetches, the main service could not change later
    sync::seed_community_source(app);
    sync::sync_all_at_start(app);
    default_roles::install_at_start(app);
}

/// The main service must be able to write what this one made.
fn give_to_service(app: &App) {
    let data = &app.config().data_directory;
    if let Err(e) = files::chown_all(Path::new(data), SERVICE_USER) {
        tracing::error!("Cannot give {data} to {SERVICE_USER}: {e:#}");
    }
    for name in ["blueprints", "sources"] {
        let directory = app.path(name);
        let done = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(&directory)
            .map_err(anyhow::Error::from)
            .and_then(|()| files::chown(&directory, SERVICE_USER));
        if let Err(e) = done {
            tracing::error!("Error creating {}: {e:#}", directory.display());
        }
    }
}

/// Writes a file that only root can read. An older one is replaced, whatever its mode was.
fn write_secret(path: &Path, content: &str, mode: u32) -> anyhow::Result<()> {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(e).with_context(|| format!("cannot replace {}", path.display()));
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .and_then(|mut f| f.write_all(content.as_bytes()))
        .with_context(|| format!("cannot write {}", path.display()))
}

fn create_private_directory(path: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

/// Makes the user ROOT with a new API key and a new Proxmox token. When there is one already, only these change, because
/// blueprints and sources can belong to it.
pub fn create_root(app: &App) -> anyhow::Result<()> {
    let mut root = User::find(&app.db, "userID", "ROOT")?.unwrap_or_else(User::create);
    let (token_id, token_secret) = proxmox::create_root_token(app)?;
    let key = crypto::new_api_key("ROOT");
    root.set("name", "root")
        .set("userID", "ROOT")
        .set("userNumber", 1)
        .set("isAdmin", true)
        .set("email", "root@lanista.internal")
        .set("proxmoxUsername", "root")
        .set("proxmoxRealm", "pam")
        .set("proxmoxTokenID", token_id)
        .set("proxmoxTokenSecret", app.encrypt(&token_secret)?)
        .set("hashedAPIKey", crypto::hash_api_key(&key)?)
        // Nobody can sign in with it, see `signin`
        .set(
            "password",
            crypto::hash_password(&crypto::random_string(25))?,
        );
    create_private_directory(&app.path("users/root"))?;
    app.db.save(&mut root)?;
    // Last: with this file, the next start does not come here again
    let path = app.path("install/root-api-key");
    write_secret(&path, &key, 0o400)?;
    tracing::info!("Wrote the root API key to {}", path.display());
    Ok(())
}

/// Written by the installer.
#[derive(Default, Deserialize)]
#[serde(default)]
struct FirstAdmin {
    name: String,
    email: String,
    #[serde(rename = "userID")]
    user_id: String,
    password: String,
}

type Create<'a> = &'a dyn Fn(&App, &mut User, &str) -> anyhow::Result<String>;

/// Makes the first administrator, when the installer asked for one.
fn create_first_admin(app: &App, create: Create) -> anyhow::Result<()> {
    let wish = app.path("install/initial-admin.yml");
    let problem = app.path("install/initial-admin-error");
    if !wish.exists() {
        return Ok(());
    }
    tracing::info!("Creating initial admin user from install config");
    let user = match first_admin(app, &wish, create) {
        Ok(user) => user,
        Err(e) => {
            // The installer shows this
            if let Err(e) = write_secret(&problem, &format!("{e:#}"), 0o600) {
                tracing::error!("{e:#}");
            }
            return Err(e.context(format!(
                "Failed to create initial admin user. If you already have an admin user you can remove {} and restart the lanista-admin service to bypass this error",
                wish.display()
            )));
        }
    };
    let id = app.path("install/initial-admin-userid");
    if let Err(e) = write_secret(&id, user.user_id(), 0o600) {
        tracing::error!("{e:#}");
    }
    for path in [&wish, &problem] {
        if let Err(e) = fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("Failed to remove {}: {e}", path.display());
        }
    }
    tracing::info!("Successfully created initial admin user");
    let log = app.path("install/lanista-install-status.log");
    if let Err(e) = processes::run(app, "lanista-install-status", &app.path("install"), &log) {
        tracing::debug!("lanista-install-status: {e:#}");
    }
    Ok(())
}

fn first_admin(app: &App, wish: &Path, create: Create) -> anyhow::Result<User> {
    let text = fs::read_to_string(wish).context("reading initial-admin.yml")?;
    let wish: FirstAdmin = serde_yaml::from_str(&text).context("parsing initial-admin.yml")?;
    if [&wish.name, &wish.email, &wish.user_id, &wish.password]
        .iter()
        .any(|v| v.is_empty())
    {
        bail!("initial-admin.yml must contain name, email, userID, and password");
    }
    let id = wish.user_id.as_str();
    ensure!(
        users::USER_ID.is_match(id),
        "initial admin userID does not match {}",
        users::USER_ID.as_str()
    );
    ensure!(
        !users::RESERVED_IDS.contains(&id.to_uppercase().as_str()),
        "{id} is a reserved user ID"
    );
    crate::signin::check_new_password(&wish.password).context("initial admin password")?;

    let _guard = provisioning::lock();
    let login = wish.name.to_lowercase().replace(' ', "-");
    let taken = |field: &str, value: &str| {
        app.db
            .count("users", &format!("`{field}` = ?"), &[&value])
            .map(|n| n > 0)
    };
    ensure!(!taken("userID", id)?, "user with ID {id} already exists");
    ensure!(
        !taken("proxmoxUsername", &login)?,
        "user with name {login} already exists"
    );
    ensure!(
        !host_users::exists(app, &login),
        "username {login} already exists on the host system"
    );
    ensure!(!proxmox::pool_exists(app, id), "pool {id} already exists");

    let mut user = User::create();
    user.set("name", wish.name.as_str())
        .set("userID", id)
        .set("email", wish.email.as_str())
        .set("isAdmin", true)
        .set("proxmoxUsername", login.as_str());
    create(app, &mut user, &wish.password)?;
    if let Err(e) = create_private_directory(&app.path(format!("users/{login}"))) {
        tracing::error!("Cannot make the directory of {login}: {e}");
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use std::os::unix::fs::PermissionsExt;

    fn server() -> TestApp {
        let t = testing::root_app("");
        fs::create_dir(t.path("install")).unwrap();
        t
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn root_user() {
        let t = server();
        let key_file = t.path("install/root-api-key");
        t.program("pveum", "exit 1");
        assert!(create_root(&t).is_err());
        assert!(!key_file.exists(), "the next start has to try again");

        t.program(
            "pveum",
            r#"echo '{"full-tokenid": "root@pam!lanista-token", "value": "v"}'"#,
        );
        create_root(&t).unwrap();
        let first = User::find(&t.db, "userID", "ROOT").unwrap().unwrap();
        assert_eq!(t.decrypt(first.proxmox_token_secret()).unwrap(), "v");
        assert!(first.is_admin() && mode(&key_file) == 0o400);
        assert_eq!(mode(&t.path("users/root")), 0o700);
        let key = fs::read_to_string(&key_file).unwrap();
        assert!(crypto::check_hash(&key, first.hashed_api_key()));

        // Again, because somebody removed the file
        create_root(&t).unwrap();
        let second = User::find(&t.db, "userID", "ROOT").unwrap().unwrap();
        assert_eq!(first.id(), second.id());
        assert_ne!(key, fs::read_to_string(&key_file).unwrap());
        assert_eq!(t.db.count("users", "1", &[]).unwrap(), 1);
    }

    #[test]
    fn first_administrator() {
        let t = server();
        t.program("id", "exit 1");
        t.program("bash", "cat > /dev/null");
        let wish = t.path("install/initial-admin.yml");
        let problem = t.path("install/initial-admin-error");
        let ok: Create = &|app, user, _| {
            user.set("userNumber", 2).set("password", "x".repeat(60));
            app.db.save(user)?;
            Ok("key".into())
        };
        let broken: Create = &|_, _, _| bail!("no Ansible");
        create_first_admin(&t, broken).unwrap(); // nobody wants one

        let good = "name: Jane Doe\nemail: jd@example.com\nuserID: JD\npassword: 12345678\n";
        for (text, create, error) in [
            ("name: Jane", ok, "must contain"),
            (&*good.replace("JD", "J-D"), ok, "does not match"),
            (&good.replace("JD", "Root"), ok, "reserved"),
            (&good.replace("12345678", "short"), ok, "password"),
            (good, broken, "no Ansible"),
        ] {
            fs::write(&wish, text).unwrap();
            assert!(create_first_admin(&t, create).is_err());
            let shown = fs::read_to_string(&problem).unwrap();
            assert!(shown.contains(error), "{shown}");
            assert!(wish.exists() && mode(&problem) == 0o600);
        }
        create_first_admin(&t, ok).unwrap();
        assert!(!wish.exists() && !problem.exists());
        let id = fs::read_to_string(t.path("install/initial-admin-userid")).unwrap();
        assert_eq!(id, "JD");
        let jd = User::find(&t.db, "userID", "JD").unwrap().unwrap();
        assert!(jd.is_admin() && jd.proxmox_username() == "jane-doe");

        fs::write(&wish, good).unwrap();
        assert!(create_first_admin(&t, ok).is_err());
    }
}
