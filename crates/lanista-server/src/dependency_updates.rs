//! Ansible, Packer, its plugins and the Ansible roles, brought up to date after an update.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, anyhow};

use crate::file;
use crate::logging::log;
use crate::process::{self, command, must_run, output_of, run, stdout_of};

/// The last open source release: 1.10 and later use the BSL license.
const MIN_PACKER: &str = "1.9.5";
const PACKER_SHA256: &str = "6f8272658a6d606583c2b3deaad272233db6e84a6ee651bf17a0d46d8cea4a9c";
/// Our copy (haha150/proxmox) instead of hashicorp/proxmox.
const MIN_PACKER_PROXMOX_PLUGIN: &str = "1.2.4";
/// Newer ones are not on GitHub, where Packer 1.9 gets plugins.
const MIN_PACKER_ANSIBLE_PLUGIN: &str = "1.1.3";
/// The last one before 2.19, which rejects much of what older roles do, such as those of GOAD.
pub const MIN_ANSIBLE_CORE: &str = "2.18.20";
/// The release for ansible-core 2.18.
pub const ANSIBLE_PYPI: &str = "11.13.0";
/// For Debian 13, in a folder of its own, see `lanista_core::ansible`. The last one where conditions of older roles work.
const NEWER_ANSIBLE_CORE: &str = "2.22.1";
/// The release for it.
const NEWER_ANSIBLE_PYPI: &str = "15.1.0";
// The Ansible roles and collections and their versions are in lanista-server/ansible/requirements.yml

/// Updates Ansible and Packer when they are older than what we need.
pub fn update_programs() -> Result<()> {
    let output =
        stdout_of(command("ansible").arg("--version")).context("error checking ansible version")?;
    let version = ansible_version(&output)
        .ok_or_else(|| anyhow!("error checking ansible version: {output:?}"))?;
    if meets_minimum(version, MIN_ANSIBLE_CORE) {
        log!("Ansible version {version} meets minimum required version {MIN_ANSIBLE_CORE}");
    } else {
        log!(
            "Ansible version {version} does not meet minimum required version {MIN_ANSIBLE_CORE}. Updating..."
        );
        must_run(&format!(
            "python3 -m pip install ansible=={ANSIBLE_PYPI} ansible-core=={MIN_ANSIBLE_CORE} 'proxmoxer>=2.3' \
             --break-system-packages"
        ))?;
    }

    let output =
        stdout_of(command("packer").arg("version")).context("error checking packer version")?;
    let version = packer_version(&output)
        .ok_or_else(|| anyhow!("error checking packer version: {output:?}"))?;
    if meets_minimum(version, MIN_PACKER) {
        log!("Packer version {version} meets minimum required version {MIN_PACKER}");
    } else {
        log!(
            "Packer version {version} does not meet minimum required version {MIN_PACKER}. Updating..."
        );
        let dir = tempfile::tempdir()?;
        must_run(&install_packer(
            &format!(
                "https://releases.hashicorp.com/packer/{MIN_PACKER}/packer_{MIN_PACKER}_linux_amd64.zip"
            ),
            PACKER_SHA256,
            dir.path(),
            Path::new("/usr/local/bin/packer"),
        ))?;
    }

    // Added after the first release, so existing servers need them on update
    for (program, package) in [
        ("wimlib-imagex", "wimtools"),
        ("genisoimage", "genisoimage"),
    ] {
        if process::is_installed(program) {
            continue;
        }
        log!("Installing {package}");
        if let Err(err) = process::check(command("apt-get").args(["install", "-y", "-qq", package]))
        {
            log!(
                "Could not install {package}, which is only needed to build the Windows 10 template: {err:#}"
            );
        }
    }
    Ok(())
}

/// The script that downloads Packer and puts it in its place when the checksum is right.
fn install_packer(url: &str, sha256: &str, dir: &Path, target: &Path) -> String {
    let (dir, target) = (dir.display(), target.display());
    format!(
        "set -e
curl -fsSL -o {dir}/packer.zip {url}
echo '{sha256}  {dir}/packer.zip' | sha256sum -c --quiet -
unzip -qq -o -d {dir} {dir}/packer.zip packer
install -m 755 {dir}/packer {target}
"
    )
}

/// The first line is: ansible [core 2.15.2]
fn ansible_version(output: &str) -> Option<&str> {
    Some(
        output
            .lines()
            .next()?
            .split(' ')
            .nth(2)?
            .trim_matches(['[', ']']),
    )
}

/// For example "Packer v1.9.2", sometimes with more lines.
fn packer_version(output: &str) -> Option<&str> {
    Some(output.split_whitespace().nth(1)?.trim_start_matches('v'))
}

/// A version like 1.2.3, v1.2 or 2.19.0rc1. The second part is false for a test version, which comes before the release.
fn parse(version: &str) -> Option<(Vec<u64>, bool)> {
    let version = version.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    let version = version
        .split_once('+')
        .map_or(version, |(version, _)| version);
    let end = version
        .find(|c: char| c != '.' && !c.is_ascii_digit())
        .unwrap_or(version.len());
    let (numbers, rest) = version.split_at(end);
    let mut numbers: Vec<_> = numbers
        .trim_end_matches('.')
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    while numbers.len() > 1 && numbers.last() == Some(&0) {
        numbers.pop(); // 1.2 is the same as 1.2.0
    }
    Some((numbers, rest.is_empty()))
}

fn compare(a: &str, b: &str) -> Option<Ordering> {
    Some(parse(a)?.cmp(&parse(b)?))
}

pub fn meets_minimum(version: &str, minimum: &str) -> bool {
    match compare(version, minimum) {
        Some(order) => order != Ordering::Less,
        None => {
            log!("Error comparing version {version:?} with {minimum}");
            false
        }
    }
}

/// Installs the Packer plugins that are missing, damaged or too old.
pub fn update_packer_plugins(root: &Path) -> Result<()> {
    let folder = root.join("resources/packer/plugins");
    // Leaves out the ones that do not match their checksum
    let output = stdout_of(
        command("packer")
            .args(["plugins", "installed"])
            .env("PACKER_PLUGIN_PATH", &folder),
    )
    .context("error checking packer plugin versions")?;
    let installed = installed_plugins(&output);

    let proxmox =
        output_of("pveversion | cut -d '/' -f 2").context("error checking proxmox version")?;
    let proxmox = proxmox.trim();
    let mut proxmox_plugin = MIN_PACKER_PROXMOX_PLUGIN;
    if !meets_minimum(proxmox, "9.1.0") {
        log!(
            "Proxmox {proxmox} is older than 9.1.0: using Packer Proxmox plugin 1.2.3. \
             Upgrade Proxmox to use TPM enabled VMs with snapshots."
        );
        proxmox_plugin = "1.2.3"; // older Proxmox can only do raw format TPM drives
    }

    for (source, version) in [
        ("github.com/haha150/proxmox", proxmox_plugin),
        ("github.com/hashicorp/ansible", MIN_PACKER_ANSIBLE_PLUGIN),
    ] {
        let have = installed.get(source).copied();
        if let Some(have) = have.filter(|have| meets_minimum(have, version)) {
            log!("Packer plugin {source} version {have} meets minimum required version {version}");
            continue;
        }
        log!(
            "Installing Packer plugin {source} {version} (installed: {})",
            have.unwrap_or("none")
        );
        file::remove(&folder.join(source)).context("error removing old plugin")?;
        must_run(&format!(
            "PACKER_PLUGIN_PATH={} packer plugins install {source} v{version}",
            folder.display()
        ))?;
    }
    Ok(())
}

/// Reads the output of `packer plugins installed` into source -> newest version. A line is
/// /opt/lanista/resources/packer/plugins/github.com/hashicorp/ansible/packer-plugin-ansible_v1.1.1_x5.0_linux_amd64
fn installed_plugins(output: &str) -> BTreeMap<&str, &str> {
    let mut installed = BTreeMap::new();
    for line in output.split_whitespace() {
        let plugin = || {
            let (dir, name) = line.rsplit_once('/')?;
            let (_, source) = dir.split_once("/plugins/")?;
            let (_, version) = name.split_once("_v")?;
            Some((source, version.split('_').next()?))
        };
        let Some((source, version)) = plugin() else {
            continue;
        };
        let newest = installed.entry(source).or_insert(version);
        if meets_minimum(version, newest) {
            *newest = version;
        }
    }
    installed
}

/// Installs the required roles and collections, which are in the files of this program, for every user.
pub fn update_roles(root: &Path) -> Result<()> {
    let mut users = Vec::new();
    for entry in fs::read_dir(root.join("users")).context("error reading users directory")? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && entry.file_name() != "root" {
            users.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    users.sort_unstable();

    let install = format!("sh {}/ansible/install-addons.sh", root.display());
    // The names of the folders do not get into a shell
    let home = |user: &str| root.join("users").join(user).join(".ansible");
    for user in users {
        log!("Updating required ansible roles for user {user}");
        process::check(
            command("su")
                .args(["lanista", "-c", &install])
                .env("ANSIBLE_HOME", home(&user)),
        )
        .with_context(|| format!("installing the Ansible roles for user {user}"))?;
    }
    log!("Updating required ansible roles for user root");
    process::check(
        command("/bin/sh")
            .args(["-c", &install])
            .env("ANSIBLE_HOME", home("root")),
    )
    .context("installing the Ansible roles for user root")
}

/// Installs Ansible for a new server. The one of Debian is too old.
pub fn install_ansible() -> Result<()> {
    if file::is_file(Path::new("/usr/local/bin/ansible")) {
        return Ok(());
    }
    log!("Installing ansible with pip");
    log!("  Updating apt cache...");
    must_run("apt update")?;
    log!("  Installing python3-pip...");
    must_run("DEBIAN_FRONTEND=noninteractive apt-get -qqy install python3-pip")?;
    log!("  Installing ansible with pip...");
    must_run(&format!(
        "python3 -m pip install ansible=={ANSIBLE_PYPI} ansible-core=={MIN_ANSIBLE_CORE} netaddr==1.3.0 \
         --break-system-packages"
    ))?;
    log!("  Printing ansible version...");
    log!("{}", must_run("ansible --version")?);
    Ok(())
}

/// Installs the newer Ansible next to the one of the system. When that does not work, Lanista goes on with the old one.
pub fn install_newer_ansible() {
    let folder = Path::new(lanista_core::ansible::FOLDER);
    let ready = folder.join(lanista_core::ansible::READY);
    if fs::read_to_string(&ready).is_ok_and(|version| version.trim() == NEWER_ANSIBLE_CORE) {
        log!(
            "Ansible {NEWER_ANSIBLE_CORE} is installed in {}",
            folder.display()
        );
        return;
    }
    const PYTHON: &str = "import sys; sys.exit(sys.version_info < (3, 13))";
    if !process::check(command("python3").args(["-c", PYTHON])).is_ok() {
        log!("Python is too old for Ansible {NEWER_ANSIBLE_CORE}: Lanista uses {MIN_ANSIBLE_CORE}");
        return;
    }
    log!(
        "Installing Ansible {NEWER_ANSIBLE_CORE} in {}",
        folder.display()
    );
    let install = || {
        file::remove(folder)?;
        must_run(&newer_ansible(folder))?;
        file::write(&ready, NEWER_ANSIBLE_CORE, 0o644)
    };
    if let Err(err) = install() {
        log!(
            "Ansible {NEWER_ANSIBLE_CORE} was not installed, so Lanista uses {MIN_ANSIBLE_CORE}. The next update tries it again. {err:#}"
        );
    }
}

/// It sees the Python packages of the system, which the modules of Lanista need.
fn newer_ansible(folder: &Path) -> String {
    let folder = folder.display();
    format!(
        "set -e
umask 022
python3 -m venv --without-pip --system-site-packages {folder}
python3 -m pip --python {folder}/bin/python install --no-cache-dir ansible=={NEWER_ANSIBLE_PYPI} ansible-core=={NEWER_ANSIBLE_CORE}
{folder}/bin/ansible --version | grep -F 'core {NEWER_ANSIBLE_CORE}]'
"
    )
}

/// Installs the roles and collections that the installation itself needs, once.
pub fn install_requirements(root: &Path) -> Result<()> {
    let done = root.join("install/.ansible-requirements-installed");
    if done.exists() {
        return Ok(());
    }
    log!("Installing ansible requirements");
    log!(
        "{}",
        must_run(&format!("sh {}/ansible/install-addons.sh", root.display()))?
    );
    file::write(&done, "", 0o644)
}

/// Whether we run in a console (tty) and not over SSH (pts).
pub fn in_console() -> bool {
    run("tty | grep tty > /dev/null && echo true || echo false").trim() == "true"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins() {
        const DIR: &str = "/opt/lanista/resources/packer/plugins/github.com/";
        let output = format!(
            "{DIR}haha150/proxmox/packer-plugin-proxmox_v1.2.3_x5.0_linux_amd64\n\
             {DIR}haha150/proxmox/packer-plugin-proxmox_v1.2.4_x5.0_linux_amd64\n\
             {DIR}hashicorp/ansible/packer-plugin-ansible_v1.1.3_x5.0_linux_amd64\nsomething else\n"
        );
        let want = BTreeMap::from([
            ("github.com/haha150/proxmox", "1.2.4"),
            ("github.com/hashicorp/ansible", "1.1.3"),
        ]);
        assert_eq!(installed_plugins(&output), want);
        assert!(installed_plugins("\n").is_empty());
    }

    #[test]
    fn installer_gets_the_same_packer() {
        let tasks =
            include_str!("../../../lanista-server/ansible/proxmox-install/tasks/packer.yml");
        let url = format!("/packer/{MIN_PACKER}/packer_{MIN_PACKER}_linux_amd64.zip\n");
        assert!(tasks.contains(&url) && tasks.contains(&format!("sha256:{PACKER_SHA256}\n")));
    }

    #[test]
    fn packer_needs_its_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let (source, target) = (dir.path().join("source.zip"), dir.path().join("packer"));
        fs::write(&source, "something else").unwrap();
        let work = tempfile::tempdir().unwrap();
        let url = format!("file://{}", source.display());
        let err = process::check(command("/bin/sh").args([
            "-c",
            &install_packer(&url, PACKER_SHA256, work.path(), &target),
        ]))
        .unwrap_err();
        assert!(format!("{err:#}").contains("did NOT match"), "{err:#}");
        assert!(!target.exists());
    }

    #[test]
    fn versions() {
        for (version, minimum, want) in [
            ("2.18.20", "2.18.20", true),
            ("2.18.3", "2.18.20", false),
            ("2.19.0rc1", "2.18.20", true),
            ("2.18.20rc1", "2.18.20", false),
            ("2.18.20-beta1", "2.18.20", false),
            ("v1.10.0", "1.9.5", true),
            ("9.1", "9.1.0", true),
            ("9.0.11", "9.1.0", false),
            ("10", "9.1.0", true),
            ("1.9.5+x", "1.9.5", true),
            ("", "9.1.0", false),
            ("unknown", "9.1.0", false),
        ] {
            assert_eq!(meets_minimum(version, minimum), want, "{version} {minimum}");
        }
    }

    #[test]
    fn program_versions() {
        assert_eq!(
            ansible_version("ansible [core 2.15.2]\n  config file = None\n"),
            Some("2.15.2")
        );
        assert_eq!(ansible_version("ansible"), None);
        assert_eq!(
            packer_version("Packer v1.9.2\n\nYour version is out of date!"),
            Some("1.9.2")
        );
        assert_eq!(packer_version("\n"), None);
    }
}
