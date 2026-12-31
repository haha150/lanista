//! The Ansible that Lanista uses. The one of the system is ansible-core 2.18: older roles need it, and Debian 12 has no
//! Python for a newer one. On Debian 13 a newer one is in a folder of its own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FOLDER: &str = "/usr/local/lib/lanista/ansible";
/// In the folder, with the version. Written when the installation is complete.
pub const READY: &str = "ready";

/// Where the programs of the newer Ansible are, if this server has it.
pub fn newer() -> Option<PathBuf> {
    let folder = Path::new(FOLDER);
    folder.join(READY).is_file().then(|| folder.join("bin"))
}

const SETTINGS: [(&str, &str); 4] = [
    // What 2.18 allows: conditions that are not true or false, such as `when: some_text`. Works until 2.22.
    ("ANSIBLE_ALLOW_BROKEN_CONDITIONALS", "true"),
    // Warnings that users can do nothing about, and that fill the log
    ("ANSIBLE_DEPRECATION_WARNINGS", "false"),
    ("ANSIBLE_PYTHON_INTERPRETER", "auto_silent"),
    // From a library, at the start of every program
    ("PYTHONWARNINGS", "ignore:DSA is deprecated"),
];

/// Lets a program, and the programs that it starts, find the Ansible in `folder` first.
pub fn use_from(command: &mut Command, folder: &Path) {
    let mut path = OsString::from(folder);
    if let Some(system) = std::env::var_os("PATH") {
        path.push(":");
        path.push(system);
    }
    command.env("PATH", path).envs(SETTINGS);
}

/// Takes `use_from` back.
pub fn use_from_system(command: &mut Command) {
    for name in SETTINGS.map(|(name, _)| name).into_iter().chain(["PATH"]) {
        match std::env::var_os(name) {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_programs_of_one_version() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("lanista-test-ansible");
        std::fs::write(&program, "#!/bin/sh\necho newer\n").unwrap();
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let mut command = Command::new("lanista-test-ansible");
        use_from(&mut command, folder.path());
        assert_eq!(command.output().unwrap().stdout, b"newer\n");
        let mut nested = Command::new("sh");
        nested.args(["-c", "lanista-test-ansible"]);
        use_from(&mut nested, folder.path());
        assert_eq!(nested.output().unwrap().stdout, b"newer\n");
        use_from_system(&mut nested);
        assert!(!nested.output().unwrap().status.success());
    }
}
