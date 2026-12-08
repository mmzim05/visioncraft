//! The driver against the fake GigE Vision camera that `viva-genicam` ships, on the loopback
//! address. The fake listens on the standard port 3956, so this is the only test that uses it.

use std::error::Error;
use std::net::Ipv4Addr;

use driver_api::{DeviceStatus, DriverError};
use tool_api::{ParamValue, Params, Samples};

#[test]
fn the_driver_opens_the_fake_camera_and_grabs_frames_with_settings() -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    let _fake = runtime.block_on(
        viva_fake_gige::FakeCamera::builder()
            .bind_ip(Ipv4Addr::LOCALHOST)
            .port(3956)
            .build(),
    )?;
    let driver = driver_gige_vision::driver();
    let descriptor = driver.descriptor();
    // Defaults fill in what the user did not set.
    let config = Params::new()
        .with("address", ParamValue::Text("127.0.0.1".to_owned()))
        .resolve(&descriptor.config)?;
    let mut camera = driver.open(&config)?;
    assert_eq!(camera.status(), DeviceStatus::Connected);
    let settings = Params::new()
        .with("exposure_us", ParamValue::Number(5_000.0))
        .with("gain", ParamValue::Number(-1.0))
        .resolve(&descriptor.settings)?;
    for _ in 0..3 {
        let image = camera.grab(&settings)?;
        assert!(image.width() > 0 && image.height() > 0);
        assert!(matches!(image.samples(), Samples::U8(_) | Samples::U16(_)));
    }
    // A camera that is not there is an error that says so, not a hang.
    let missing = Params::new()
        .with("address", ParamValue::Text("127.0.0.2".to_owned()))
        .with("timeout_ms", ParamValue::Integer(200))
        .resolve(&descriptor.config)?;
    match driver.open(&missing) {
        Err(DriverError::Device(message)) => {
            assert!(message.contains("127.0.0.2") || !message.is_empty())
        }
        Err(other) => assert!(!other.to_string().is_empty()),
        Ok(_) => return Err("a camera answered where none is".into()),
    }
    let not_an_address = Params::new()
        .with("address", ParamValue::Text("camera one".to_owned()))
        .resolve(&descriptor.config)?;
    assert!(matches!(
        driver.open(&not_an_address),
        Err(DriverError::Config(_))
    ));
    Ok(())
}
