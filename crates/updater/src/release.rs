//! A GitHub release, and the rules for trusting one.

use semver::Version;
use serde::Deserialize;

use crate::UpdateError;

/// Every release URL must start with this. The trailing slash rules out look-alike
/// repository names such as `visioncraft-evil`.
pub const TRUSTED_URL_PREFIX: &str = "https://github.com/mmzim05/visioncraft/";

/// Name of the signed list of release file hashes.
pub const SUMS_NAME: &str = "SHA256SUMS.txt";

/// Name of the signature over [`SUMS_NAME`].
pub const SIGNATURE_NAME: &str = "SHA256SUMS.txt.minisig";

/// One file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    /// File name.
    pub name: String,
    /// Download URL.
    #[serde(rename = "browser_download_url")]
    pub url: String,
    /// Size in bytes.
    pub size: u64,
}

/// A release as the update window needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The tag, such as `v0.2.0`.
    pub tag: String,
    /// The parsed version.
    pub version: Version,
    /// Release notes (Markdown).
    pub notes: String,
    /// Attached files.
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Raw {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// Whether `url` is under this repository.
#[must_use]
pub fn is_trusted_url(url: &str) -> bool {
    url.starts_with(TRUSTED_URL_PREFIX)
}

/// Parses the JSON answer of `GET /repos/mmzim05/visioncraft/releases/latest`.
///
/// Drafts and pre-releases are refused (they are never "latest"), and so is a release
/// with any file outside the trusted URL prefix.
///
/// # Errors
///
/// [`UpdateError::Release`] for bad JSON or a draft or pre-release, [`UpdateError::Version`]
/// for a tag that is not a version, [`UpdateError::Url`] for an untrusted file URL.
pub fn parse_latest(json: &str) -> Result<Release, UpdateError> {
    let raw: Raw =
        serde_json::from_str(json).map_err(|error| UpdateError::Release(error.to_string()))?;
    if raw.draft || raw.prerelease {
        return Err(UpdateError::Release("draft or pre-release".to_owned()));
    }
    let version = parse_version(&raw.tag_name)?;
    if let Some(asset) = raw.assets.iter().find(|asset| !is_trusted_url(&asset.url)) {
        return Err(UpdateError::Url(asset.url.clone()));
    }
    Ok(Release {
        tag: raw.tag_name,
        version,
        notes: raw.body.unwrap_or_default(),
        assets: raw.assets,
    })
}

/// Parses a tag such as `v1.2.3` or `1.2.3`.
///
/// # Errors
///
/// [`UpdateError::Version`] when the tag is not a semantic version.
pub fn parse_version(tag: &str) -> Result<Version, UpdateError> {
    let text = tag.strip_prefix('v').unwrap_or(tag);
    Version::parse(text).map_err(|_| UpdateError::Version(tag.to_owned()))
}

impl Release {
    /// The attached file called `name`.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// Whether this release is newer than the running `current` version.
    #[must_use]
    pub fn is_newer_than(&self, current: &Version) -> bool {
        self.version > *current
    }
}

/// The launcher that manages this installation, from `VISIONCRAFT_MANAGED_BY`.
///
/// When set, the update window says to update in that launcher and offers no download.
#[must_use]
pub fn managed_by() -> Option<String> {
    managed_by_value(std::env::var("VISIONCRAFT_MANAGED_BY").ok().as_deref())
}

/// The testable half of [`managed_by`]: an empty value counts as not managed.
#[must_use]
pub fn managed_by_value(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}
