//! The storage pools of Proxmox, for the questions of the installer.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::process;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Datastore {
    pub name: String,
    /// dir, zfspool, lvmthin, nfs, btrfs, lvm, rbd, cephfs, cifs, iscsi, ...
    pub kind: String,
    /// Some of images, iso, vztmpl, backup, rootdir, snippets
    pub content: Vec<String>,
    pub avail_kb: i64,
    /// Every node of a cluster has the same content
    pub shared: bool,
}

/// Reads `pvesm status`: Name Type Status Total Used Available Percent. Only the active ones.
fn parse_status(text: &str) -> Result<Vec<Datastore>> {
    let lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .enumerate();
    let mut stores = Vec::new();
    for (index, line) in lines {
        let fields: Vec<_> = line.split_whitespace().collect();
        if index == 0 && fields[0] == "Name" {
            continue;
        }
        let [name, kind, status, _, _, avail, _, ..] = fields[..] else {
            bail!(
                "pvesm status: malformed row (want >=7 fields, got {}): {line:?}",
                fields.len()
            );
        };
        let avail_kb = avail
            .parse()
            .with_context(|| format!("pvesm status: bad Available value {avail:?}"))?;
        if status == "active" {
            stores.push(Datastore {
                name: name.into(),
                kind: kind.into(),
                content: Vec::new(),
                avail_kb,
                shared: false,
            });
        }
    }
    Ok(stores)
}

#[derive(Deserialize)]
struct StorageConfig {
    #[serde(default)]
    storage: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    shared: serde_json::Value,
}

/// Adds what `pvesh get /storage` knows. A store that is not in there keeps no content, so it is not offered: we can't
/// place images on a store when we don't know what it allows.
fn join(status: Vec<Datastore>, storage_json: &str) -> Result<Vec<Datastore>> {
    let configs: Vec<StorageConfig> =
        serde_json::from_str(storage_json).context("pvesh storage: unmarshal")?;
    let configs: HashMap<_, _> = configs
        .iter()
        .map(|config| (config.storage.as_str(), config))
        .collect();
    Ok(status
        .into_iter()
        .map(|mut store| {
            if let Some(config) = configs.get(store.name.as_str()) {
                if !config.kind.is_empty() {
                    store.kind.clone_from(&config.kind);
                }
                // Proxmox says it only of those that can be both
                let network = [
                    "nfs",
                    "cifs",
                    "cephfs",
                    "glusterfs",
                    "rbd",
                    "iscsi",
                    "iscsidirect",
                    "zfs",
                ];
                store.shared = network.contains(&store.kind.as_str())
                    || ["1", "true"].contains(&config.shared.to_string().trim_matches('"'));
                let content = config
                    .content
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty());
                store.content = content.map(str::to_owned).collect();
            }
            store
        })
        .collect())
}

pub fn with_content(stores: &[Datastore], content: &str) -> Vec<Datastore> {
    stores
        .iter()
        .filter(|store| store.content.iter().any(|c| c == content))
        .cloned()
        .collect()
}

/// Those that every node of a cluster has, or all when there are none.
pub fn for_cluster(stores: Vec<Datastore>) -> Vec<Datastore> {
    if stores
        .iter()
        .any(|store| store.shared && store.content.iter().any(|c| c == "images"))
    {
        stores.into_iter().filter(|store| store.shared).collect()
    } else {
        stores
    }
}

/// The best disk image format for a kind of storage, when we know it.
pub fn format_for(kind: &str) -> Option<&'static str> {
    match kind {
        "dir" | "nfs" | "cifs" | "cephfs" | "glusterfs" => Some("qcow2"),
        "zfspool" | "zfs" | "lvm" | "lvmthin" | "rbd" | "iscsi" | "iscsidirect" | "btrfs" => {
            Some("raw")
        }
        _ => None,
    }
}

impl Datastore {
    /// For example: local-zfs (zfspool) — 1.8 TB free
    pub fn label(&self) -> String {
        format!(
            "{} ({}) — {} free",
            self.name,
            self.kind,
            humanize_kb(self.avail_kb)
        )
    }
}

/// One decimal below 100 of a unit and none above, like `du -h`.
fn humanize_kb(kb: i64) -> String {
    const MB: i64 = 1024;
    const GB: i64 = MB * 1024;
    const TB: i64 = GB * 1024;
    let (unit, name) = match kb {
        ..GB => return format!("{} MB", kb / MB),
        GB..TB => (GB, "GB"),
        TB.. => (TB, "TB"),
    };
    let value = kb as f64 / unit as f64;
    if value >= 100.0 {
        format!("{} {name}", kb / unit)
    } else {
        format!("{value:.1} {name}")
    }
}

/// The active stores of this Proxmox host. `None` when this is not Proxmox.
pub fn list() -> Result<Option<Vec<Datastore>>> {
    const LIMIT: Duration = Duration::from_secs(3);
    if !process::is_installed("pvesm") {
        return Ok(None);
    }
    let status = process::stdout_within(LIMIT, "pvesm", &["status"])?;
    let storage =
        process::stdout_within(LIMIT, "pvesh", &["get", "/storage", "--output-format=json"])?;
    join(parse_status(&status)?, &storage).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str =
        "Name             Type     Status           Total            Used       Available        %
local             dir     active        98497780        10000000        83000000   10.15%
local-zfs     zfspool     active      1932735283         1000000      1932735283    0.05%
old               nfs   inactive               0               0               0    0.00%
new               lvm     active         1000000               0         2097152    0.00%
";

    #[test]
    fn stores_of_a_cluster() {
        let status = "Name Type Status Total Used Available %\nlocal dir active 9 1 8 1%\nnas nfs active 9 1 8 1%\nsan lvm active 9 1 8 1%\n";
        let json = r#"[{"storage":"local","type":"dir","content":"images"},{"storage":"nas","type":"nfs","content":"iso"},
            {"storage":"san","type":"lvm","content":"images","shared":1}]"#;
        let all = join(parse_status(status).unwrap(), json).unwrap();
        let names = |list: Vec<Datastore>| list.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(for_cluster(all.clone())), ["nas", "san"]);
        assert_eq!(names(for_cluster(all[..2].to_vec())), ["local", "nas"]);
    }

    #[test]
    fn stores() {
        let json = r#"[{"storage":"local","type":"dir","content":"iso, vztmpl,backup"},
            {"storage":"local-zfs","type":"zfspool","content":"images,rootdir","digest":"x"}]"#;
        let stores = join(parse_status(STATUS).unwrap(), json).unwrap();
        let names: Vec<_> = stores.iter().map(|store| store.name.as_str()).collect();
        assert_eq!(names, ["local", "local-zfs", "new"]);
        assert_eq!(stores[0].content, ["iso", "vztmpl", "backup"]);
        let images = with_content(&stores, "images");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].label(), "local-zfs (zfspool) — 1.8 TB free");
        assert_eq!(
            with_content(&stores, "iso")[0].label(),
            "local (dir) — 79.2 GB free"
        );
        assert!(stores[2].content.is_empty());
    }

    #[test]
    fn bad_output() {
        assert!(
            parse_status("Name Type\nlocal dir active\n")
                .unwrap_err()
                .to_string()
                .contains("malformed row")
        );
        assert!(
            parse_status("local dir active 1 2 x 3%")
                .unwrap_err()
                .to_string()
                .contains("bad Available")
        );
        assert!(parse_status("\n\n").unwrap().is_empty());
        assert!(join(Vec::new(), "not json").is_err());
    }

    #[test]
    fn sizes() {
        for (kb, want) in [
            (0, "0 MB"),
            (512 * 1024, "512 MB"),
            (1_572_864, "1.5 GB"),
            (412 << 20, "412 GB"),
            (150 << 30, "150 TB"),
        ] {
            assert_eq!(humanize_kb(kb), want);
        }
        assert_eq!(format_for("dir"), Some("qcow2"));
        assert_eq!(format_for("lvmthin"), Some("raw"));
        assert_eq!(format_for("new-kind"), None);
    }
}
