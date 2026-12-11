//! Building the package that goes to a runtime: the job and the compiled GPU kernels.
//!
//! The studio compiles the kernels, once per session, so no runtime ever compiles anything.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use package::{Hash, Manifest, PackageBuilder, PackageError};
use vision_gpu::{BUNDLE_PATH, GpuError, KernelBundle};
use visioncore::Job;

/// A package: its manifest and the files it names by hash.
pub type Built = (Manifest, BTreeMap<Hash, Vec<u8>>);

/// Why a package could not be built.
#[derive(Debug, thiserror::Error)]
pub enum DeployError {
    /// The kernels do not compile. The failure of the first try is kept for every later one.
    #[error("GPU kernels: {0}")]
    Kernels(&'static GpuError),
    /// The package could not be put together.
    #[error("package: {0}")]
    Package(#[from] PackageError),
}

/// The compiled kernel bundle. Compiled on the first call, which takes a moment.
///
/// # Errors
///
/// The kernels do not compile.
pub fn kernels() -> Result<&'static [u8], DeployError> {
    static BUNDLE: OnceLock<Result<Vec<u8>, GpuError>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| KernelBundle::compile().and_then(|bundle| bundle.to_bytes()))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(DeployError::Kernels)
}

/// The package for a job: the job and the kernel bundle.
///
/// # Errors
///
/// The kernels do not compile or the package cannot be built.
pub fn package(job: &Job) -> Result<Built, DeployError> {
    let mut builder = PackageBuilder::new();
    builder.add_job(job)?;
    builder.add_file(BUNDLE_PATH, kernels()?.to_vec())?;
    Ok(builder.build())
}
