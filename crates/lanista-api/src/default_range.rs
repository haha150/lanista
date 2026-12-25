//! The first range of a new user, and the next free numbers.

use crate::app::App;
use crate::models::{Range, Table, User};
use crate::{network, proxmox};
use anyhow::{Context, bail};
use std::fs;
use std::path::Path;

/// The router of range N has the address 192.0.2.(100 + N), and 192.0.2.254 is this host.
pub const MAX_RANGE_NUMBER: i64 = 153;

/// The lowest free range number, without the reserved ones. Hold `provisioning::lock()` until it is used.
pub fn next_range_number(app: &App) -> anyhow::Result<i64> {
    let mut taken = numbers(app, "SELECT rangeNumber FROM ranges")?;
    taken.extend(&app.config().reserved_range_numbers);
    let number = lowest_free(1, &taken)?;
    if number > MAX_RANGE_NUMBER {
        bail!("there is no free range number: a server can have {MAX_RANGE_NUMBER} ranges");
    }
    Ok(number)
}

/// 1 is the root user, and the address of the server itself in WireGuard.
pub fn next_user_number(app: &App) -> anyhow::Result<i64> {
    lowest_free(2, &numbers(app, "SELECT userNumber FROM users")?)
}

fn numbers(app: &App, sql: &str) -> anyhow::Result<Vec<i64>> {
    let connection = app.db.sql();
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn lowest_free(first: i64, taken: &[i64]) -> anyhow::Result<i64> {
    let mut all = first..;
    all.find(|n| !taken.contains(n))
        .context("there is no free number")
}

/// Makes the default range of a new user, when the configuration says so. The user is not saved here. After an error,
/// only the directory is left.
pub fn create_for_bootstrap(app: &App, user: &mut User) -> anyhow::Result<()> {
    if !app.config().create_default_range {
        return Ok(());
    }
    let number = next_range_number(app)?;
    let id = user.user_id().to_owned();
    let mut range = Range::create();
    range
        .set("rangeNumber", number)
        .set("rangeID", id.as_str())
        .set("name", format!("Default Range for {}", user.name()))
        .set(
            "description",
            "Default range created automatically for user",
        )
        .set("purpose", "General testing and development")
        .set("numberOfVMs", 0)
        .set("rangeState", "NEVER DEPLOYED");
    app.db.save(&mut range)?;
    if let Err(e) = write_example_config(app, &app.path(format!("ranges/{id}"))) {
        tracing::error!("cannot write the config of range {id}: {e:#}");
    }
    if let Err(e) = make_network_and_pool(app, &id, number) {
        if let Err(e) = app.db.delete(&range) {
            tracing::error!("cannot delete range {id}: {e}");
        }
        return Err(e);
    }
    user.set("defaultRangeID", id.as_str())
        .add_to("ranges", range.id());
    Ok(())
}

fn make_network_and_pool(app: &App, id: &str, number: i64) -> anyhow::Result<()> {
    network::manage_range_network(app, id, number, true)?;
    proxmox::create_pool(app, id).inspect_err(|_| {
        if let Err(e) = network::manage_range_network(app, id, number, false) {
            tracing::error!("cannot remove the network of range {id}: {e:#}");
        }
    })
}

fn write_example_config(app: &App, directory: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(directory)?;
    let example = fs::read(app.path("ansible/user-files/range-config.example.yml"))?;
    // There can be an old one, of a range with the same name. It is not written to: it could be a link
    let config = directory.join("range-config.yml");
    match fs::remove_file(&config) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    fs::write(&config, example)?;
    if app.is_root {
        crate::files::set_range_dir_permissions(directory);
    }
    Ok(())
}

/// Gives a user and the admins access to the default range in Proxmox. The user must exist there.
pub fn grant_proxmox_access(app: &App, user: &User) -> anyhow::Result<()> {
    let id = user.default_range_id();
    if id.is_empty() {
        bail!("user has no default range");
    }
    let range = Range::find(&app.db, "rangeID", id)?
        .context("finding default range: it is not in the database")?;
    proxmox::grant_group_access(app, "lanista_admins", &range)
        .context("granting lanista_admins access to range")?;
    proxmox::grant_user_access(app, user.proxmox_username(), user.proxmox_realm(), &range)
        .context("granting user SDN/pool access to range")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend;
    use serde_json::json;

    fn new_user() -> User {
        let mut user = User::create();
        user.set("userID", "JD").set("name", "J D");
        user
    }

    #[test]
    fn free_numbers() {
        let t = crate::app::testing::app("reserved_range_numbers: [2, 4]\n");
        assert_eq!(next_range_number(&t).unwrap(), 1);
        assert_eq!(next_user_number(&t).unwrap(), 2);
        t.user("AA", 1, false);
        t.user("BB", 3, false);
        assert_eq!(next_range_number(&t).unwrap(), 5);
        assert_eq!(next_user_number(&t).unwrap(), 2);
    }

    #[test]
    fn nothing_is_left_after_an_error() {
        let pve = pretend::start(|_, _| Err("no".into()));
        let t = pve.root_app("");
        network::pretend_host(&t);
        let mut user = new_user();
        let e = create_for_bootstrap(&t, &mut user).unwrap_err();
        assert_eq!(format!("{e:#}"), "unable to create pool: 500 no");
        assert!(Range::find(&t.db, "rangeID", "JD").unwrap().is_none());
        assert!(!t.host_path("/sys/class/net/vmbr1002").exists());
        assert!(user.default_range_id().is_empty() && user.ranges().is_empty());
    }

    #[test]
    fn an_old_config_is_replaced() {
        let pve = pretend::start(|_, _| Ok(json!(null)));
        let t = pve.root_app("");
        network::pretend_host(&t);
        fs::create_dir_all(t.path("ansible/user-files")).unwrap();
        let example = t.path("ansible/user-files/range-config.example.yml");
        fs::write(example, "lanista: []\n").unwrap();
        fs::create_dir_all(t.path("ranges/JD")).unwrap();
        fs::write(t.path("secret"), "secret").unwrap();
        std::os::unix::fs::symlink(t.path("secret"), t.path("ranges/JD/range-config.yml")).unwrap();
        let mut user = new_user();
        create_for_bootstrap(&t, &mut user).unwrap();
        let read = |p: &str| fs::read_to_string(t.path(p)).unwrap();
        assert_eq!(read("ranges/JD/range-config.yml"), "lanista: []\n");
        assert_eq!(read("secret"), "secret");
        let range = Range::find(&t.db, "rangeID", "JD").unwrap().unwrap();
        assert_eq!(range.range_number(), 2);
        assert_eq!(range.name(), "Default Range for J D");
        assert_eq!(user.ranges(), [range.id()]);
        assert!(t.host_path("/sys/class/net/vmbr1002").exists());
    }
}
