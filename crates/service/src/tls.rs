//! HTTPS for the API: a certificate the runtime makes for itself, and the server.
//!
//! The runtime generates a self-signed certificate the first time it starts and keeps it in its
//! data folder. A studio that connects for the first time shows the user the certificate's
//! fingerprint, and once the user confirms it, pins it. A certificate the user installs instead
//! (two PEM files in the same folder) is used as it is.

use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum_server::Handle;
use axum_server::tls_rustls::RustlsConfig;
use sha2::{Digest, Sha256};

use crate::{App, router};

/// A certificate and its private key, as PEM.
pub struct TlsIdentity {
    cert_pem: Vec<u8>,
    key_pem: Vec<u8>,
    fingerprint: String,
}

/// The SHA-256 of a DER certificate as hex pairs with colons, the form people compare.
#[must_use]
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

impl TlsIdentity {
    /// Reads `cert.pem` and `key.pem` from `folder`, or makes a self-signed pair valid for
    /// `names` (host names and addresses) and writes it there. The key file is readable by its
    /// owner only.
    ///
    /// # Errors
    ///
    /// The files cannot be read or written, or the certificate cannot be made.
    pub fn load_or_create(folder: &Path, names: &[String]) -> io::Result<Self> {
        let (cert_path, key_path) = (folder.join("cert.pem"), folder.join("key.pem"));
        if !(cert_path.exists() && key_path.exists()) {
            fs::create_dir_all(folder)?;
            let made = rcgen::generate_simple_self_signed(names.to_vec())
                .map_err(|error| io::Error::other(error.to_string()))?;
            fs::write(&cert_path, made.cert.pem())?;
            write_private(&key_path, made.signing_key.serialize_pem().as_bytes())?;
        }
        let cert_pem = fs::read(&cert_path)?;
        let key_pem = fs::read(&key_path)?;
        let der = pem_to_der(&cert_pem)?;
        Ok(Self {
            fingerprint: fingerprint(&der),
            cert_pem,
            key_pem,
        })
    }

    /// The certificate's fingerprint, for the user to confirm and the studio to pin.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The certificate as PEM.
    #[must_use]
    pub fn cert_pem(&self) -> &[u8] {
        &self.cert_pem
    }
}

/// The DER bytes of the first certificate in a PEM file.
fn pem_to_der(pem: &[u8]) -> io::Result<Vec<u8>> {
    pem::parse_many(pem)
        .map_err(|error| io::Error::other(error.to_string()))?
        .into_iter()
        .find(|block| block.tag() == "CERTIFICATE")
        .map(|block| block.into_contents())
        .ok_or_else(|| io::Error::other("the file holds no certificate"))
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

/// Serves the API over HTTPS on `addr` until `handle` is told to shut down.
///
/// # Errors
///
/// The certificate does not load, or the address cannot be bound.
pub async fn serve_tls(
    app: Arc<App>,
    addr: SocketAddr,
    identity: &TlsIdentity,
    handle: Handle<SocketAddr>,
) -> io::Result<()> {
    let config =
        RustlsConfig::from_pem(identity.cert_pem.clone(), identity.key_pem.clone()).await?;
    axum_server::bind_rustls(addr, config)
        .handle(handle)
        .serve(router(app).into_make_service_with_connect_info::<SocketAddr>())
        .await
}
