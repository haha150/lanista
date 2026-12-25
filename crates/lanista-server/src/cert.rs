//! The certificate of the API.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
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

/// Which certificate to use: one that somebody uploaded to Proxmox (pveproxy-ssl), else the one that Proxmox made
/// (pve-ssl), else our own.
pub fn choose(proxmox_nodes: &Path, node: &str, root: &Path) -> Result<Certificate> {
    let mut last = None;
    for name in ["pveproxy-ssl", "pve-ssl"] {
        let file = |extension: &str| proxmox_nodes.join(node).join(format!("{name}.{extension}"));
        let found = Certificate {
            cert: file("pem"),
            key: file("key"),
        };
        if is_file(&found.cert) && is_file(&found.key) {
            return Ok(found);
        }
        last = Some(found);
    }
    if let Some(Certificate { cert, key }) = last {
        log!(
            "Could not find/read {} or {}",
            cert.display(),
            key.display()
        );
    }
    own(root)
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
        let _ = std::sync::Arc::unwrap_or_clone(lanista_core::tls::provider()).install_default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let load = axum_server::tls_rustls::RustlsConfig::from_pem_file(
            &certificate.cert,
            &certificate.key,
        );
        runtime.block_on(load).map(|_| ())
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
