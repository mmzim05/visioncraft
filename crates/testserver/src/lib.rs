//! A runtime behind its HTTPS service on a loopback port, for the tests of the studio and of the
//! client. The service runs on its own thread and Tokio runtime, so a test uses the blocking
//! client from its own thread.

use std::error::Error;
use std::path::PathBuf;

use runtime::{GpuChoice, Runtime, RuntimeConfig};
use service::{App, Handle, TlsIdentity, serve_tls};
use tool_api::Registry;

/// A running service and what a test needs to reach it.
pub struct Server {
    /// The runtime's data folder.
    pub data: PathBuf,
    /// The address it listens on, `host:port`.
    pub address: String,
    /// Stops the service.
    pub handle: Handle<std::net::SocketAddr>,
    /// The fingerprint of the certificate it made.
    pub fingerprint: String,
}

/// Starts a runtime with `tools` on the software GPU, the file camera and the Modbus driver, and
/// serves it over HTTPS. `name` keeps the folders of one test apart.
///
/// # Errors
///
/// The runtime or the service could not start.
pub fn start(name: &str, tools: Registry) -> Result<Server, Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("testserver-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Software;
    let mut drivers = driver_api::DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    drivers.register_protocol(driver_modbus_tcp::driver())?;
    let runtime = Runtime::open(config, tools, &drivers)?;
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
            let _ = tokio.block_on(serve_tls(app, wanted, &identity, serving));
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
