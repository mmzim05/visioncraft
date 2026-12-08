//! The API over HTTPS with the runtime's own certificate, which a client pins by fingerprint.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;

use runtime::{GpuChoice, Runtime, RuntimeConfig};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use service::{App, Handle, TlsIdentity, fingerprint, serve_tls};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// Accepts exactly one certificate: the one whose fingerprint the user confirmed.
#[derive(Debug)]
struct Pinned {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if fingerprint(end_entity.as_ref()) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "the certificate is not the pinned one".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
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
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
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

// The `ring` backend has no post-quantum key exchange, which is why rustls marks it deprecated.
// The maintainer chose `ring` because it needs no more than a C compiler to build.
#[allow(deprecated)]
fn connector(pin: &str) -> Result<TlsConnector, rustls::Error> {
    let provider = Arc::new(ring::default_provider());
    let config = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned {
            fingerprint: pin.to_owned(),
            provider,
        }))
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

#[tokio::test]
async fn the_api_answers_over_https_to_a_client_that_pins_the_certificate()
-> Result<(), Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("service-tls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Off;
    config.cameras = BTreeMap::new();
    let runtime = Runtime::open(
        config,
        tool_api::Registry::new(),
        &driver_api::DriverRegistry::new(),
    )?;
    let app = App::new(runtime, &base.join("data"))?;

    let tls_folder = base.join("tls");
    let identity = TlsIdentity::load_or_create(
        &tls_folder,
        &["localhost".to_owned(), "127.0.0.1".to_owned()],
    )?;
    // Starting again gives the same certificate: the user confirmed it once.
    let again = TlsIdentity::load_or_create(&tls_folder, &["localhost".to_owned()])?;
    assert_eq!(identity.fingerprint(), again.fingerprint());
    assert_eq!(identity.fingerprint().split(':').count(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(tls_folder.join("key.pem"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the key is readable by others: {mode:o}");
    }

    let handle = Handle::new();
    let wanted: std::net::SocketAddr = "127.0.0.1:0".parse()?;
    let serving = {
        let (handle, app) = (handle.clone(), Arc::clone(&app));
        tokio::spawn(async move { serve_tls(app, wanted, &identity, handle).await })
    };
    let address = handle.listening().await.ok_or("the server did not start")?;

    // The right pin: the request goes through and the API says to sign in.
    let pin = TlsIdentity::load_or_create(&tls_folder, &[])?
        .fingerprint()
        .to_owned();
    let stream = TcpStream::connect(address).await?;
    let mut tls = connector(&pin)?
        .connect(ServerName::try_from("localhost")?, stream)
        .await?;
    tls.write_all(b"GET /api/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut answer = String::new();
    tls.read_to_string(&mut answer).await.ok();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");

    // Any other certificate is refused.
    let stream = TcpStream::connect(address).await?;
    let wrong = connector("00:11")?
        .connect(ServerName::try_from("localhost")?, stream)
        .await;
    assert!(wrong.is_err());

    handle.shutdown();
    let _ = serving.await;
    drop(app);
    let _ = std::fs::remove_dir_all(&base);
    Ok(())
}
