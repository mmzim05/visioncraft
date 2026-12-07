//! Spike: the plugin interface as `abi_stable` types.

use abi_stable::StableAbi;
use abi_stable::library::RootModule;
use abi_stable::package_version_strings;
use abi_stable::sabi_types::VersionStrings;
use abi_stable::std_types::{RResult, RSlice, RString};

/// A borrowed gray image. `pixels` points into the host's buffer: no copy.
#[repr(C)]
#[derive(StableAbi)]
pub struct ImageView<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: RSlice<'a, u8>,
}

/// What every tool library exports.
#[repr(C)]
#[derive(StableAbi)]
#[sabi(kind(Prefix(prefix_ref = ToolModRef)))]
#[sabi(missing_field(panic))]
pub struct ToolMod {
    /// JSON descriptor.
    pub descriptor: extern "C" fn() -> RString,
    /// Mean pixel value times `gain`, or an error text.
    pub run: for<'a> extern "C" fn(&ImageView<'a>, f64) -> RResult<f64, RString>,
}

impl RootModule for ToolModRef {
    abi_stable::declare_root_module_statics! {ToolModRef}
    const BASE_NAME: &'static str = "tool";
    const NAME: &'static str = "tool";
    const VERSION_STRINGS: VersionStrings = package_version_strings!();
}
