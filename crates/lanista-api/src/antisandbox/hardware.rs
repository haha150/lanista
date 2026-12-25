//! The settings of a VM with the hardware of a normal PC.

use super::identity::Profile;
use anyhow::{Context, bail, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Map, Value, json};

/// What to change, in this order: Proxmox takes a disk only when it is not in use at another place.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub delete: String,
    pub set: Value,
    /// The old and the new address of every network card.
    pub cards: Vec<(String, String)>,
}

fn is_numbered(name: &str, kinds: &[&str]) -> bool {
    kinds.iter().any(|kind| {
        name.strip_prefix(kind)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn text(config: &Map<String, Value>, name: &str) -> String {
    match config.get(name) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    }
}

/// The disks, the one that Windows starts from first.
fn disks(config: &Map<String, Value>) -> Vec<(String, String)> {
    let boot = text(config, "boot");
    let order: Vec<&str> = boot
        .split(',')
        .find_map(|part| part.trim().strip_prefix("order="))
        .map(|order| order.split(';').collect())
        .unwrap_or_default();
    let mut disks: Vec<_> = config
        .iter()
        .filter(|(name, _)| is_numbered(name, &["virtio", "scsi", "sata", "ide"]))
        .map(|(name, _)| (name.clone(), text(config, name)))
        .filter(|(_, disk)| !disk.contains("media=cdrom"))
        .collect();
    disks.sort_by_key(|(name, _)| {
        let place = order.iter().position(|o| o == name);
        (place.unwrap_or(usize::MAX), name.clone())
    });
    disks
}

/// The size of the first disk in gigabytes.
pub fn disk_size(config: &Map<String, Value>) -> u64 {
    let size = disks(config).first().and_then(|(_, disk)| {
        let size = disk.split(',').find_map(|o| o.strip_prefix("size="))?;
        let (number, unit) = size.split_at(size.len().checked_sub(1)?);
        let number: u64 = number.parse().ok()?;
        Some(match unit {
            "T" => number * 1024,
            "G" => number,
            _ => number / 1024,
        })
    });
    size.unwrap_or(250)
}

pub fn change(config: &Map<String, Value>, profile: &Profile, seed: i64) -> anyhow::Result<Change> {
    ensure!(
        text(config, "args").is_empty(),
        "it has QEMU arguments of its own (args)"
    );
    let disks = disks(config);
    ensure!(!disks.is_empty(), "it has no disk");
    ensure!(disks.len() <= 6, "it has more than 6 disks");
    let mut set = Map::new();
    let mut delete: Vec<&str> = config
        .keys()
        .map(String::as_str)
        .filter(|name| {
            is_numbered(name, &["virtio", "scsi", "sata", "ide", "rng", "audio"])
                || *name == "watchdog"
                || (is_numbered(name, &["usb"]) && text(config, name).contains("spice"))
        })
        .collect();
    delete.sort_unstable();
    let delete = delete.join(",");

    for (n, (_, disk)) in disks.iter().enumerate() {
        let mut parts = disk.split(',');
        let volume = parts.next().context("a disk without a volume")?;
        // What SATA has too
        let keep = [
            "size",
            "discard",
            "cache",
            "backup",
            "replicate",
            "mbps",
            "iops",
            "aio",
        ];
        let options: String = parts
            .filter(|o| keep.iter().any(|k| o.starts_with(k)))
            .map(|o| format!(",{o}"))
            .collect();
        let serial = Profile::disk_serial(seed, n);
        set.insert(
            format!("sata{n}"),
            format!("{volume}{options},ssd=1,serial={serial}").into(),
        );
    }
    set.insert("boot".into(), "order=sata0".into());

    let mut cards = Vec::new();
    let mut names: Vec<&String> = config
        .keys()
        .filter(|name| is_numbered(name, &["net"]))
        .collect();
    names.sort();
    for (n, name) in names.into_iter().enumerate() {
        let card = text(config, name);
        let (model, rest) = card.split_once(',').unwrap_or((&card, ""));
        let Some((_, old)) = model.split_once('=') else {
            bail!("the network card {name} has no address");
        };
        let new = profile.mac(seed, n);
        let rest: String = rest
            .split(',')
            .filter(|o| !o.is_empty() && !o.starts_with("queues=") && !o.starts_with("mtu="))
            .map(|o| format!(",{o}"))
            .collect();
        set.insert(name.clone(), format!("e1000e={new}{rest}").into());
        cards.push((old.to_uppercase(), new));
    }

    let serials = profile.serials(seed);
    let mut pc = format!("uuid={},base64=1", serials.uuid);
    for (name, value) in [
        ("manufacturer", profile.manufacturer),
        ("product", profile.product),
        ("version", profile.version),
        ("serial", serials.pc.as_str()),
        ("sku", profile.sku),
        ("family", profile.family),
    ] {
        if !value.is_empty() {
            pc += &format!(",{name}={}", BASE64_STANDARD.encode(value));
        }
    }
    let number = |name: &str| text(config, name).parse::<i64>().unwrap_or(1).max(1);
    let (sockets, cores) = (number("sockets"), number("cores"));
    for (name, value) in [
        ("smbios1", json!(pc)),
        // `hidden` hides KVM. For Windows, Proxmox would add the Hyper-V interface, which tells that it is a VM.
        ("cpu", json!("host,hidden=1")),
        ("ostype", json!("other")),
        // Windows wants the clock of a PC in local time; Proxmox only knows that for its own Windows types
        ("localtime", json!(1)),
        ("balloon", json!(0)),
        ("tablet", json!(0)),
        // A PC has one CPU with several cores
        ("sockets", json!(1)),
        ("cores", json!(sockets * cores)),
    ] {
        set.insert(name.into(), value);
    }
    if !matches!(
        text(config, "vga").split(',').next(),
        Some("" | "std" | "type=std")
    ) {
        set.insert("vga".into(), "std".into());
    }
    Ok(Change {
        delete,
        set: set.into(),
        cards,
    })
}

#[cfg(test)]
mod tests {
    use super::super::identity::PROFILES;
    use super::*;

    #[test]
    fn settings_of_a_pc() {
        let config = json!({
            "boot": "order=virtio1;ide0;net0", "virtio0": "local:1/data.qcow2,iothread=1,size=1T",
            "virtio1": "local:1/a.qcow2,cache=none,discard=on,iothread=1,replicate=0,size=60G",
            "ide0": "none,media=cdrom", "net0": "virtio=bc:24:11:41:8B:B0,bridge=vmbr1002,tag=10,queues=4",
            "efidisk0": "local:1/efi.qcow2", "tpmstate0": "local:1/tpm", "vga": "qxl", "usb0": "spice", "usb1": "host=1:2",
            "sockets": 2, "cores": 2, "ostype": "win11", "scsihw": "virtio-scsi-single"
        });
        let config = config.as_object().unwrap();
        assert_eq!(disk_size(config), 60);
        let change = change(config, &PROFILES[0], 5).unwrap();
        assert_eq!(change.delete, "ide0,usb0,virtio0,virtio1");
        let set = |name: &str| change.set[name].as_str().unwrap().to_owned();
        assert!(set("sata0").starts_with(
            "local:1/a.qcow2,cache=none,discard=on,replicate=0,size=60G,ssd=1,serial=S6PENL0T"
        ));
        assert!(set("sata1").starts_with("local:1/data.qcow2,size=1T,ssd=1,serial="));
        let mac = PROFILES[0].mac(5, 0);
        assert_eq!(set("net0"), format!("e1000e={mac},bridge=vmbr1002,tag=10"));
        assert_eq!(change.cards, [("BC:24:11:41:8B:B0".to_owned(), mac)]);
        assert_eq!(
            (&change.set["cores"], &change.set["sockets"]),
            (&json!(4), &json!(1))
        );
        assert_eq!(set("vga"), "std");
        assert!(set("smbios1").contains(",manufacturer=RGVsbCBJbmMu,"));
        assert!(change.set.get("args").is_none(), "only root may set it");
    }

    #[test]
    fn vms_that_it_cannot_change() {
        for (config, why) in [
            (json!({"args": "-device x"}), "arguments"),
            (json!({"ide0": "none,media=cdrom"}), "no disk"),
        ] {
            let error = change(config.as_object().unwrap(), &PROFILES[0], 1).unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
        }
        assert_eq!(disk_size(&Map::new()), 250);
    }
}
