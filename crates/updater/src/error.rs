/// Why an update check or a download check failed.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// A public key could not be read.
    #[error("bad public key: {0}")]
    Key(String),
    /// The signature file is malformed.
    #[error("bad signature file: {0}")]
    Signature(String),
    /// The signature does not match the data for any trusted key.
    #[error("signature does not match any trusted key")]
    Untrusted,
    /// A line of `SHA256SUMS.txt` is malformed.
    #[error("bad checksum line {line}: {reason}")]
    Checksums {
        /// One-based line number.
        line: usize,
        /// What is wrong with the line.
        reason: &'static str,
    },
    /// `SHA256SUMS.txt` has no entry for the file.
    #[error("no checksum listed for {0}")]
    MissingChecksum(String),
    /// The file's SHA-256 differs from the signed list.
    #[error("checksum mismatch for {0}")]
    ChecksumMismatch(String),
    /// The release answer is not valid JSON of the expected shape.
    #[error("bad release answer: {0}")]
    Release(String),
    /// The release version is not a semantic version.
    #[error("bad version {0:?}")]
    Version(String),
    /// A release URL is not under this repository.
    #[error("untrusted release URL {0}")]
    Url(String),
    /// The program file could not be replaced.
    #[error("cannot replace {path}: {reason}")]
    Replace {
        /// The file that should have been replaced.
        path: String,
        /// What the system said.
        reason: String,
    },
}
