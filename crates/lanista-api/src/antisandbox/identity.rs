//! The real PCs that a VM can look like, and the QEMU arguments for it.
//!
//! Only `root@pam` may set the arguments of a VM, so the root service does it. Nothing in them comes from a user: only
//! the name of a profile and a number, from which the serial numbers are made.

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Profile {
    pub name: &'static str,
    pub description: &'static str,
    #[serde(skip)]
    pub manufacturer: &'static str,
    #[serde(skip)]
    pub product: &'static str,
    #[serde(skip)]
    pub version: &'static str,
    #[serde(skip)]
    pub sku: &'static str,
    #[serde(skip)]
    pub family: &'static str,
    /// Vendor, version, date and release.
    #[serde(skip)]
    bios: [&'static str; 4],
    /// Product and version of the mainboard.
    #[serde(skip)]
    board: [&'static str; 2],
    /// At most 6 and 8 characters, in the ACPI tables.
    #[serde(skip)]
    oem: [&'static str; 2],
    /// Maker, part number and speed.
    #[serde(skip)]
    memory: [&'static str; 3],
    /// The first half of the addresses of its network cards.
    #[serde(skip)]
    mac: &'static str,
}

pub const PROFILES: &[Profile] = &[
    Profile {
        name: "dell-optiplex",
        description: "Dell OptiPlex 7010",
        manufacturer: "Dell Inc.",
        product: "OptiPlex 7010",
        version: "01",
        sku: "05D2",
        family: "OptiPlex",
        bios: ["Dell Inc.", "A29", "06/28/2018", "4.6"],
        board: ["0GXM1W", "A01"],
        oem: ["DELL", "CBX3"],
        memory: ["Samsung", "M378B5273DH0-CH9", "1600"],
        mac: "B8:CA:3A",
    },
    Profile {
        name: "hp-elitedesk",
        description: "HP EliteDesk 800 G4 SFF",
        manufacturer: "HP",
        product: "HP EliteDesk 800 G4 SFF",
        version: "",
        sku: "4KW61EA",
        family: "103C_53307F HP EliteDesk",
        bios: ["HP", "Q01 Ver. 02.20.00", "03/10/2022", "2.20"],
        board: ["83E1", "KBC Version 07.D2.00"],
        oem: ["HPQOEM", "SLIC-BPC"],
        memory: ["SK Hynix", "HMA81GU6CJR8N-VK", "2666"],
        mac: "10:E7:C6",
    },
    Profile {
        name: "lenovo-thinkcentre",
        description: "Lenovo ThinkCentre M720s",
        manufacturer: "LENOVO",
        product: "10STS04C00",
        version: "ThinkCentre M720s",
        sku: "LENOVO_MT_10ST_BU_Think_FM_ThinkCentre M720s",
        family: "ThinkCentre M720s",
        bios: ["LENOVO", "M1UKT71A", "06/14/2022", "1.113"],
        board: ["3132", "SDK0J40697 WIN 3305181519567"],
        oem: ["LENOVO", "TC-M1U"],
        memory: ["Samsung", "M378A1K43CB2-CTD", "2666"],
        mac: "E8:6A:64",
    },
];

pub fn find(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.name == name)
}

/// What makes one PC different from another of the same model.
pub struct Serials {
    pub pc: String,
    board: String,
    pub uuid: String,
}

/// Model and firmware of an SSD that is about as large.
fn disk_model(gigabytes: u64) -> (&'static str, &'static str) {
    match gigabytes {
        0..200 => ("Samsung SSD 850 EVO 120GB", "EMT02B6Q"),
        200..400 => ("Samsung SSD 870 EVO 250GB", "SVT02B6Q"),
        400..800 => ("Samsung SSD 870 EVO 500GB", "SVT02B6Q"),
        800..1500 => ("Samsung SSD 870 EVO 1TB", "SVT02B6Q"),
        _ => ("Samsung SSD 870 EVO 2TB", "SVT02B6Q"),
    }
}

fn some(random: &mut StdRng, count: usize, of: &str) -> String {
    let of = of.as_bytes();
    (0..count)
        .map(|_| char::from(of[random.random_range(0..of.len())]))
        .collect()
}

const SIGNS: &str = "0123456789BCDFGHJKLMNPQRSTVWXYZ";
const DIGITS: &str = "0123456789";

impl Profile {
    pub fn serials(&self, seed: i64) -> Serials {
        let random = &mut StdRng::seed_from_u64(seed.unsigned_abs());
        let (pc, board) = match self.name {
            "dell-optiplex" => {
                let tag = some(random, 6, SIGNS) + &some(random, 1, "123");
                let board = format!("/{tag}/CN7220025{}/", some(random, 5, SIGNS));
                (tag, board)
            }
            "hp-elitedesk" => (
                format!("CZC9{}", some(random, 6, SIGNS)),
                format!("PJ{}", some(random, 12, SIGNS)),
            ),
            _ => (
                format!("PC{}", some(random, 6, SIGNS)),
                format!("L1HF9{}", some(random, 6, SIGNS)),
            ),
        };
        let hex = some(random, 32, "0123456789abcdef");
        let uuid = format!(
            "{}-{}-4{}-a{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[13..16],
            &hex[17..20],
            &hex[20..]
        );
        Serials { pc, board, uuid }
    }

    /// The address of a network card.
    pub fn mac(&self, seed: i64, card: usize) -> String {
        let random = &mut StdRng::seed_from_u64(seed.unsigned_abs() ^ (card as u64 + 1) << 32);
        let mut byte = || random.random_range(0..=255u8);
        format!("{}:{:02X}:{:02X}:{:02X}", self.mac, byte(), byte(), byte())
    }

    pub fn disk_serial(seed: i64, disk: usize) -> String {
        let random = &mut StdRng::seed_from_u64(seed.unsigned_abs() ^ (disk as u64 + 1) << 40);
        format!("S6PENL0T{}K", some(random, 6, DIGITS))
    }

    /// The value for `args` of the VM. `gigabytes` is the size of its first disk.
    pub fn arguments(&self, seed: i64, uefi: bool, amd: bool, gigabytes: u64) -> String {
        let serials = self.serials(seed);
        let (disk, firmware) = disk_model(gigabytes);
        let maker = self.manufacturer;
        let [bios, bios_version, date, release] = self.bios;
        let [board, board_version] = self.board;
        let [memory, part, speed] = self.memory;
        let [oem, table] = self.oem;
        let uefi = if uefi { ",uefi=on" } else { "" };
        let cpu = if amd {
            "Advanced Micro Devices, Inc."
        } else {
            "Intel(R) Corporation"
        };
        // QEMU separates by commas, two of them are one in the text
        let cpu = cpu.replace(',', ",,");
        let (pc, board_serial) = (&serials.pc, &serials.board);
        let arguments = [
            "-global", "host-x86_64-cpu.hypervisor=off",
            "-global", &format!("ide-hd.model={disk}"),
            "-global", &format!("ide-hd.ver={firmware}"),
            "-smbios", &format!("type=0,vendor={bios},version={bios_version},date={date},release={release}{uefi}"),
            "-smbios", &format!("type=2,manufacturer={maker},product={board},version={board_version},serial={board_serial}"),
            "-smbios", &format!("type=3,manufacturer={maker},version=,serial={pc}"),
            "-smbios", &format!("type=4,manufacturer={cpu}"),
            "-smbios", &format!("type=17,manufacturer={memory},part={part},speed={speed},loc_pfx=DIMM"),
            "-machine", &format!("x-oem-id={oem},x-oem-table-id={table},vmport=off"),
        ]
        .map(quoted);
        arguments.join(" ")
    }
}

/// Proxmox splits the arguments like a shell.
fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_=,./:".contains(c);
    if text.chars().all(plain) {
        text.into()
    } else {
        format!("'{text}'")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_of_every_profile() {
        for profile in PROFILES {
            let text = profile.arguments(5, true, false, 250);
            assert_eq!(text, profile.arguments(5, true, false, 250));
            assert_ne!(text, profile.arguments(6, true, false, 250));
            assert!(!text.contains(['\\', '"', '\n', '$']), "{text}");
            assert_eq!(text.matches('\'').count() % 2, 0);
            let [oem, table] = profile.oem;
            assert!(oem.len() <= 6 && table.len() <= 8);
            let serials = profile.serials(5);
            assert_eq!(serials.uuid.len(), 36);
            assert_ne!(serials.pc, profile.serials(6).pc);
            assert_ne!(profile.mac(5, 0), profile.mac(5, 1));
            assert_eq!(profile.mac(5, 0).len(), 17);
        }
        let dell = PROFILES[0].arguments(5, false, true, 60);
        assert!(!dell.contains("uefi"));
        assert!(dell.contains("'ide-hd.model=Samsung SSD 850 EVO 120GB'"));
        assert!(dell.contains("'type=4,manufacturer=Advanced Micro Devices,, Inc.'"));
        assert_eq!(Profile::disk_serial(1, 0).len(), 15);
        assert!(find("dell-optiplex").is_some() && find("x").is_none());
    }
}
