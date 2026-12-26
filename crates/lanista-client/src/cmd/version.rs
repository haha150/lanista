use anyhow::{Result, bail};
use serde::Deserialize;

use crate::cli::{Command, Matches};
use crate::root::{self, Ctx};
use crate::utils::{decode, print_result};
use crate::{info, release};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("version", "Prints the version of this lanista binary")
            .long(
                "Prints the version of this lanista binary.\n\
                 The version includes the SemVer version and the first\n\
                 8 character of the git commit hash of the commit\n\
                 this binary was built from.",
            )
            .run(run),
    );
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Server {
    version: String,
    /// Only for admins, and only when it is newer than `version`.
    #[serde(rename = "latestVersion")]
    latest_version: String,
    #[serde(rename = "latestURL")]
    latest_url: String,
}

fn run(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    info!("Lanista client {}", root::full_version());
    if ctx.api_key.is_empty() {
        bail!("No API key. Cannot query server version.");
    }
    // The version of the server does not depend on --range and --user
    let answer = ctx.client()?.get("/");
    let body = ctx.finish(answer)?;
    print_result(&body)?;
    for note in notes(root::version(), &decode(&body)?) {
        info!("{note}");
    }
    Ok(())
}

/// Tells what to update. The server only tells admins about a new release.
fn notes(client: &str, server: &Server) -> Vec<String> {
    let latest = &server.latest_version;
    if !latest.is_empty() {
        let mut notes = vec![format!("{latest} is available: {}", server.latest_url)];
        if release::is_newer(latest, client) {
            notes.push("  Client: lanista update client".to_owned());
        }
        notes.push("  Server: run this on it: sudo lanista-server --upgrade".to_owned());
        return notes;
    }
    other_version(client, &server.version).into_iter().collect()
}

/// Tells when the client and the server are not the same version.
pub fn other_version(client: &str, server: &str) -> Option<String> {
    let server = release::short(server);
    if release::is_newer(server, client) {
        let how = format!("lanista update client --version {server}");
        return Some(format!(
            "This client is older than the server. Update it with: {how}"
        ));
    }
    if release::is_newer(client, server) {
        let why = "Some commands may not work until an admin updates the server.";
        return Some(format!("This client is newer than the server. {why}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_to_update() {
        for (name, client, server, latest, want) in [
            ("all new", "v0.7.0", "v0.7.0+abc", "", &[][..]),
            (
                "both old",
                "v0.6.0",
                "v0.6.0+abc",
                "v0.7.0",
                &[
                    "v0.7.0 is available",
                    "lanista update client",
                    "sudo lanista-server --upgrade",
                ],
            ),
            (
                "only the server is old",
                "v0.7.0",
                "v0.6.0+abc",
                "v0.7.0",
                &["v0.7.0 is available", "sudo lanista-server --upgrade"],
            ),
            (
                "client older",
                "v0.6.0",
                "v0.7.0+abc",
                "",
                &["lanista update client --version v0.7.0"],
            ),
            (
                "client newer",
                "v0.7.0",
                "v0.6.0+abc",
                "",
                &["newer than the server"],
            ),
            ("own build", "", "dev", "", &[]),
        ] {
            let server = Server {
                version: server.into(),
                latest_version: latest.into(),
                latest_url: String::new(),
            };
            let got = notes(client, &server);
            assert_eq!(got.len(), want.len(), "{name}: {got:?}");
            assert!(
                got.iter().zip(want).all(|(note, want)| note.contains(want)),
                "{name}: {got:?}"
            );
        }
    }
}
