//! Removes collections. ansible-galaxy cannot do that.

use super::schema::split_fqcn;
use super::{global_collections_path, user_collections_path};
use crate::app::App;
use anyhow::{Context, ensure};
use std::io::ErrorKind;

/// It is fine when the collection is not there.
pub fn remove_local(
    app: &App,
    fqcn: &str,
    proxmox_username: &str,
    global: bool,
) -> anyhow::Result<()> {
    let (namespace, name) = split_fqcn(fqcn)?;
    let base = if global {
        global_collections_path(app)
    } else {
        user_collections_path(app, proxmox_username)
    };
    ensure!(
        !base.as_os_str().is_empty(),
        "an owner is required for the removal of collection {fqcn:?}"
    );
    let directory = base.join("ansible_collections").join(namespace).join(name);
    match std::fs::remove_dir_all(&directory) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", directory.display()))
        }
        _ => Ok(()),
    }
}
