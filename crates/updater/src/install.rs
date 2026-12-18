//! Installing a downloaded program: pick the file, check it, replace the running one.

use std::path::Path;

use crate::UpdateError;
use crate::verify::{check_file, verify_with};

/// The release file with the studio for this machine, such as `visioncraft-studio-linux-x86_64`
/// (with `.exe` on Windows).
#[must_use]
pub fn studio_asset_name() -> String {
    asset_name(
        "visioncraft-studio",
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// The release file with the runtime for this machine.
#[must_use]
pub fn runtime_asset_name() -> String {
    asset_name(
        "visioncraft-runtime",
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// The name of a program's release file for an operating system and processor.
#[must_use]
pub fn asset_name(program: &str, os: &str, arch: &str) -> String {
    let suffix = if os == "windows" { ".exe" } else { "" };
    format!("{program}-{os}-{arch}{suffix}")
}

/// Checks a downloaded program: the signature over the checksum list must be from one of `keys`,
/// and the list must name `name` with the hash of `program`. Nothing else is trusted: a program
/// whose hash is not in the signed list is refused.
///
/// # Errors
///
/// The signature is not from a trusted key, the list has no entry for `name`, or the hash differs.
pub fn check_download_with(
    keys: &[&str],
    sums: &str,
    signature: &str,
    name: &str,
    program: &[u8],
) -> Result<(), UpdateError> {
    verify_with(keys, sums.as_bytes(), signature)?;
    check_file(sums, name, program)
}

/// [`check_download_with`] against the keys built into this program.
///
/// # Errors
///
/// As [`check_download_with`].
pub fn check_download(
    sums: &str,
    signature: &str,
    name: &str,
    program: &[u8],
) -> Result<(), UpdateError> {
    check_download_with(&crate::keys::TRUSTED, sums, signature, name, program)
}

/// Replaces the program file `target` (the running one, usually) with `bytes`. The new file is
/// written next to it and moved over it, so a failure leaves the old program whole. On Unix the
/// running program keeps running from its old file; on Windows a running program cannot be
/// overwritten, so it is moved to `<name>.old` first, which the next start may delete.
///
/// # Errors
///
/// The folder cannot be written to, or the file cannot be moved.
pub fn replace_program(target: &Path, bytes: &[u8]) -> Result<(), UpdateError> {
    let fail = |error: std::io::Error| UpdateError::Replace {
        path: target.display().to_string(),
        reason: error.to_string(),
    };
    let mut new = target.as_os_str().to_owned();
    new.push(".new");
    let new = std::path::PathBuf::from(new);
    std::fs::write(&new, bytes).map_err(fail)?;
    let moved = copy_permissions(target, &new).and_then(|()| {
        if cfg!(windows) {
            let mut old = target.as_os_str().to_owned();
            old.push(".old");
            let _ = std::fs::remove_file(&old);
            std::fs::rename(target, &old)?;
        }
        std::fs::rename(&new, target)
    });
    if let Err(error) = moved {
        let _ = std::fs::remove_file(&new);
        return Err(fail(error));
    }
    Ok(())
}

/// Gives `new` the permissions of `old`, or the usual ones for a program when `old` is gone.
fn copy_permissions(old: &Path, new: &Path) -> std::io::Result<()> {
    match std::fs::metadata(old) {
        Ok(meta) => std::fs::set_permissions(new, meta.permissions()),
        Err(_) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
            }
            Ok(())
        }
    }
}
