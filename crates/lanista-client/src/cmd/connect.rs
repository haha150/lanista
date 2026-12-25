//! `lanista connect`: how to reach the machines of a range, and logging in to one.

use std::net::IpAddr;
use std::process::Command as Program;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::{Ctx, Exit};
use crate::table::Table;
use crate::utils::{decode, write_private_file};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("connect [machine]", "Show how to reach the machines of a range, or log in to one")
            .long(
                "Without a machine: shows how to connect your computer, and every machine's address and login.\n\
                 With a machine: starts an SSH session, or for Windows saves a remote desktop file and opens it.\n\
                 The addresses and logins are the ones Lanista sets up; passwords changed on a machine are not known here.",
            )
            .example(
                "  lanista connect\n  lanista connect web01\n  \
                 lanista connect web01 --login root --key ~/.ssh/id_ed25519",
            )
            .args(Args::AtMost(1))
            .flags([
                Flag::str("login", "the account to log in with over SSH (default: the one Lanista set up)"),
                Flag::str("key", "the SSH private key to log in with"),
            ])
            .run(run),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Login {
    pub user: String,
    password: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Machine {
    pub name: String,
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: Option<i64>,
    ip: String,
    pub powered_on: bool,
    pub logins: Vec<Login>,
    /// user@address, for machines with SSH.
    ssh: String,
    /// The content of a file for remote desktop apps, for Windows machines.
    rdp_file: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Info {
    #[serde(rename = "rangeID")]
    range_id: String,
    network: String,
    tailnet: String,
    uses_keys: bool,
    machines: Vec<Machine>,
}

impl Info {
    /// Accepts the full machine name, or the part after the range ID (web01 for R2-web01).
    pub fn find(&self, name: &str) -> Result<&Machine> {
        let find = |name: &str| {
            self.machines
                .iter()
                .find(|m| m.name.to_lowercase() == name.to_lowercase())
        };
        find(name)
            .or_else(|| find(&format!("{}-{name}", self.range_id)))
            .ok_or_else(|| {
                let names: Vec<&str> = self.machines.iter().map(|m| m.name.as_str()).collect();
                anyhow!(
                    "range {} has no machine {name}. Machines: {}",
                    self.range_id,
                    names.join(", ")
                )
            })
    }
}

impl Machine {
    pub fn check_power(&self) -> Result<()> {
        if self.powered_on {
            return Ok(());
        }
        bail!(
            "{0} is powered off. Start it with: lanista power on -n {0}",
            self.name
        )
    }

    /// The arguments for ssh. `user` and `key` may be empty.
    fn ssh_args(&self, user: &str, key: &str) -> Result<Vec<String>> {
        let user = if user.is_empty() {
            self.ssh.split('@').next().unwrap_or_default()
        } else {
            user
        };
        // ssh takes a user that starts with a dash for an option
        let is_safe = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
        if user.is_empty() || user.starts_with(['-', '.']) || !user.chars().all(is_safe) {
            bail!(
                "no usable login for {} is known; give one with --login",
                self.name
            );
        }
        if self.ip.parse::<IpAddr>().is_err() {
            bail!(
                "the address of {} is not known (is it powered on?)",
                self.name
            );
        }
        let mut args = vec![];
        if !key.is_empty() {
            args.extend(["-i", key, "-o", "IdentitiesOnly=yes"].map(str::to_owned));
        }
        args.push(format!("{user}@{}", self.ip));
        Ok(args)
    }
}

fn overview(info: &Info) -> String {
    let mut out = format!(
        "1. Connect this computer to range {} ({}), once:\n\n",
        info.range_id, info.network
    );
    out += "   lanista user wireguard > lanista.conf      import the file in the WireGuard app\n";
    if !info.tailnet.is_empty() {
        let command = format!("lanista tailnet join {}", info.tailnet);
        out += &format!("   or: {command:<39}prints the command for the Tailscale app\n");
    }
    out += "\n2. Use the machines:\n\n";
    if info.machines.is_empty() {
        return out + "   There are none yet. Deploy the range with: lanista range deploy\n";
    }
    let mut table = Table::new([
        "Machine",
        "Address",
        "Power",
        "Login",
        "Password",
        "Connect with",
    ])
    .no_wrap();
    for machine in &info.machines {
        let power = if machine.powered_on { "on" } else { "off" };
        let can_connect = !machine.rdp_file.is_empty() || !machine.ssh.is_empty();
        let how = if can_connect {
            format!("lanista connect {}", machine.name)
        } else {
            String::new()
        };
        let mut row = [
            machine.name.as_str(),
            &machine.ip,
            power,
            "unknown",
            "",
            &how,
        ];
        if machine.logins.is_empty() {
            table.row(row);
        }
        for login in &machine.logins {
            row[3] = &login.user;
            row[4] = if login.password.is_empty() {
                "(SSH key)"
            } else {
                &login.password
            };
            table.row(row);
            row = [""; 6];
        }
    }
    out += &table.render();
    if info.uses_keys {
        out += "\nThis range uses an SSH key. Get it with `lanista range machine-credentials`, unzip it, and add\n\
                --key ssh/lanista_ed25519 to `lanista connect <machine>`.\n";
    }
    out
}

fn open_rdp(machine: &Machine) -> Result<()> {
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    let name: String = machine
        .name
        .chars()
        .map(|c| if is_safe(c) { c } else { '_' })
        .collect();
    let file = format!("{name}.rdp");
    write_private_file(&file, machine.rdp_file.as_bytes())?;
    match machine.logins.first() {
        Some(login) => outln!(
            "Saved {file}. Log in as {} with password {}",
            login.user,
            login.password
        ),
        None => outln!("Saved {file}."),
    }
    let program = match std::env::consts::OS {
        "windows" => "mstsc",
        "macos" => "open",
        _ => {
            outln!("Open the file with your remote desktop app, for example Remmina.");
            return Ok(());
        }
    };
    Program::new(program)
        .arg(&file)
        .spawn()
        .with_context(|| format!("cannot start {program}"))?;
    Ok(())
}

fn run(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let info: Info = decode(&ctx.get("/range/connect")?)?;
    let Some(name) = m.args.first() else {
        out!("{}", overview(&info));
        return Ok(());
    };
    let (login, key) = (m.str("login"), m.str("key"));
    let machine = info.find(name)?;
    machine.check_power()?;
    if !machine.rdp_file.is_empty() && login.is_empty() && key.is_empty() {
        return open_rdp(machine);
    }
    let args = machine.ssh_args(login, key)?;
    let user = args[args.len() - 1].split('@').next().unwrap_or_default();
    eprintln!("ssh {}", args.join(" "));
    let password = machine
        .logins
        .iter()
        .find(|l| l.user == user)
        .map_or("", |l| l.password.as_str());
    if key.is_empty() && !password.is_empty() {
        eprintln!("Password: {password}");
    } else if key.is_empty() && info.uses_keys {
        eprintln!("This range uses an SSH key: see `lanista connect`, and give it with --key.");
    }
    let status = Program::new("ssh")
        .args(&args)
        .status()
        .context("cannot start ssh")?;
    if status.success() {
        Ok(())
    } else {
        Err(Exit(status.code().unwrap_or(255)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines() {
        let info: Info = decode(
            br#"{"rangeID":"R2","network":"10.2.0.0/16","tailnet":"team","machines":[
                {"name":"R2-web01","ip":"10.2.10.12","poweredOn":true,"logins":[{"user":"debian","password":"debian"}],"ssh":"debian@10.2.10.12"},
                {"name":"R2-dc01","ip":"10.2.10.11","logins":[{"user":"corp\\domainadmin","password":"password"}],"rdpFile":"x"},
                {"name":"R2-evil","ip":"10.2.10.13","ssh":"-oProxyCommand=x@10.2.10.13"}]}"#,
        )
        .unwrap();
        for name in ["web01", "R2-web01", "r2-WEB01"] {
            assert_eq!(info.find(name).unwrap().name, "R2-web01");
        }
        assert!(
            info.find("nope")
                .is_err_and(|e| e.to_string().contains("R2-dc01"))
        );

        let args = |machine: usize, user: &str, key: &str| {
            info.machines[machine]
                .ssh_args(user, key)
                .map(|a| a.join(" "))
        };
        assert_eq!(args(0, "", "").unwrap(), "debian@10.2.10.12");
        assert_eq!(
            args(0, "root", "k").unwrap(),
            "-i k -o IdentitiesOnly=yes root@10.2.10.12"
        );
        assert!(args(2, "", "").is_err(), "a user name became an ssh option");
        assert!(args(1, "", "").is_err() && args(0, "a b", "").is_err());

        let text = overview(&info);
        for want in [
            "lanista tailnet join team",
            "lanista connect R2-web01",
            "corp\\domainadmin",
            "unknown",
        ] {
            assert!(text.contains(want), "{want} in {text}");
        }
    }
}
