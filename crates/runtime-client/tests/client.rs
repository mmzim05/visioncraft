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
    address: String,
    handle: Handle<std::net::SocketAddr>,
    fingerprint: String,
}

fn start(name: &str) -> Result<Server, Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("client-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Off;
    let runtime = Runtime::open(
        config,
        tool_api::Registry::new(),
        &driver_api::DriverRegistry::new(),
    )?;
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
