//! Building the package that goes to a runtime: the job and the compiled GPU kernels.
//!
//! The studio compiles the kernels, once per session, so no runtime ever compiles anything.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use package::{Hash, Manifest, PackageBuilder};
use vision_gpu::{BUNDLE_PATH, KernelBundle};
use visioncore::Job;

/// A package: its manifest and the files it names by hash.
pub type Built = (Manifest, BTreeMap<Hash, Vec<u8>>);

/// The compiled kernel bundle. Compiled on the first call, which takes a moment.
///
/// # Errors
///
/// The kernels do not compile.
pub fn kernels() -> Result<&'static [u8], String> {
    static BUNDLE: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            KernelBundle::compile()
                .and_then(|bundle| bundle.to_bytes())
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

/// The package for a job: the job and the kernel bundle.
///
/// # Errors
///
/// The kernels do not compile or the package cannot be built.
pub fn package(job: &Job) -> Result<Built, String> {
    let mut builder = PackageBuilder::new();
    builder.add_job(job).map_err(|error| error.to_string())?;
    builder
        .add_file(BUNDLE_PATH, kernels()?.to_vec())
        .map_err(|error| error.to_string())?;
    Ok(builder.build())
}
