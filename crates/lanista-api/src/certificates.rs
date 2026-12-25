//! Finds out which servers must stay reachable to check the certificate of a website, for testing mode.

use anyhow::Context;
use rustls::pki_types::ServerName;
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);

/// One IPv4 address of a domain.
pub fn ip_from_domain(domain: &str) -> anyhow::Result<String> {
    let addresses = (domain, 0).to_socket_addrs().into_iter().flatten();
    addresses
        .map(|a| a.ip())
        .find(IpAddr::is_ipv4)
        .map(|ip| ip.to_string())
        .with_context(|| format!("could not resolve IP for the domain {domain}"))
}

/// The servers with the lists of revoked certificates (CRL and OCSP) for a website. Empty when it cannot be reached.
pub fn crl_domains_from_domain(domain: &str) -> Vec<String> {
    let chain = match certificates(domain, 443) {
        Ok(chain) => chain,
        Err(e) => {
            tracing::error!("Failed to connect to {domain}: {e:#}");
            return Vec::new();
        }
    };
    let mut domains: Vec<String> = Vec::new();
    for address in chain.iter().flat_map(|c| revocation_addresses(c)) {
        let host = url::Url::parse(&address).ok();
        let host = host.as_ref().and_then(url::Url::host_str).unwrap_or("");
        if !host.is_empty() && !domains.iter().any(|d| d.contains(host)) {
            domains.push(host.to_owned());
        }
    }
    domains
}

/// The certificate of a website and those that signed it.
fn certificates(domain: &str, port: u16) -> anyhow::Result<Vec<Vec<u8>>> {
    let name = ServerName::try_from(domain.to_owned())?;
    let addresses: Vec<_> = (domain, port).to_socket_addrs()?.collect();
    let mut stream = addresses
        .iter()
        .find_map(|a| TcpStream::connect_timeout(a, TIMEOUT).ok())
        .context("no connection")?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let config = Arc::new(lanista_core::tls::client_config(false));
    let mut tls = rustls::ClientConnection::new(config, name)?;
    while tls.is_handshaking() {
        tls.complete_io(&mut stream)?;
    }
    let chain = tls.peer_certificates().context("no certificate")?;
    Ok(chain.iter().map(|c| c.to_vec()).collect())
}

const SEQUENCE: u8 = 0x30;
const OID: u8 = 0x06;
const OCTETS: u8 = 0x04;
/// A web address in a list of names.
const URI: u8 = 0x86;
const CRL_POINTS: &[u8] = &[0x55, 0x1d, 0x1f]; // 2.5.29.31
const AUTHORITY_INFO: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 1, 1]; // 1.3.6.1.5.5.7.1.1
const OCSP: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 48, 1]; // 1.3.6.1.5.5.7.48.1

/// Splits DER into its elements (tag and content), and stops at the first broken one.
fn elements(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (&[tag, first], mut rest) = data.split_first_chunk()?;
        let mut length = usize::from(first);
        if first >= 0x80 {
            let bytes;
            (bytes, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            if bytes.is_empty() || bytes.len() > 4 {
                return None;
            }
            length = bytes.iter().fold(0, |n, b| (n << 8) | usize::from(*b));
        }
        let content;
        (content, data) = rest.split_at_checked(length)?;
        Some((tag, content))
    })
}

/// The content of the first element with this tag; empty when there is none.
fn first(data: &[u8], tag: u8) -> &[u8] {
    elements(data).find(|(t, _)| *t == tag).map_or(&[], |e| e.1)
}

/// The web addresses of the CRLs and OCSP servers in a certificate.
fn revocation_addresses(certificate: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut add = |uri: &[u8]| found.extend(String::from_utf8(uri.to_vec()));
    let signed_part = first(first(certificate, SEQUENCE), SEQUENCE);
    let extensions = first(first(signed_part, 0xa3), SEQUENCE);
    for (_, extension) in elements(extensions) {
        let list = first(first(extension, OCTETS), SEQUENCE);
        match first(extension, OID) {
            CRL_POINTS => {
                for (_, point) in elements(list) {
                    let names = first(first(point, 0xa0), 0xa0);
                    elements(names)
                        .filter(|n| n.0 == URI)
                        .for_each(|n| add(n.1));
                }
            }
            AUTHORITY_INFO => elements(list)
                .filter(|(_, access)| first(access, OID) == OCSP)
                .for_each(|(_, access)| add(first(access, URI))),
            _ => {}
        }
    }
    found.retain(|a| a.starts_with("http://") || a.starts_with("https://"));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, CrlDistributionPoint, CustomExtension, KeyPair};

    fn der(tag: u8, content: &[u8]) -> Vec<u8> {
        [&[tag, u8::try_from(content.len()).unwrap()], content].concat()
    }

    #[test]
    fn finds_the_addresses() {
        let mut params = CertificateParams::new(vec!["example.com".into()]).unwrap();
        params.crl_distribution_points = vec![CrlDistributionPoint {
            uris: vec!["http://crl.example.com/a.crl".into(), "ldap://x/".into()],
        }];
        let access = |id: &[u8], uri: &[u8]| der(SEQUENCE, &[der(OID, id), der(URI, uri)].concat());
        let issuer = [&OCSP[..7], &[2]].concat();
        let list = [
            access(&issuer, b"http://issuer.example.com/"),
            access(OCSP, b"http://ocsp.example.com"),
        ];
        params.custom_extensions = vec![CustomExtension::from_oid_content(
            &[1, 3, 6, 1, 5, 5, 7, 1, 1],
            der(SEQUENCE, &list.concat()),
        )];
        let certificate = params.self_signed(&KeyPair::generate().unwrap()).unwrap();
        let der = certificate.der();
        assert_eq!(
            revocation_addresses(der),
            ["http://crl.example.com/a.crl", "http://ocsp.example.com"]
        );
        // Broken ones must not panic
        for end in 0..der.len() {
            revocation_addresses(&der[..end]);
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(ip_from_domain("localhost").unwrap(), "127.0.0.1");
        assert!(ip_from_domain("none.invalid").is_err());
    }
}
