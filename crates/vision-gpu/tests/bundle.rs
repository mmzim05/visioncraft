//! The studio compiles every kernel when it deploys a job; the runtime only loads them.

use std::error::Error;

use tool_api::{Image, Layout};
use vision_gpu::{Gpu, KernelBundle, Preference};

type TestResult = Result<(), Box<dyn Error>>;

fn picture() -> Result<Image, Box<dyn Error>> {
    let data: Vec<u8> = (0..32 * 24 * 3).map(|i| (i * 7 % 256) as u8).collect();
    Ok(Image::from_u8(32, 24, Layout::Rgb, data)?)
}

#[test]
fn every_kernel_compiles_and_the_bundle_survives_a_round_trip() -> TestResult {
    let bundle = KernelBundle::compile()?;
    let names: Vec<&str> = bundle.names().collect();
    assert!(names.len() >= 30, "{names:?}");
    for expected in [
        "to_gray",
        "zncc_scan",
        "shape_scan",
        "blob_link",
        "profile_lines",
    ] {
        assert!(names.contains(&expected), "{expected} is missing");
    }
    let bytes = bundle.to_bytes()?;
    let back = KernelBundle::from_bytes(&bytes)?;
    assert_eq!(back.names().collect::<Vec<_>>(), names);
    assert!(KernelBundle::from_bytes(b"not a bundle").is_err());
    Ok(())
}

#[test]
fn a_gpu_with_a_bundle_runs_tools_from_it_and_prepares_every_pipeline() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    gpu.load_kernels(KernelBundle::from_bytes(
        &KernelBundle::compile()?.to_bytes()?,
    )?);
    // Every pipeline is made now, so nothing is made during a scan.
    gpu.prepare()?;
    let image = gpu.upload(&picture()?)?;
    let gray = gpu.to_gray(&image)?;
    let blurred = gpu.gaussian_blur(&gray, 1.5)?;
    assert_eq!((blurred.width(), blurred.height()), (32, 24));
    assert!(gpu.download(&blurred).is_ok());
    assert!(gpu.error_log().is_empty(), "{:?}", gpu.error_log());
    Ok(())
}

#[test]
fn a_kernel_the_bundle_lacks_is_an_error_and_never_falls_back_to_wgsl() -> TestResult {
    let gpu = Gpu::new(Preference::Software)?;
    gpu.load_kernels(KernelBundle::compile()?.without("to_gray"));
    let image = gpu.upload(&picture()?)?;
    let outcome = gpu.to_gray(&image).and_then(|gray| gpu.download(&gray));
    assert!(outcome.is_err());
    assert!(
        gpu.error_log()
            .iter()
            .any(|message| message.contains("not in the kernel bundle")),
        "{:?}",
        gpu.error_log()
    );
    Ok(())
}
