//! The GPU kernels, compiled ahead of time.
//!
//! The studio compiles every kernel when it deploys a job ([`KernelBundle::compile`]), checks
//! them, and puts the result in the package (at [`BUNDLE_PATH`]). A runtime loads the bundle
//! ([`Gpu::load_kernels`](crate::Gpu::load_kernels)) and prepares every pipeline when the
//! package is activated ([`Gpu::prepare`](crate::Gpu::prepare)), so no kernel is parsed or
//! compiled while a scan runs. A runtime built without the `compile` feature does not even
//! contain the WGSL text or its parser.
//!
//! What cannot move to the studio: the graphics driver turns a kernel into code for the actual
//! GPU, and only the GPU in the runtime can do that. That step happens once per kernel, in
//! `prepare`, before the first scan.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::GpuError;

/// Where a package keeps its kernel bundle.
pub const BUNDLE_PATH: &str = "kernels/gpu.bundle";

/// The layout of the bundle file. A runtime refuses a bundle with another number.
const FORMAT: u32 = 1;

/// Every kernel, checked and parsed: what a runtime loads instead of WGSL text.
#[derive(Clone, Serialize, Deserialize)]
pub struct KernelBundle {
    format: u32,
    /// The `naga` version that made the modules: a runtime must be the same version.
    naga: String,
    modules: BTreeMap<String, naga::Module>,
}

impl KernelBundle {
    /// Parses and checks every kernel.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] naming the first kernel that does not parse or does not validate.
    #[cfg(feature = "compile")]
    pub fn compile() -> Result<Self, GpuError> {
        let mut modules = BTreeMap::new();
        for (name, source) in sources() {
            let module = naga::front::wgsl::parse_str(&source).map_err(|error| {
                GpuError::Invalid(format!(
                    "kernel '{name}': {}",
                    error.emit_to_string(&source)
                ))
            })?;
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .map_err(|error| {
                GpuError::Invalid(format!(
                    "kernel '{name}': {}",
                    error.emit_to_string(&source)
                ))
            })?;
            modules.insert(name.to_owned(), module);
        }
        Ok(Self {
            format: FORMAT,
            naga: NAGA_VERSION.to_owned(),
            modules,
        })
    }

    /// The names of the kernels in the bundle.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.modules.keys().map(String::as_str)
    }

    /// The bundle without the kernel `name`: for a test of what a runtime does when a kernel is
    /// missing.
    #[must_use]
    pub fn without(mut self, name: &str) -> Self {
        self.modules.remove(name);
        self
    }

    pub(crate) fn module(&self, name: &str) -> Option<&naga::Module> {
        self.modules.get(name)
    }

    /// The bundle as bytes, for a package file.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when the modules cannot be written.
    pub fn to_bytes(&self) -> Result<Vec<u8>, GpuError> {
        postcard::to_stdvec(self).map_err(|error| GpuError::Invalid(error.to_string()))
    }

    /// Reads a bundle written by [`KernelBundle::to_bytes`].
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when the bytes are not a bundle, or were made by another version.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, GpuError> {
        let bundle: Self = postcard::from_bytes(bytes)
            .map_err(|error| GpuError::Invalid(format!("not a kernel bundle: {error}")))?;
        if bundle.format != FORMAT || bundle.naga != NAGA_VERSION {
            return Err(GpuError::Invalid(format!(
                "the kernel bundle is format {} for naga {}, this program needs format {FORMAT} \
                 for naga {NAGA_VERSION}",
                bundle.format, bundle.naga
            )));
        }
        Ok(bundle)
    }
}

/// The `naga` version this build uses (from the lock file at build time).
const NAGA_VERSION: &str = env!("VISIONCRAFT_NAGA_VERSION");

/// Every kernel by name, as WGSL text.
#[cfg(feature = "compile")]
pub(crate) fn sources() -> Vec<(&'static str, String)> {
    let mut all = Vec::new();
    all.extend(crate::blobs::kernels());
    all.extend(crate::correlate::kernels());
    all.extend(crate::filters::kernels());
    all.extend(crate::image::kernels());
    all.extend(crate::profile::kernels());
    all.extend(crate::pyramid::kernels());
    all.extend(crate::resize::kernels());
    all.extend(crate::shape::kernels());
    all
}

/// The WGSL text of one kernel.
#[cfg(feature = "compile")]
pub(crate) fn wgsl(name: &str) -> Option<String> {
    sources()
        .into_iter()
        .find(|(known, _)| *known == name)
        .map(|(_, source)| source)
}

#[cfg(all(test, feature = "compile"))]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_of_another_format_or_naga_version_is_refused() -> Result<(), GpuError> {
        let bundle = KernelBundle::compile()?;
        let mut other_format = bundle.clone();
        other_format.format += 1;
        assert!(KernelBundle::from_bytes(&other_format.to_bytes()?).is_err());
        let mut other_naga = bundle.clone();
        other_naga.naga = "0.0.1".to_owned();
        assert!(KernelBundle::from_bytes(&other_naga.to_bytes()?).is_err());
        assert!(KernelBundle::from_bytes(&bundle.to_bytes()?).is_ok());
        Ok(())
    }
}
