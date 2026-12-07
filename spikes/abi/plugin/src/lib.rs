//! Spike: a tool library. The only code outside `forbid(unsafe_code)` is the macro.
#![forbid(unsafe_code)]

use abi_api::{ImageView, ToolMod, ToolModRef};
use abi_stable::export_root_module;
use abi_stable::prefix_type::PrefixTypeTrait;
use abi_stable::sabi_extern_fn;
use abi_stable::std_types::{RErr, ROk, RResult, RString};

#[sabi_extern_fn]
fn descriptor() -> RString {
    r#"{"id":"spike.mean","version":1}"#.into()
}

#[sabi_extern_fn]
fn run(image: &ImageView<'_>, gain: f64) -> RResult<f64, RString> {
    match std::panic::catch_unwind(|| mean(image, gain)) {
        Ok(result) => result,
        Err(_) => RErr("tool panicked".into()),
    }
}

fn mean(image: &ImageView<'_>, gain: f64) -> RResult<f64, RString> {
    assert!(image.width != 7, "boom");
    let pixels = image.pixels.as_slice();
    if pixels.is_empty() {
        return RErr("empty image".into());
    }
    let sum: u64 = pixels.iter().map(|&pixel| u64::from(pixel)).sum();
    ROk(sum as f64 / pixels.len() as f64 * gain)
}

#[export_root_module]
fn instantiate() -> ToolModRef {
    ToolMod { descriptor, run }.leak_into_prefix()
}
