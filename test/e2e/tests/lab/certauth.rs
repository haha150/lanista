use crate::common::*;
use lanista_e2e::runner::T;
use lanista_e2e::{CommandError, Config, Range, in_minutes, range_ip, router_wan_ip};
use std::fs::File;
use std::io::Read;

/// The options for fresh, non-interactive SSH connections from the Lanista server.
#[rustfmt::skip]
const SSH_OPTIONS: &[&str] = &[
    "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-o", "ControlMaster=no",
    "-o", "ControlPath=none", "-o", "ConnectTimeout=20", "-o", "LogLevel=ERROR",
];

/// Runs command on ip as user with the range key, from the Lanista server.
fn key_ssh(
    c: &Config,
    r: &Range,
    user: &str,
    ip: &str,
    command: &str,
) -> Result<String, CommandError> {
    let key = &machine_key_path(r);
    let start = [
        "ssh",
        "-i",
        key,
        "-o",
        "BatchMode=yes",
        "-o",
        "IdentitiesOnly=yes",
        "-o",
        "PasswordAuthentication=no",
    ];
    c.host(
        in_minutes(2),
        &[&start, SSH_OPTIONS, &[&format!("{user}@{ip}"), command]].concat(),
    )
}

/// Whether user can still log in to ip with a password over SSH, from the Lanista server.
fn password_ssh_works(c: &Config, user: &str, password: &str, ip: &str) -> bool {
    #[rustfmt::skip]
    let start = [
        "sshpass", "-p", password, "ssh", "-o", "PubkeyAuthentication=no",
        "-o", "PreferredAuthentications=password,keyboard-interactive", "-o", "NumberOfPasswordPrompts=1",
    ];
    c.host(
        in_minutes(2),
        &[&start, SSH_OPTIONS, &[&format!("{user}@{ip}"), "exit 0"]].concat(),
    )
    .is_ok()
}

fn machine_key_path(r: &Range) -> String {
    format!(
        "/opt/lanista/ranges/{}/machine-credentials/ssh/lanista_ed25519",
        r.range_id
    )
}

/// Downloads the archive with the CLI and compares it with the server's key.
fn check_machine_credentials(t: &T, c: &Config, r: &Range) {
    let path = &t
        .temp_dir()
        .join("machine-credentials.zip")
        .display()
        .to_string();
    c.cli(in_minutes(2), &["range", "machine-credentials", "-o", path])
        .or_fatal(t, "machine-credentials");
    let mut archive =
        zip::ZipArchive::new(File::open(path).or_fatal(t, "open")).or_fatal(t, "not a zip");
    let mut names: Vec<_> = archive.file_names().map(Result::unwrap).collect();
    names.sort_unstable();
    if names
        != [
            "README.txt",
            "ssh/lanista_ed25519",
            "ssh/lanista_ed25519.pub",
        ]
    {
        t.fatal(format!("archive entries = {names:?}"));
    }
    let mut public = String::new();
    archive
        .by_name("ssh/lanista_ed25519.pub")
        .or_fatal(t, "public key")
        .read_to_string(&mut public)
        .or_fatal(t, "public key");
    let on_server = c
        .host(
            in_minutes(1),
            &["cat", &format!("{}.pub", machine_key_path(r))],
        )
        .or_fatal(t, "key on the server");
    if on_server.trim() != public.trim() {
        t.fatal("downloaded public key differs from the server's range key");
    }
}

/// Phase 6, F7: root replaces the template account on a Linux VM and the router.
pub fn linux(t: &T) {
    let c = &test_user(t, &suite(t, "certauth"), "E2EKEYL");
    let r = &deploy_fixture(t, c, "certauth-linux.yml");
    let vm = find(t, r, "-e2e-a");
    let vm_ip = &range_ip(r.range_number, 10, 10);
    let root_login = |t: &T, ip: &str| {
        let out = key_ssh(c, r, "root", ip, "id -u").or_fatal(t, "key login");
        if out.trim() != "0" {
            t.fatal(format!("key login: {out:?}"));
        }
    };

    for (name, ip) in [("e2e-a", vm_ip), ("router", &router_wan_ip(r.range_number))] {
        t.run(&format!("{name} key login as root"), |t| root_login(t, ip));
        t.run(&format!("{name} template password rejected"), |t| {
            if password_ssh_works(c, "debian", "debian", ip) {
                t.fatal("template password still accepted");
            }
        });
    }

    t.run("template account removed and sshd hardened", |t| {
        let script = "getent passwd debian || echo no-debian; sed -n '/# BEGIN SSH KEY AUTH/,/# END SSH KEY AUTH/p' /etc/ssh/sshd_config";
        let res = c.guest_exec(in_minutes(5), vm.proxmox_id, 60, &["bash", "-c", script]).or_fatal(t, "guest exec");
        must_contain(t, "account check", &res.out_data, "no-debian");
        must_contain(t, "sshd block", &res.out_data, "PasswordAuthentication no");
        must_contain(t, "sshd block", &res.out_data, "PermitRootLogin prohibit-password");
    });

    t.run("machine-credentials download", |t| {
        check_machine_credentials(t, c, r)
    });

    t.run("re-run bootstrap with the key only", |t| {
        c.cli(in_minutes(10), &["range", "deploy", "-t", "bootstrap-auth"])
            .or_fatal(t, "deploy -t bootstrap-auth");
        wait_deploy(t, c, &[]);
        root_login(t, vm_ip);
    });
}

/// Phase 6, F7: a created account replaces localuser; PowerShell over SSH with the key.
/// Needs a built win2022-server-x64-standard-template.
pub fn windows(t: &T) {
    let c = &test_user(t, &suite(t, "certauth-windows"), "E2EKEYW");
    let r = &deploy_fixture(t, c, "certauth-windows.yml");
    let ip = &range_ip(r.range_number, 10, 30);
    let prints = |t: &T, what: &str, command: &str, want: &str| {
        let out = key_ssh(c, r, "lanistaprov", ip, command).or_fatal(t, what);
        must_contain(t, what, &out, want);
    };

    t.run("key login is an administrator PowerShell session", |t| {
        let is_admin = "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.SecurityIdentifier]'S-1-5-32-544')";
        prints(t, "key login", is_admin, "True");
    });
    t.run("template account removed", |t| {
        let find = "if (Get-LocalUser -Name localuser -ErrorAction SilentlyContinue) { 'present' } else { 'absent' }";
        prints(t, "localuser", find, "absent");
    });
    t.run("passwords rejected over SSH", |t| {
        if password_ssh_works(c, "localuser", "password", ip) {
            t.fatal("template password accepted over SSH");
        }
    });
    t.run("machine-credentials download", |t| {
        check_machine_credentials(t, c, r)
    });
}
