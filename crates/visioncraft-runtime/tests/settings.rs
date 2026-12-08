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
gpu = "off"

[cameras.cam]
driver = "vision.file-camera"
version = 1

[cameras.cam.config]
folder = {{ Text = "/tmp" }}
"#,
        data.display()
    );
    let settings = Settings::parse(&text)?;
    assert_eq!(settings.listen.port(), 9443);
    let runtime = open_runtime(&settings)?;
    assert_eq!(runtime.state(), State::Activated);
    drop(runtime);
    let _ = std::fs::remove_dir_all(&data);
    Ok(())
}

#[test]
fn an_unknown_setting_is_an_error_so_a_typo_is_not_silent() {
    assert!(Settings::parse("data_dir = \"/x\"\nlisten_port = 1").is_err());
}
