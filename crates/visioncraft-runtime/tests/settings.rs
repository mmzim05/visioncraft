//! The settings file of the runtime.

use runtime::{GpuChoice, State};
use visioncraft_runtime::{Settings, open_runtime};

#[test]
fn a_minimal_file_gets_the_defaults() -> Result<(), Box<dyn std::error::Error>> {
    let settings = Settings::parse("data_dir = \"/var/lib/visioncraft\"")?;
    let config = settings.runtime_config();
    assert_eq!(settings.listen.port(), 8443);
    assert_eq!(config.boot_state, State::Deactivated);
    assert_eq!(config.gpu, GpuChoice::Fastest);
    assert!(config.manual_scans_while_deactivated);
    assert!(config.cameras.is_empty());
    assert_eq!(config.device_budget, 512 * 1024 * 1024);
    Ok(())
}

#[test]
fn a_full_file_with_a_folder_camera_opens_a_runtime() -> Result<(), Box<dyn std::error::Error>> {
    let data = std::env::temp_dir().join(format!("runtime-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let text = format!(
        r#"
data_dir = "{}"
listen = "127.0.0.1:9443"
boot_state = "activated"
gpu = "software"

[cameras.cam]
driver = "vision.file-camera"
version = 1

[cameras.cam.config]
folder = {{ Text = "/tmp" }}

[[protocols]]
driver = "vision.modbus-tcp"
version = 1

[protocols.config]
listen = {{ Text = "127.0.0.1:0" }}

[[protocols.mappings]]
tag = "Squares"
writable = false

[protocols.mappings.address]
area = {{ Choice = "holding register" }}
address = {{ Integer = 0 }}
"#,
        data.display()
    );
    let settings = Settings::parse(&text)?;
    assert_eq!(settings.listen.port(), 9443);
    assert_eq!(settings.protocols.len(), 1);
    assert_eq!(settings.protocols[0].mappings[0].tag, "Squares");
    let runtime = open_runtime(&settings)?;
    assert_eq!(runtime.state(), State::Activated);
    // The Modbus link opened (on a free port) and is reported as usable.
    let (links, _) = runtime.links();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1, driver_api::DeviceStatus::Connected);
    drop(runtime);
    let _ = std::fs::remove_dir_all(&data);
    Ok(())
}

#[test]
fn an_unknown_setting_is_an_error_so_a_typo_is_not_silent() {
    assert!(Settings::parse("data_dir = \"/x\"\nlisten_port = 1").is_err());
}

#[test]
fn the_sample_file_in_packaging_is_valid() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/runtime.toml");
    let settings = Settings::load(&path)?;
    assert_eq!(settings.listen.port(), 8443);
    assert_eq!(
        settings.data_dir,
        std::path::PathBuf::from("/var/lib/visioncraft")
    );
    Ok(())
}

#[test]
fn the_gpu_cache_size_is_set_in_megabytes_and_must_make_sense()
-> Result<(), Box<dyn std::error::Error>> {
    let settings = Settings::parse("data_dir = \"/x\"\ngpu_cache_mb = 128")?;
    assert_eq!(settings.runtime_config().device_budget, 128 * 1024 * 1024);
    for bad in ["0", "15", "65537"] {
        let text = format!("data_dir = \"/x\"\ngpu_cache_mb = {bad}");
        assert!(
            Settings::parse(&text).is_err(),
            "gpu_cache_mb = {bad} must be refused"
        );
    }
    Ok(())
}

#[test]
fn the_log_folder_and_file_size_are_set_and_must_make_sense()
-> Result<(), Box<dyn std::error::Error>> {
    let settings = Settings::parse("data_dir = \"/x\"")?;
    let config = settings.runtime_config();
    assert_eq!(config.log_dir, None);
    assert_eq!(config.log_max_bytes, 10 * 1024 * 1024);
    let settings = Settings::parse("data_dir = \"/x\"\nlog_dir = \"/var/log/vc\"\nlog_max_mb = 2")?;
    let config = settings.runtime_config();
    assert_eq!(
        config.log_dir,
        Some(std::path::PathBuf::from("/var/log/vc"))
    );
    assert_eq!(config.log_max_bytes, 2 * 1024 * 1024);
    assert_eq!(config.log_folder_max_bytes, 100 * 1024 * 1024);
    let settings = Settings::parse("data_dir = \"/x\"\nlog_folder_max_mb = 500")?;
    assert_eq!(
        settings.runtime_config().log_folder_max_bytes,
        500 * 1024 * 1024
    );
    for bad in ["0", "1000001"] {
        let text = format!("data_dir = \"/x\"\nlog_folder_max_mb = {bad}");
        assert!(
            Settings::parse(&text).is_err(),
            "log_folder_max_mb = {bad} must be refused"
        );
    }
    for bad in ["0", "1025"] {
        let text = format!("data_dir = \"/x\"\nlog_max_mb = {bad}");
        assert!(
            Settings::parse(&text).is_err(),
            "log_max_mb = {bad} must be refused"
        );
    }
    Ok(())
}

#[test]
fn extra_log_folders_are_read_and_a_bad_name_or_a_relative_folder_is_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let settings = Settings::parse("data_dir = \"/x\"\n[log_extra_dirs]\nusb = \"/mnt/usb/logs\"")?;
    assert_eq!(
        settings.runtime_config().log_extra_dirs.get("usb"),
        Some(&std::path::PathBuf::from("/mnt/usb/logs"))
    );
    for bad in [
        "\"a b\" = \"/x\"",
        "usb = \"relative/dir\"",
        "\"\" = \"/x\"",
    ] {
        let text = format!("data_dir = \"/x\"\n[log_extra_dirs]\n{bad}");
        assert!(Settings::parse(&text).is_err(), "{bad} must be refused");
    }
    Ok(())
}
