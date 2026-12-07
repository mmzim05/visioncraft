//! Signature and checksum checks for a release.

use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};

use crate::{UpdateError, keys};

/// Checks `signature` (the text of a `.minisig` file) over `data` against the built-in keys.
///
/// # Errors
///
/// [`UpdateError::Untrusted`] when no built-in key signed `data`, or another
/// [`UpdateError`] when the signature file is malformed.
pub fn verify(data: &[u8], signature: &str) -> Result<(), UpdateError> {
    verify_with(&keys::TRUSTED, data, signature)
}

/// Checks `signature` over `data` against the given public keys (base64 lines).
///
/// Only prehashed signatures are accepted (`minisign -S -H`): the older unhashed
/// format is rejected.
///
/// # Errors
///
/// [`UpdateError::Untrusted`] when none of `keys` signed `data`, [`UpdateError::Key`] when
/// a key is malformed, or [`UpdateError::Signature`] when the signature file is malformed.
pub fn verify_with(keys: &[&str], data: &[u8], signature: &str) -> Result<(), UpdateError> {
    let signature =
        Signature::decode(signature).map_err(|error| UpdateError::Signature(error.to_string()))?;
    for key in keys {
        let key =
            PublicKey::from_base64(key).map_err(|error| UpdateError::Key(error.to_string()))?;
        if key.verify(data, &signature, false).is_ok() {
            return Ok(());
        }
    }
    Err(UpdateError::Untrusted)
}

/// The lowercase hex SHA-256 of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Parses `SHA256SUMS.txt` (the `sha256sum` format) into `(hash, file name)` pairs.
///
/// A file name may carry the binary-mode marker `*`, which is dropped. Blank lines are skipped.
///
/// # Errors
///
/// [`UpdateError::Checksums`] when a line is not `<64 hex digits>  <name>`.
pub fn parse_sums(text: &str) -> Result<Vec<(String, String)>, UpdateError> {
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let line_number = index + 1;
        let (hash, name) = line.split_once(' ').ok_or(UpdateError::Checksums {
            line: line_number,
            reason: "no file name",
        })?;
        let name = name
            .strip_prefix(' ')
            .or_else(|| name.strip_prefix('*'))
            .unwrap_or(name);
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(UpdateError::Checksums {
                line: line_number,
                reason: "hash is not 64 hex digits",
            });
        }
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err(UpdateError::Checksums {
                line: line_number,
                reason: "file name is empty or has a path",
            });
        }
        entries.push((hash.to_ascii_lowercase(), name.to_owned()));
    }
    Ok(entries)
}

/// Checks that `data` is the file `name` listed in the signed `sums` text.
///
/// # Errors
///
/// [`UpdateError::MissingChecksum`] when `name` is not listed, [`UpdateError::ChecksumMismatch`]
/// when the hash differs, or [`UpdateError::Checksums`] when `sums` is malformed.
pub fn check_file(sums: &str, name: &str, data: &[u8]) -> Result<(), UpdateError> {
    let entries = parse_sums(sums)?;
    let (expected, _) = entries
        .iter()
        .find(|(_, listed)| listed == name)
        .map(|(hash, listed)| (hash.as_str(), listed.as_str()))
        .ok_or_else(|| UpdateError::MissingChecksum(name.to_owned()))?;
    if sha256_hex(data) == expected {
        Ok(())
    } else {
        Err(UpdateError::ChecksumMismatch(name.to_owned()))
    }
}
