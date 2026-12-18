//! Update checks for the studio and the runtime.
//!
//! This crate holds the parts that must be right and that need no network:
//!
//! - [`keys`]: the public keys built into every program.
//! - [`verify`]: minisign signature checks, and SHA-256 checks against `SHA256SUMS.txt`.
//! - [`install`]: which release file is the program for this machine, the full check of a
//!   downloaded file, and replacing the running program file.
//! - [`release`]: parsing of a GitHub `releases/latest` answer, version comparison and
//!   the rule that only URLs under this repository are accepted.
//!
//! The studio fetches the release through `curl`, so this crate carries no HTTP or TLS
//! code. The runtime uses the same checks and does not trust the studio.

pub mod install;
pub mod keys;
pub mod release;
pub mod verify;

mod error;

pub use error::UpdateError;
pub use semver::Version;
