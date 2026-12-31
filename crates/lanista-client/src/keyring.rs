//! The API key in the keyring of the system. Keys are stored in the same place and form as the Go version did, so
//! that each finds the other's.

pub use system::{get, set};

#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;

    use anyhow::{Context, Result};
    use secret_service::EncryptionType;
    use secret_service::blocking::{Item, SecretService};

    /// Does something with every key that is stored for this. Without a "target", this also finds what other programs
    /// stored.
    fn each<T>(
        service: &SecretService,
        attributes: &HashMap<&str, &str>,
        what: impl Fn(&Item) -> Result<T>,
    ) -> Result<Vec<T>> {
        let found = service.search_items(attributes.clone())?;
        let open = found.unlocked.iter().map(&what);
        let locked = found.locked.iter().map(|item| {
            item.unlock()?; // asks the user
            what(item)
        });
        open.chain(locked).collect()
    }

    pub fn get(service: &str, user: &str) -> Result<String> {
        let secrets = SecretService::connect(EncryptionType::Dh)?;
        let attributes = HashMap::from([("service", service), ("username", user)]);
        let found = each(&secrets, &attributes, |item| {
            Ok(String::from_utf8(item.get_secret()?)?)
        })?;
        found
            .into_iter()
            .next()
            .context("No matching entry found in secure storage")
    }

    pub fn set(service: &str, user: &str, secret: &str) -> Result<()> {
        let secrets = SecretService::connect(EncryptionType::Dh)?;
        let mut attributes = HashMap::from([("service", service), ("username", user)]);
        let changed = each(&secrets, &attributes, |item| {
            Ok(item.set_secret(secret.as_bytes(), "text/plain")?)
        })?;
        if changed.is_empty() {
            let collection = secrets
                .get_default_collection()
                .or_else(|_| secrets.create_collection("default", "default"))?;
            collection
                .ensure_unlocked()
                .or_else(|_| collection.unlock())?;
            // As in every version since v1.0.0
            attributes.extend([("target", "default"), ("application", "rust-keyring")]);
            let label = format!("{user}@{service}");
            collection.create_item(&label, attributes, secret.as_bytes(), true, "text/plain")?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use std::collections::HashMap;

    use anyhow::{Result, ensure};
    use keyring_core::{Entry, api::CredentialStoreApi};
    use windows_native_keyring_store::Store;

    fn entry(service: &str, user: &str) -> keyring_core::Result<Entry> {
        let target = format!("{service}:{user}");
        let place = HashMap::from([("target", target.as_str())]);
        Store::new()?.build(service, user, Some(&place))
    }

    pub fn get(service: &str, user: &str) -> Result<String> {
        Ok(super::decode_blob(&entry(service, user)?.get_secret()?))
    }

    pub fn set(service: &str, user: &str, secret: &str) -> Result<()> {
        ensure!(secret.len() <= 2560, "data passed to Set was too big");
        Ok(entry(service, user)?.set_secret(secret.as_bytes())?)
    }
}

/// The Go version stored UTF-8, but read UTF-16 too, which other programs use.
#[cfg(any(windows, test))]
fn decode_blob(blob: &[u8]) -> String {
    let as_is = || String::from_utf8_lossy(blob).into_owned();
    if !blob.len().is_multiple_of(2) || (!blob.contains(&0) && std::str::from_utf8(blob).is_ok()) {
        return as_is();
    }
    let units: Vec<u16> = blob
        .as_chunks()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16(&units).unwrap_or_else(|_| as_is())
}

/// macOS protects each key with a list of the programs that may read it. The keys belong to `security`, so going
/// through it reads existing keys without a question to the user.
#[cfg(target_os = "macos")]
mod system {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use anyhow::{Context, Result, bail, ensure};

    const SECURITY: &str = "/usr/bin/security";

    pub fn get(service: &str, user: &str) -> Result<String> {
        let out = Command::new(SECURITY)
            .args(["find-generic-password", "-s", service, "-wa", user])
            .output()?;
        ensure!(out.status.success(), "secret not found in keyring");
        super::decode_keychain(&String::from_utf8_lossy(&out.stdout))
    }

    pub fn set(service: &str, user: &str, secret: &str) -> Result<()> {
        // Over stdin, because everybody can see the arguments of a program
        let command = super::keychain_command(service, user, secret);
        ensure!(command.len() <= 4095, "data passed to Set was too big");
        let mut child = Command::new(SECURITY)
            .arg("-i")
            .stdin(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(command.as_bytes())?;
        let status = child.wait()?;
        if !status.success() {
            bail!("{status}");
        }
        Ok(())
    }
}

#[cfg(any(target_os = "macos", test))]
const BASE64_PREFIX: &str = "go-keyring-base64:";

#[cfg(any(target_os = "macos", test))]
fn decode_keychain(text: &str) -> anyhow::Result<String> {
    use base64::Engine;
    let text = text.trim();
    let bytes = if let Some(encoded) = text.strip_prefix("go-keyring-encoded:") {
        hex::decode(encoded)?
    } else if let Some(encoded) = text.strip_prefix(BASE64_PREFIX) {
        base64::engine::general_purpose::STANDARD.decode(encoded)?
    } else {
        text.as_bytes().to_vec()
    };
    Ok(String::from_utf8(bytes)?)
}

#[cfg(any(target_os = "macos", test))]
fn keychain_command(service: &str, user: &str, secret: &str) -> String {
    use base64::Engine;
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\"'\"'"));
    let secret = base64::engine::general_purpose::STANDARD.encode(secret);
    format!(
        "add-generic-password -U -s {} -a {} -w {}\n",
        quote(service),
        quote(user),
        quote(&format!("{BASE64_PREFIX}{secret}"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_blobs() {
        assert_eq!(decode_blob(b"JD.secret"), "JD.secret");
        assert_eq!(decode_blob(b"JD.x"), "JD.x");
        let utf16: Vec<u8> = "JD.é".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_blob(&utf16), "JD.é");
        assert_eq!(decode_blob(b""), "");
    }

    #[test]
    fn macos_keychain() {
        assert_eq!(
            decode_keychain("go-keyring-base64:SkQuc2VjcmV0\n").unwrap(),
            "JD.secret"
        );
        assert_eq!(
            decode_keychain("go-keyring-encoded:4a442e78").unwrap(),
            "JD.x"
        );
        assert_eq!(decode_keychain("plain\n").unwrap(), "plain");
        assert!(decode_keychain("go-keyring-base64:***").is_err());
        assert_eq!(
            keychain_command("lanista-api", "https://it's", "JD.secret"),
            "add-generic-password -U -s 'lanista-api' -a 'https://it'\"'\"'s' -w 'go-keyring-base64:SkQuc2VjcmV0'\n"
        );
    }
}
