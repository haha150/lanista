//! TLS for the connections the server and the tools make.

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use std::sync::Arc;

/// The cryptography of all TLS connections. ring, because it needs no C compiler or cmake on any of our platforms.
#[allow(deprecated)] // only because ring has no post-quantum key exchange yet
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

/// Settings for a client. `insecure` accepts every certificate: Proxmox and Lanista sign their own.
pub fn client_config(insecure: bool) -> ClientConfig {
    let provider = provider();
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("ring supports TLS 1.2 and 1.3");
    if insecure {
        let verifier = Arc::new(AnyCertificate(provider));
        return config
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
    }
    let mut roots = RootCertStore::empty();
    let system = rustls_native_certs::load_native_certs();
    for e in &system.errors {
        tracing::warn!("cannot read a system certificate: {e}");
    }
    roots.add_parsable_certificates(system.certs);
    if roots.is_empty() {
        // Without any certificate every connection fails, with a clear message; the program must still start
        return config.with_root_certificates(roots).with_no_client_auth();
    }
    match WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider).build() {
        Ok(verifier) => config.with_webpki_verifier(verifier).with_no_client_auth(),
        Err(e) => {
            tracing::error!("cannot use the system certificates: {e}");
            config
                .with_root_certificates(RootCertStore::empty())
                .with_no_client_auth()
        }
    }
}

/// For the remote desktop of Windows. It uses a certificate it made itself, and with TLS 1.3, Windows 11 ends the
/// connection at the login ("internal error").
pub fn remote_desktop_config() -> ClientConfig {
    let provider = provider();
    ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .expect("ring supports TLS 1.2")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth()
}

#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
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
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The same settings for `ureq`.
pub fn ureq_config(insecure: bool) -> ureq::tls::TlsConfig {
    let system = if insecure {
        Vec::new()
    } else {
        rustls_native_certs::load_native_certs().certs
    };
    let roots: Vec<_> = system
        .iter()
        .map(|c| ureq::tls::Certificate::from_der(c).to_owned())
        .collect();
    ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::new_with_certs(&roots))
        .disable_verification(insecure)
        .unversioned_rustls_crypto_provider(provider())
        .build()
}
