//! The client against a real service over HTTPS on a loopback port.

use std::error::Error;
use std::sync::Arc;

use package::PackageBuilder;
use runtime::{GpuChoice, Runtime, RuntimeConfig};
use runtime_client::{Client, ClientError, fetch_fingerprint};
use service::{App, Handle, TlsIdentity, serve_tls};
use visioncore::Job;

/// A service on its own thread and Tokio runtime; the test thread uses the blocking client.
struct Server {
    data: std::path::PathBuf,
    address: String,
    handle: Handle<std::net::SocketAddr>,
    fingerprint: String,
}

fn start(name: &str) -> Result<Server, Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("client-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Software;
    let mut drivers = driver_api::DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    drivers.register_protocol(driver_modbus_tcp::driver())?;
    let runtime = Runtime::open(config, tool_api::Registry::new(), &drivers)?;
    let app = App::new(runtime, &base.join("data"))?;
    let identity = TlsIdentity::load_or_create(&base.join("tls"), &["localhost".to_owned()])?;
    let fingerprint = identity.fingerprint().to_owned();
    let handle = Handle::new();
    let (serving, wanted) = (handle.clone(), "127.0.0.1:0".parse()?);
    std::thread::spawn(move || {
        if let Ok(tokio) = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            let _ = tokio.block_on(serve_tls(Arc::clone(&app), wanted, &identity, serving));
        }
    });
    let waiter = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let address = waiter
        .block_on(handle.listening())
        .ok_or("the server did not start")?;
    Ok(Server {
        data: base.join("data"),
        address: address.to_string(),
        handle,
        fingerprint,
    })
}

#[test]
fn a_studio_pins_the_fingerprint_signs_in_and_deploys_a_program() -> Result<(), Box<dyn Error>> {
    let server = start("flow")?;

    // First contact: the fingerprint is the one the runtime made, and nothing else is trusted.
    assert_eq!(fetch_fingerprint(&server.address)?, server.fingerprint);
    let wrong = Client::connect(&server.address, "00:11")?;
    assert!(matches!(wrong.status(), Err(ClientError::Connection(_))));

    let mut client = Client::connect(&server.address, &server.fingerprint)?;
    assert!(matches!(
        client.status(),
        Err(ClientError::Runtime { status: 401, .. })
    ));
    client.setup("admin", "correct horse")?;
    client.login("admin", "correct horse")?;
    let status = client.status()?;
    assert_eq!(status.state, "deactivated");
    assert!(status.program.is_none());

    let mut builder = PackageBuilder::new();
    builder.add_job(&Job::new("empty"))?;
    let (manifest, objects) = builder.build();
    let active = client.deploy(&manifest, &objects, false)?;
    assert_eq!(client.packages()?.active.as_deref(), Some(active.as_str()));
    assert_eq!(client.status()?.program.as_deref(), Some(active.as_str()));
    // Deploying the same package again uploads nothing and still works.
    assert_eq!(client.deploy(&manifest, &objects, false)?, active);

    let scan = client.scan()?;
    assert_eq!((scan.number, scan.failed_nodes), (1, 0));
    client.set_state(true)?;
    assert_eq!(client.status()?.state, "activated");
    // An activated runtime wants the extra confirmation to deploy.
    assert!(matches!(
        client.deploy(&manifest, &objects, false),
        Err(ClientError::Runtime { status: 409, .. })
    ));
    assert_eq!(client.deploy(&manifest, &objects, true)?, active);
    // Devices: the installed drivers describe their forms, and the configuration set here is saved
    // on the runtime and reported back with each device's state.
    let drivers = client.drivers()?;
    assert!(
        drivers
            .iter()
            .any(|driver| driver.id == driver_file_camera::ID)
    );
    let modbus = drivers
        .iter()
        .find(|driver| driver.id == driver_modbus_tcp::ID)
        .ok_or("the Modbus driver is installed")?;
    assert_eq!(modbus.addresses.len(), 2, "area and address");
    assert!(client.devices()?.config.cameras.is_empty());
    let pictures = std::env::temp_dir().join(format!("client-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&pictures)?;
    let wanted = devices::DevicesConfig {
        cameras: std::collections::BTreeMap::from([(
            "cam".to_owned(),
            devices::CameraConfig {
                driver: driver_file_camera::ID.to_owned(),
                version: 1,
                config: tool_api::Params::new().with(
                    "path",
                    tool_api::ParamValue::Text(pictures.to_string_lossy().into_owned()),
                ),
            },
        )]),
        protocols: Vec::new(),
    };
    client.set_devices(&wanted)?;
    let answer = client.devices()?;
    assert_eq!(answer.config, wanted);
    // An empty folder is a camera that cannot be opened, and the reason says so.
    assert!(!answer.camera_status["cam"].connected);
    assert!(
        answer.camera_status["cam"]
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("no images")),
        "{answer:?}"
    );
    image::GrayImage::new(4, 4).save(pictures.join("a.png"))?;
    client.set_devices(&wanted)?;
    assert!(client.devices()?.camera_status["cam"].connected);
    let _ = std::fs::remove_dir_all(&pictures);
    // Guessing from one address is slowed down whatever names it tries: after six wrong
    // passwords even the right one waits.
    let mut guesser = Client::connect(&server.address, &server.fingerprint)?;
    for guess in 0..6 {
        let wrong = guesser.login(&format!("someone{guess}"), "wrong");
        assert!(matches!(
            wrong,
            Err(ClientError::Runtime { status: 401, .. })
        ));
    }
    assert!(matches!(
        guesser.login("admin", "correct horse"),
        Err(ClientError::Runtime { status: 429, .. })
    ));
    server.handle.shutdown();
    Ok(())
}

#[test]
fn crash_reports_are_listed_and_acknowledged() -> Result<(), Box<dyn Error>> {
    let server = start("crashes")?;
    let mut client = Client::connect(&server.address, &server.fingerprint)?;
    client.setup("admin", "correct horse")?;
    client.login("admin", "correct horse")?;
    assert!(client.crashes()?.is_empty());
    runtime::crash::write_report(
        &server.data,
        &runtime::crash::CrashInfo {
            version: "test".to_owned(),
            when: 7,
            thread: "scan".to_owned(),
            message: "boom".to_owned(),
            location: "here:1".to_owned(),
            context: "scan 1".to_owned(),
            backtrace: String::new(),
        },
    )?;
    let listed = client.crashes()?;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name.as_deref(), Some("crash-7.txt"));
    assert!(listed[0].text.contains("boom"));
    assert_eq!(client.acknowledge_crashes()?, 1);
    assert!(client.crashes()?.is_empty());
    Ok(())
}

#[test]
fn accounts_roles_and_passwords_are_managed_from_the_client() -> Result<(), Box<dyn Error>> {
    let server = start("accounts")?;
    let mut admin = Client::connect(&server.address, &server.fingerprint)?;
    admin.setup("admin", "correct horse")?;
    admin.login("admin", "correct horse")?;
    let before = admin.accounts()?;
    assert_eq!(
        before.accounts.get("admin").map(String::as_str),
        Some("administrator")
    );
    assert!(before.roles["administrator"].contains("manage_accounts"));

    let viewer: std::collections::BTreeSet<String> =
        ["view_status".to_owned()].into_iter().collect();
    admin.define_role("viewer", &viewer)?;
    admin.add_account("ann", "first password", "viewer")?;
    let after = admin.accounts()?;
    assert_eq!(
        after.accounts.get("ann").map(String::as_str),
        Some("viewer")
    );
    assert_eq!(after.roles["viewer"], viewer);

    // The new account signs in, may look at the status, and may not manage accounts.
    let mut ann = Client::connect(&server.address, &server.fingerprint)?;
    ann.login("ann", "first password")?;
    assert!(ann.status().is_ok());
    assert!(matches!(
        ann.accounts(),
        Err(ClientError::Runtime { status: 403, .. })
    ));
    // She changes her own password; the old one stops working.
    ann.change_password("first password", "second password")?;
    let mut again = Client::connect(&server.address, &server.fingerprint)?;
    assert!(again.login("ann", "first password").is_err());
    again.login("ann", "second password")?;
    // The administrator resets it; she is signed out and the new one works.
    admin.reset_password("ann", "third password")?;
    assert!(matches!(
        again.status(),
        Err(ClientError::Runtime { status: 401, .. })
    ));
    again.login("ann", "third password")?;

    admin.remove_account("ann")?;
    assert!(!admin.accounts()?.accounts.contains_key("ann"));
    Ok(())
}
