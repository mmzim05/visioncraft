use thiserror::Error;

use crate::hash::Hash;

/// What can go wrong with a package.
#[derive(Debug, Error)]
pub enum PackageError {
    /// Text that is not a SHA-256 hash.
    #[error("'{0}' is not a SHA-256 hash")]
    BadHash(String),
    /// A path in a manifest is not allowed (absolute, or with `..`).
    #[error("the path '{0}' is not allowed in a package")]
    BadPath(String),
    /// A file that a manifest names is not in the store.
    #[error("the file {0} is missing from the store")]
    Missing(Hash),
    /// A stored or received file does not match its hash.
    #[error("the content does not match its hash {0}")]
    Corrupt(Hash),
    /// The manifest was written by a newer version.
    #[error("the manifest has format version {found}, this build reads up to {supported}")]
    TooNew {
        /// Version in the manifest.
        found: u32,
        /// Newest version this build reads.
        supported: u32,
    },
    /// The package holds no job file.
    #[error("the package has no job file")]
    NoJob,
    /// The manifest is not in the history, so it cannot be rolled back to.
    #[error("the package {0} is not among the retained ones")]
    NotRetained(Hash),
    /// A manifest is not valid JSON, or does not have the shape of a manifest.
    #[error("invalid manifest: {0}")]
    Manifest(#[from] serde_json::Error),
    /// The job file of a package could not be read or written.
    #[error("invalid job: {0}")]
    Job(#[from] visioncore::JobError),
    /// The job file is not text.
    #[error("the job file is not UTF-8 text: {0}")]
    NotText(#[from] std::string::FromUtf8Error),
    /// A bundle file is not a valid zip archive.
    #[error("invalid bundle: {0}")]
    Bundle(#[from] zip::result::ZipError),
    /// Package data that breaks a rule, with what is wrong.
    #[error("invalid package data: {0}")]
    Invalid(String),
    /// A problem with a file on disk.
    #[error("file system: {0}")]
    Io(#[from] std::io::Error),
}
