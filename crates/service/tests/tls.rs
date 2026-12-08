//! The runtime's own certificate: made once, kept, and the key readable by its owner only. The
//! handshake with a pinning client is tested in the `runtime-client` crate.

use service::TlsIdentity;

#[test]
fn the_certificate_is_made_once_and_the_key_is_private() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("service-tls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let identity = TlsIdentity::load_or_create(&folder, &["localhost".to_owned()])?;
    // Starting again gives the same certificate: the user confirmed it once.
    let again = TlsIdentity::load_or_create(&folder, &["other".to_owned()])?;
    assert_eq!(identity.fingerprint(), again.fingerprint());
    assert_eq!(identity.fingerprint().split(':').count(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(folder.join("key.pem"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the key is readable by others: {mode:o}");
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}
