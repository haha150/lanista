//! TLS settings: any certificate, or only what the system trusts.
//!
//! The errors have the texts of Go's `crypto/x509`: people search for them, and the documentation quotes them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{
    AlertDescription, CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore,
    SignatureScheme,
};

/// The first of these that exists has the system's certificates, depending on the distribution.
const BUNDLES: [&str; 6] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/tls/cacert.pem",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/cert.pem",
];
const DIRECTORIES: [&str; 2] = ["/etc/ssl/certs", "/etc/pki/tls/certs"];

/// `lanista-core` has the same function, but this program stays free of that crate and its many libraries.
#[allow(deprecated)] // only because ring has no post-quantum key exchange yet
fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

pub fn client_config(trust_invalid_certs: bool) -> Result<Arc<ClientConfig>, Error> {
    let provider = provider();
    let verifier: Arc<dyn ServerCertVerifier> = if trust_invalid_certs {
        Arc::new(TrustAll(Arc::clone(&provider)))
    } else {
        Arc::new(TrustSystem {
            provider: Arc::clone(&provider),
            bundle: Trusted::bundle(),
            directories: OnceLock::new(),
        })
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// For `--trust-invalid-certs`: Proxmox has a certificate of its own making after its installation.
#[derive(Debug)]
struct TrustAll(Arc<CryptoProvider>);

impl ServerCertVerifier for TrustAll {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[derive(Debug, Default)]
struct Trusted {
    certificates: Vec<CertificateDer<'static>>,
}

impl Trusted {
    fn bundle() -> Self {
        let certificates = match std::env::var_os("SSL_CERT_FILE").filter(|path| !path.is_empty()) {
            Some(path) => read_certificates(Path::new(&path)),
            None => BUNDLES
                .iter()
                .find_map(|path| read_certificates(Path::new(path))),
        };
        Self {
            certificates: certificates.unwrap_or_default(),
        }
    }

    fn directories() -> Self {
        let directories: Vec<PathBuf> =
            match std::env::var_os("SSL_CERT_DIR").filter(|paths| !paths.is_empty()) {
                Some(paths) => std::env::split_paths(&paths).collect(),
                None => DIRECTORIES.iter().map(PathBuf::from).collect(),
            };
        let files = directories
            .iter()
            .filter_map(|directory| std::fs::read_dir(directory).ok())
            .flatten()
            .flatten();
        Self {
            certificates: files
                .filter_map(|file| read_certificates(&file.path()))
                .flatten()
                .collect(),
        }
    }

    fn verify(
        &self,
        provider: &Arc<CryptoProvider>,
        server: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        now: UnixTime,
    ) -> Result<(), Error> {
        let unknown = Error::InvalidCertificate(CertificateError::UnknownIssuer);
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(self.certificates.iter().cloned());
        let verifier =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
                .build()
                .map_err(|_| unknown)?;
        match verifier.verify_server_cert(server, others, name, &[], now) {
            // A certificate that is itself in the list needs no one to vouch for it, even if it may sign others.
            Err(_) if self.certificates.iter().any(|trusted| trusted == server) => Ok(()),
            result => result.map(|_| ()),
        }
    }
}

fn read_certificates(path: &Path) -> Option<Vec<CertificateDer<'static>>> {
    let text = std::fs::read(path).ok()?;
    Some(CertificateDer::pem_slice_iter(&text).flatten().collect())
}

/// Trusts the certificates of the system.
#[derive(Debug)]
struct TrustSystem {
    provider: Arc<CryptoProvider>,
    bundle: Trusted,
    /// Hundreds of files, so only read when the bundle does not have the certificate.
    directories: OnceLock<Trusted>,
}

impl ServerCertVerifier for TrustSystem {
    fn verify_server_cert(
        &self,
        server: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        // First what the certificate says about itself, as in Go; the libraries here begin with who signed it.
        let problem = |text: String| {
            Error::General(format!("tls: failed to verify certificate: x509: {text}"))
        };
        if let Some(text) = validity_problem(server, now) {
            return Err(problem(text));
        }
        rustls::client::verify_server_name(&ParsedCertificate::try_from(server)?, name)
            .map_err(|error| problem(name_problem(&error, name)))?;
        self.bundle
            .verify(&self.provider, server, others, name, now)
            .or_else(|_| {
                self.directories.get_or_init(Trusted::directories).verify(
                    &self.provider,
                    server,
                    others,
                    name,
                    now,
                )
            })
            .map(|()| ServerCertVerified::assertion())
            .map_err(|error| match error {
                Error::InvalidCertificate(
                    CertificateError::UnknownIssuer
                    // Such as a self-signed certificate that may sign others, which `openssl req -x509` makes
                    | CertificateError::Other(_) | CertificateError::BadSignature,
                ) => problem("certificate signed by unknown authority".into()),
                error => problem(error.to_string()),
            })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn name_problem(error: &Error, wanted: &ServerName<'_>) -> String {
    let Error::InvalidCertificate(CertificateError::NotValidForNameContext { presented, .. }) =
        error
    else {
        return error.to_string();
    };
    // rustls writes them as `DnsName("pve.lan")` and `IpAddress(10.0.0.1)`.
    let names = |kind: &str| {
        let names = presented.iter().filter_map(|name| {
            name.strip_prefix(kind)?
                .strip_prefix('(')?
                .strip_suffix(')')
        });
        names
            .map(|name| name.trim_matches('"').to_owned())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let wanted_text = wanted.to_str();
    if let ServerName::IpAddress(_) = wanted {
        match names("IpAddress") {
            none if none.is_empty() => {
                format!(
                    "cannot validate certificate for {wanted_text} because it doesn't contain any IP SANs"
                )
            }
            names => format!("certificate is valid for {names}, not {wanted_text}"),
        }
    } else {
        match names("DnsName") {
            none if none.is_empty() => {
                format!("certificate is not valid for any names, but wanted to match {wanted_text}")
            }
            names => format!("certificate is valid for {names}, not {wanted_text}"),
        }
    }
}

fn validity_problem(certificate: &[u8], now: UnixTime) -> Option<String> {
    let [not_before, not_after] = validity(certificate)?;
    let now = timestamp(now.as_secs());
    let problem = if now < not_before {
        format!("before {not_before}")
    } else if now > not_after {
        format!("after {not_after}")
    } else {
        return None;
    };
    Some(format!(
        "certificate has expired or is not yet valid: current time {now} is {problem}"
    ))
}

/// The first and the last moment of a certificate. The libraries only tell them when the signer is known.
fn validity(certificate: &[u8]) -> Option<[String; 2]> {
    const SEQUENCE: u8 = 0x30;
    const VERSION: u8 = 0xa0;
    let expect = |input, tag| {
        der_value(input)
            .filter(|(found, ..)| *found == tag)
            .map(|(_, value, rest)| (value, rest))
    };
    let (certificate, _) = expect(certificate, SEQUENCE)?;
    let (body, _) = expect(certificate, SEQUENCE)?;
    let mut rest = expect(body, VERSION).map_or(body, |(_, rest)| rest);
    for _ in ["serial number", "algorithm", "issuer"] {
        rest = der_value(rest)?.2;
    }
    let (validity, _) = expect(rest, SEQUENCE)?;
    let (tag, not_before, rest) = der_value(validity)?;
    let not_before = der_time(tag, not_before)?;
    let (tag, not_after, _) = der_value(rest)?;
    Some([not_before, der_time(tag, not_after)?])
}

/// Splits off one DER value: its tag, its content, and what follows.
fn der_value(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let mut length = usize::from(first);
    if first & 0x80 != 0 {
        let (digits, after) = rest
            .split_at_checked(usize::from(first & 0x7f))
            .filter(|(digits, _)| digits.len() <= 4)?;
        length = digits
            .iter()
            .fold(0, |length, digit| length << 8 | usize::from(*digit));
        rest = after;
    }
    let (value, rest) = rest.split_at_checked(length)?;
    Some((tag, value, rest))
}

fn der_time(tag: u8, value: &[u8]) -> Option<String> {
    const UTC_TIME: u8 = 0x17;
    let digits = std::str::from_utf8(value).ok()?.strip_suffix('Z')?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = match tag {
        UTC_TIME if digits.len() == 12 => {
            format!("{}{digits}", if digits < "50" { "20" } else { "19" })
        }
        _ if digits.len() == 14 => digits.to_owned(),
        _ => return None,
    };
    let part = |start: usize| &digits[start..start + 2];
    Some(format!(
        "{}-{}-{}T{}:{}:{}Z",
        &digits[..4],
        part(4),
        part(6),
        part(8),
        part(10),
        part(12)
    ))
}

/// Seconds since 1970 as `2026-12-24T18:00:00Z`; such texts can be compared.
fn timestamp(seconds: u64) -> String {
    let (days, second) = (seconds / 86400, seconds % 86400);
    // Counted from 1 March of the year 0, so that the leap day is the last day of a year.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (year, month) = if month < 10 {
        (year, month + 3)
    } else {
        (year + 1, month - 9)
    };
    let year = era * 400 + year;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

/// The text for an error of a connection.
pub fn error_text(error: &Error) -> String {
    match error {
        Error::General(text) => text.clone(),
        Error::AlertReceived(alert) => {
            let text = match alert {
                AlertDescription::ProtocolVersion => "protocol version not supported".into(),
                AlertDescription::UnrecognisedName => "unrecognized name".into(),
                AlertDescription::HandshakeFailure => "handshake failure".into(),
                AlertDescription::InternalError => "internal error".into(),
                AlertDescription::CertificateRequired => "certificate required".into(),
                alert => format!("{alert:?}"),
            };
            format!("remote error: tls: {text}")
        }
        Error::InvalidMessage(_) => "tls: first record does not look like a TLS handshake".into(),
        error => format!("tls: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(timestamp(1_798_070_399), "2026-12-23T23:59:59Z");
        assert_eq!(timestamp(4_102_444_800), "2100-01-01T00:00:00Z");
    }

    #[test]
    fn certificate_times() {
        assert_eq!(
            der_time(0x17, b"261224180000Z").as_deref(),
            Some("2026-12-24T18:00:00Z")
        );
        assert_eq!(
            der_time(0x17, b"991224180000Z").as_deref(),
            Some("1999-12-24T18:00:00Z")
        );
        assert_eq!(
            der_time(0x18, b"20501224180000Z").as_deref(),
            Some("2050-12-24T18:00:00Z")
        );
        assert_eq!(der_time(0x17, b"2612241800Z"), None);
        assert_eq!(validity(b"\x30\x82\xff"), None);
        assert_eq!(validity(b""), None);
    }

    fn certificate(
        names: &[&str],
        change: impl FnOnce(&mut rcgen::CertificateParams),
    ) -> CertificateDer<'static> {
        let mut params = rcgen::CertificateParams::new(
            names.iter().map(ToString::to_string).collect::<Vec<_>>(),
        )
        .unwrap();
        change(&mut params);
        params
            .self_signed(&rcgen::KeyPair::generate().unwrap())
            .unwrap()
            .into()
    }

    fn check(
        server: &CertificateDer<'_>,
        trusted: Vec<CertificateDer<'static>>,
        name: &str,
    ) -> Result<(), String> {
        let verifier = TrustSystem {
            provider: provider(),
            bundle: Trusted {
                certificates: trusted,
            },
            directories: OnceLock::from(Trusted::default()),
        };
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_798_070_399));
        let result = verifier.verify_server_cert(
            server,
            &[],
            &ServerName::try_from(name).unwrap(),
            &[],
            now,
        );
        result.map(|_| ()).map_err(|error| error_text(&error))
    }

    #[test]
    fn certificate_problems() {
        const PREFIX: &str = "tls: failed to verify certificate: x509: ";
        let good = certificate(&["pve.lan", "10.0.0.1"], |_| {});
        let problem = |certificate: &CertificateDer<'_>, name: &str| {
            check(certificate, Vec::new(), name)
                .unwrap_err()
                .strip_prefix(PREFIX)
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            problem(&good, "pve.lan"),
            "certificate signed by unknown authority"
        );
        assert_eq!(
            problem(&good, "10.0.0.2"),
            "certificate is valid for 10.0.0.1, not 10.0.0.2"
        );
        assert_eq!(
            problem(&good, "other.lan"),
            "certificate is valid for pve.lan, not other.lan"
        );

        let names_only = certificate(&["pve.lan"], |_| {});
        let want =
            "cannot validate certificate for 10.0.0.1 because it doesn't contain any IP SANs";
        assert_eq!(problem(&names_only, "10.0.0.1"), want);

        let old = certificate(&["pve.lan"], |params| {
            params.not_after = rcgen::date_time_ymd(2020, 1, 2)
        });
        let want = "certificate has expired or is not yet valid: \
                    current time 2026-12-23T23:59:59Z is after 2020-01-02T00:00:00Z";
        assert_eq!(problem(&old, "pve.lan"), want);
    }

    #[test]
    fn trusted_certificates() {
        let own = certificate(&["pve.lan"], |_| {});
        assert_eq!(check(&own, vec![own.clone()], "pve.lan"), Ok(()));
        let authority = certificate(&["pve.lan"], |params| {
            params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained)
        });
        assert_eq!(
            check(&authority, vec![own, authority.clone()], "pve.lan"),
            Ok(())
        );
        assert!(check(&authority, vec![authority.clone()], "other.lan").is_err());
        let error = check(&authority, Vec::new(), "pve.lan").unwrap_err();
        assert!(error.ends_with("signed by unknown authority"), "{error}");
    }
}
