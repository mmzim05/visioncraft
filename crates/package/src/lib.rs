//! VisionCraft packages.
//!
//! A package is a content-addressed set of files: the job, tags, models, templates and so
//! on, each stored under the SHA-256 hash of its content, plus a manifest that maps paths
//! to hashes. The hash of the manifest is the package's identity. A runtime keeps packages
//! in a [`Store`], activates one at a time, keeps the last few for rollback by hand, and
//! writes a deploy log. A deploy sends only the files the store is missing, and an offline
//! bundle (a zip file) carries a package between machines.
//!
//! Not in a package: node layout sidecars, device configuration and credentials.

mod error;
mod hash;
mod manifest;
mod store;

pub use error::PackageError;
pub use hash::{Hash, hash_bytes};
pub use manifest::{JOB_PATH, MANIFEST_VERSION, Manifest, PackageBuilder, check_path};
pub use store::{RETAINED, Store};
