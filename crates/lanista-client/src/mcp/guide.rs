//! Pages of the documentation for the assistant. They are the same as for people, so they are always up to date.

use std::fmt::Write as _;

macro_rules! page {
    ($name:literal, $about:literal, $path:literal) => {
        (
            $name,
            $about,
            include_str!(concat!("../../../../docs/", $path)),
        )
    };
}

const PAGES: &[(&str, &str, &str)] = &[
    (
        "start",
        "how Lanista works, and the steps to make a range: read this first",
        include_str!("guide.md"),
    ),
    page!(
        "range-config",
        "the range config with all of its keys, by example",
        "docs/configuration.mdx"
    ),
    page!(
        "range-config-schema",
        "the JSON schema of the range config, long: only if the example is not enough",
        "static/schemas/range-config.json"
    ),
    page!(
        "testing-mode",
        "snapshots and cutting off the internet",
        "docs/quick-start/testing-mode.md"
    ),
    page!(
        "antisandbox",
        "make Windows VMs look like real PCs, for malware that looks for VMs",
        "docs/using-lanista/antisandbox.md"
    ),
    page!(
        "templates",
        "building and adding templates",
        "docs/using-lanista/templates.md"
    ),
    page!(
        "roles",
        "Ansible roles in a range",
        "docs/using-lanista/roles.md"
    ),
    page!(
        "tags",
        "deploying only a part",
        "docs/using-lanista/tags.md"
    ),
    page!(
        "snapshots",
        "snapshots of VMs",
        "docs/using-lanista/snapshots.md"
    ),
    page!(
        "blueprints",
        "range configs to share",
        "docs/using-lanista/blueprints.md"
    ),
    page!(
        "golden-ranges",
        "copies of finished ranges",
        "docs/using-lanista/golden-ranges.md"
    ),
    page!(
        "sources",
        "collections of blueprints, templates and roles",
        "docs/using-lanista/sources.md"
    ),
    page!(
        "exercises",
        "objectives with answers and points",
        "docs/using-lanista/exercises.md"
    ),
    page!(
        "connect",
        "reaching the VMs",
        "docs/using-lanista/connect.md"
    ),
    page!(
        "networking",
        "addresses, VLANs and firewall rules",
        "docs/infrastructure-operations/networking.md"
    ),
    page!(
        "range-links",
        "traffic between ranges",
        "docs/infrastructure-operations/range-links.md"
    ),
    page!(
        "tailnets",
        "reaching and sharing ranges with the Tailscale app",
        "docs/infrastructure-operations/tailnets.md"
    ),
    page!(
        "dns",
        "names in a range, and the DNS servers that routers ask",
        "docs/infrastructure-operations/DNS.md"
    ),
    page!(
        "git",
        "the optional Git server",
        "docs/infrastructure-operations/git.md"
    ),
    page!(
        "guacamole",
        "all machines in the browser",
        "docs/infrastructure-operations/guacamole.md"
    ),
    page!(
        "quotas",
        "limits for users",
        "docs/administration/quotas.md"
    ),
    page!(
        "alerts",
        "full disks and other alerts for admins, and who did what",
        "docs/administration/alerts.md"
    ),
    page!(
        "cluster",
        "using several Proxmox servers",
        "docs/infrastructure-operations/cluster.md"
    ),
    page!(
        "web-proxy",
        "a server that reaches the internet through a proxy",
        "docs/infrastructure-operations/web-proxy.md"
    ),
    page!(
        "backups",
        "backing up and restoring Lanista itself",
        "docs/infrastructure-operations/backups.md"
    ),
    page!(
        "updating",
        "updating the server and the client",
        "docs/infrastructure-operations/updating.md"
    ),
    page!(
        "active-directory",
        "an example of a small domain",
        "docs/environment-guides/basic-ad-network.md"
    ),
    page!(
        "network-problems",
        "when VMs cannot reach something",
        "docs/troubleshooting/network.md"
    ),
    page!(
        "ansible-problems",
        "when a deploy fails",
        "docs/troubleshooting/ansible.md"
    ),
];

pub fn names() -> Vec<&'static str> {
    PAGES.iter().map(|(name, ..)| *name).collect()
}

/// None when there is no such page.
pub fn page(name: &str) -> Option<&'static str> {
    PAGES
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, _, text)| *text)
}

pub fn list() -> String {
    let mut out = String::new();
    for (name, about, _) in PAGES {
        let _ = writeln!(out, "- {name}: {about}");
    }
    out
}
