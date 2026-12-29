//! The certificate of the API.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum_server::tls_rustls::RustlsConfig;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair, KeyUsagePurpose,
};

use crate::file::{self, is_file};
use crate::logging::log;

/// The files with the certificate and its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    pub cert: PathBuf,
    pub key: PathBuf,
}

/// How often to look for a new certificate. /etc/pve does not tell about changes.
pub const CHECK_EVERY: Duration = Duration::from_secs(20);

/// What is in the files: the certificate and its key.
pub type Pair = (Vec<u8>, Vec<u8>);

impl Certificate {
    pub fn read(&self) -> std::io::Result<Pair> {
        Ok((std::fs::read(&self.cert)?, std::fs::read(&self.key)?))
    }
}

pub async fn load((cert, key): &Pair) -> std::io::Result<RustlsConfig> {
    // Our choice of cryptography; an error only means that it was made before
    let _ = Arc::unwrap_or_clone(lanista_core::tls::provider()).install_default();
    RustlsConfig::from_pem(cert.clone(), key.clone()).await
}

/// Uses a new certificate in Proxmox without a restart. Open connections stay. A change counts when two looks in a row
/// see the same, because the two files are not written at the same moment. Without a usable one, the old one stays.
pub async fn follow(
    proxmox_nodes: PathBuf,
    node: String,
    mut used: Pair,
    tls: RustlsConfig,
    every: Duration,
) {
    let mut before = None;
    let mut refused = None;
    loop {
        tokio::time::sleep(every).await;
        let (nodes, node) = (proxmox_nodes.clone(), node.clone());
        // /etc/pve can be slow
        let look = move || in_proxmox(&nodes, &node).and_then(|found| found.read().ok());
        let now = tokio::task::spawn_blocking(look).await.ok().flatten();
        let settled = now == before;
        before.clone_from(&now);
        let Some(new) = now else { continue };
        if !settled || new == used || refused.as_ref() == Some(&new) {
            continue;
        }
        match tls.reload_from_pem(new.0.clone(), new.1.clone()).await {
            Ok(()) => {
                log!("Using the new certificate from Proxmox");
                used = new;
                refused = None;
            }
            Err(e) => {
                log!("Could not use the new certificate from Proxmox, the old one stays: {e}");
                refused = Some(new);
            }
        }
    }
}

/// Which certificate to use: one that somebody uploaded to Proxmox (pveproxy-ssl), else the one that Proxmox made
/// (pve-ssl), else our own.
pub fn choose(proxmox_nodes: &Path, node: &str, root: &Path) -> Result<Certificate> {
    if let Some(found) = in_proxmox(proxmox_nodes, node) {
        return Ok(found);
    }
    log!(
        "Could not find/read a certificate and its key in {}",
        proxmox_nodes.join(node).display()
    );
    own(root)
}

fn in_proxmox(proxmox_nodes: &Path, node: &str) -> Option<Certificate> {
    let folder = proxmox_nodes.join(node);
    ["pveproxy-ssl", "pve-ssl"]
        .map(|name| Certificate {
            cert: folder.join(format!("{name}.pem")),
            key: folder.join(format!("{name}.key")),
        })
        .into_iter()
        .find(|found| is_file(&found.cert) && is_file(&found.key))
}

/// Our own certificate, which is made when it is not there.
pub fn own(root: &Path) -> Result<Certificate> {
    let own = Certificate {
        cert: root.join("cert.pem"),
        key: root.join("key.pem"),
    };
    if !is_file(&own.cert) || !is_file(&own.key) {
        generate(&own).context("could not make a certificate")?;
    }
    Ok(own)
}

/// Makes a self-signed certificate for ten years.
fn generate(target: &Certificate) -> Result<()> {
    let mut params = CertificateParams::default();
    params.serial_number = Some(1.into());
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Lanista Self-Signed Cert");
    let now = std::time::SystemTime::now();
    params.not_before = now.into();
    params.not_after = (now + std::time::Duration::from_secs(10 * 365 * 24 * 60 * 60)).into();
    params.key_usages = vec![
        KeyUsagePurpose::KeyEncipherment,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    file::write(&target.cert, cert.pem(), 0o644)?;
    file::write(&target.key, key.serialize_pem(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Reads the files as the API does.
    fn check(certificate: &Certificate) -> std::io::Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(load(&certificate.read()?)).map(|_| ())
    }

    #[tokio::test]
    async fn new_certificate_without_restart() {
        let every = Duration::from_millis(20);
        let looks = || tokio::time::sleep(every * 15);
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("pve");
        file::make_dir(&node, 0o755).unwrap();
        let make = || {
            let made = rcgen::generate_simple_self_signed(vec!["lab.example.com".into()]).unwrap();
            let pair = (made.cert.pem(), made.signing_key.serialize_pem());
            (pair.0.into_bytes(), pair.1.into_bytes())
        };
        let write = |name: &str, (cert, key): &Pair| {
            std::fs::write(node.join(format!("{name}.pem")), cert).unwrap();
            std::fs::write(node.join(format!("{name}.key")), key).unwrap();
        };
        let (first, second, third) = (make(), make(), make());
        write("pve-ssl", &first);
        let tls = load(&first).await.unwrap();
        let (nodes, seen) = (dir.path().to_owned(), tls.clone());
        tokio::spawn(follow(nodes, "pve".into(), first.clone(), seen, every));

        let start = tls.get_inner();
        looks().await;
        assert!(Arc::ptr_eq(&start, &tls.get_inner()), "nothing changed");
        write("pveproxy-ssl", &second); // uploaded
        looks().await;
        let uploaded = tls.get_inner();
        assert!(!Arc::ptr_eq(&start, &uploaded));
        write("pveproxy-ssl", &(third.0.clone(), second.1.clone())); // the key of another one
        looks().await;
        assert!(Arc::ptr_eq(&uploaded, &tls.get_inner()), "a wrong key");
        write("pveproxy-ssl", &third); // renewed
        looks().await;
        let renewed = tls.get_inner();
        assert!(!Arc::ptr_eq(&uploaded, &renewed));
        for gone in ["pveproxy-ssl.pem", "pve-ssl.pem"] {
            std::fs::rename(node.join(gone), node.join(format!("{gone}.old"))).unwrap();
        }
        looks().await;
        assert!(Arc::ptr_eq(&renewed, &tls.get_inner()), "no files");
        std::fs::rename(node.join("pve-ssl.pem.old"), node.join("pve-ssl.pem")).unwrap();
        looks().await;
        assert!(!Arc::ptr_eq(&renewed, &tls.get_inner()), "deleted");
    }

    #[test]
    fn choice() {
        let dir = tempfile::tempdir().unwrap();
        let nodes = dir.path().join("nodes");
        file::make_dir(&nodes.join("pve"), 0o755).unwrap();
        let pick = || choose(&nodes, "pve", dir.path()).unwrap();

        let made = pick();
        assert_eq!(made.cert, dir.path().join("cert.pem"));
        check(&made).unwrap();
        assert_eq!(
            made.key.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        let text = std::fs::read_to_string(&made.cert).unwrap();
        assert_eq!(pick(), made);
        assert_eq!(
            std::fs::read_to_string(&made.cert).unwrap(),
            text,
            "made a second time"
        );

        for name in ["pve-ssl", "pveproxy-ssl"] {
            std::fs::write(nodes.join(format!("pve/{name}.pem")), "").unwrap();
            assert_ne!(
                pick().cert,
                nodes.join(format!("pve/{name}.pem")),
                "without its key"
            );
            std::fs::write(nodes.join(format!("pve/{name}.key")), "").unwrap();
            assert_eq!(pick().cert, nodes.join(format!("pve/{name}.pem")));
        }
        assert!(check(&pick()).is_err(), "an empty certificate");
    }
}
