//! `visioncraft-runtime [settings.toml]`: runs deployed programs and serves the API over HTTPS.

use std::path::PathBuf;
use std::process::ExitCode;

use service::{App, Handle, TlsIdentity, serve_tls};
use visioncraft_runtime::{Settings, StartError, open_runtime};

#[tokio::main]
async fn main() -> ExitCode {
    let path = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("runtime.toml"), PathBuf::from);
    match run(&path).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("visioncraft-runtime: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(path: &std::path::Path) -> Result<(), StartError> {
    let settings = Settings::load(path)?;
    let runtime = open_runtime(&settings)?;
    let app = App::new(runtime, &settings.data_dir)?;
    let identity = TlsIdentity::load_or_create(&settings.data_dir.join("tls"), &settings.names)?;
    println!(
        "VisionCraft runtime on https://{}\ncertificate fingerprint (SHA-256): {}",
        settings.listen,
        identity.fingerprint()
    );
    let handle = Handle::new();
    let stopper = handle.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stopper.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
        }
    });
    serve_tls(app, settings.listen, &identity, handle).await?;
    Ok(())
}
