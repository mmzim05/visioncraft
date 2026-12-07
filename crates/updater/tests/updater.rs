//! Checks the update path against a signed fixture made with a throwaway key
//! (`tests/fixtures/test.pub`). The real private keys are never used in tests.

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use updater::release::{self, Release};
use updater::verify::{check_file, parse_sums, sha256_hex, verify, verify_with};
use updater::{UpdateError, keys};

type TestResult = Result<(), Box<dyn Error>>;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn text(name: &str) -> Result<String, Box<dyn Error>> {
    Ok(fs::read_to_string(fixture(name))?)
}

fn test_key() -> Result<String, Box<dyn Error>> {
    let file = text("test.pub")?;
    let line = file.lines().last().ok_or("empty test.pub")?;
    Ok(line.to_owned())
}

#[test]
fn built_in_keys_parse() -> TestResult {
    for key in keys::TRUSTED {
        minisign_verify::PublicKey::from_base64(key)?;
    }
    assert_ne!(keys::UPDATE_KEY, keys::BACKUP_KEY);
    Ok(())
}

#[test]
fn good_signature_verifies() -> TestResult {
    let sums = text("SHA256SUMS.txt")?;
    let signature = text("SHA256SUMS.txt.minisig")?;
    verify_with(&[&test_key()?], sums.as_bytes(), &signature)?;
    Ok(())
}

#[test]
fn built_in_keys_reject_the_test_signature() -> TestResult {
    let sums = text("SHA256SUMS.txt")?;
    let signature = text("SHA256SUMS.txt.minisig")?;
    assert!(matches!(
        verify(sums.as_bytes(), &signature),
        Err(UpdateError::Untrusted)
    ));
    Ok(())
}

#[test]
fn changed_data_is_rejected() -> TestResult {
    let signature = text("SHA256SUMS.txt.minisig")?;
    let forged = format!("{}\n", "0".repeat(64));
    assert!(matches!(
        verify_with(&[&test_key()?], forged.as_bytes(), &signature),
        Err(UpdateError::Untrusted)
    ));
    Ok(())
}

#[test]
fn garbage_signature_is_rejected() -> TestResult {
    assert!(matches!(
        verify_with(&[&test_key()?], b"data", "not a signature"),
        Err(UpdateError::Signature(_))
    ));
    Ok(())
}

#[test]
fn file_matches_signed_list() -> TestResult {
    let sums = text("SHA256SUMS.txt")?;
    let artifact = fs::read(fixture("artifact.txt"))?;
    check_file(&sums, "artifact.txt", &artifact)?;
    assert!(matches!(
        check_file(&sums, "artifact.txt", b"tampered"),
        Err(UpdateError::ChecksumMismatch(_))
    ));
    assert!(matches!(
        check_file(&sums, "other.bin", &artifact),
        Err(UpdateError::MissingChecksum(_))
    ));
    Ok(())
}

#[test]
fn sha256_of_abc() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn sums_parse_binary_marker_and_reject_bad_lines() -> TestResult {
    let hash = "a".repeat(64);
    let entries = parse_sums(&format!("{hash} *app.zip\n\n{hash}  other.zip\n"))?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].1, "app.zip");
    assert!(parse_sums("short  file").is_err());
    assert!(parse_sums(&format!("{hash}  ../escape")).is_err());
    assert!(parse_sums(&hash).is_err());
    Ok(())
}

fn latest(tag: &str, url: &str, extra: &str) -> String {
    format!(
        r#"{{"tag_name":"{tag}","body":"notes","draft":false,"prerelease":false{extra},
        "assets":[{{"name":"SHA256SUMS.txt","browser_download_url":"{url}","size":10}}]}}"#
    )
}

const GOOD_URL: &str =
    "https://github.com/mmzim05/visioncraft/releases/download/v0.2.0/SHA256SUMS.txt";

#[test]
fn latest_release_parses_and_compares() -> TestResult {
    let found: Release = release::parse_latest(&latest("v0.2.0", GOOD_URL, ""))?;
    assert_eq!(found.version.to_string(), "0.2.0");
    assert_eq!(found.notes, "notes");
    assert!(found.asset(release::SUMS_NAME).is_some());
    assert!(found.is_newer_than(&release::parse_version("0.1.9")?));
    assert!(!found.is_newer_than(&release::parse_version("0.2.0")?));
    assert!(!found.is_newer_than(&release::parse_version("v1.0.0")?));
    Ok(())
}

#[test]
fn look_alike_urls_are_rejected() {
    for url in [
        "https://github.com/mmzim05/visioncraft-evil/releases/download/v1/SHA256SUMS.txt",
        "http://github.com/mmzim05/visioncraft/releases/download/v1/SHA256SUMS.txt",
        "https://example.com/mmzim05/visioncraft/SHA256SUMS.txt",
    ] {
        assert!(matches!(
            release::parse_latest(&latest("v1.0.0", url, "")),
            Err(UpdateError::Url(_))
        ));
    }
}

#[test]
fn drafts_prereleases_and_bad_tags_are_rejected() {
    let draft = latest("v1.0.0", GOOD_URL, "").replace("\"draft\":false", "\"draft\":true");
    assert!(release::parse_latest(&draft).is_err());
    let pre = latest("v1.0.0", GOOD_URL, "").replace("\"prerelease\":false", "\"prerelease\":true");
    assert!(release::parse_latest(&pre).is_err());
    assert!(matches!(
        release::parse_latest(&latest("nightly", GOOD_URL, "")),
        Err(UpdateError::Version(_))
    ));
    assert!(release::parse_latest("{").is_err());
}

#[test]
fn managed_by_ignores_empty_values() {
    assert_eq!(release::managed_by_value(None), None);
    assert_eq!(release::managed_by_value(Some("  ")), None);
    assert_eq!(
        release::managed_by_value(Some("artcraft ")),
        Some("artcraft".to_owned())
    );
}
