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
    install_crash_hook(settings.data_dir.clone());
    let runtime = open_runtime(&settings)?;
    let app = App::new(runtime, &settings.data_dir)?;
    let identity = TlsIdentity::load_or_create(&settings.data_dir.join("tls"), &settings.names)?;
    println!(
        "VisionCraft runtime on https://{}\ncertificate fingerprint (SHA-256): {}",
        settings.listen,
        identity.fingerprint()
    );
    // Kept until the runtime stops: dropping it withdraws the announcement.
    let _announcement = match &settings.announce_as {
        Some(name) => match discovery::announce(name, settings.listen.port()) {
            Ok(announcement) => {
                println!("announced on the local network as '{name}'");
                Some(announcement)
            }
            Err(error) => {
                eprintln!("visioncraft-runtime: not announced: {error}");
                None
            }
        },
        None => None,
    };
    // The program file may be replaced over the network by a user with the update_runtime
    // permission. The runtime then stops and the service manager starts the new file.
    if let Ok(exe) = std::env::current_exe() {
        app.allow_upgrade(&exe);
    }
    let handle = Handle::new();
    let stopper = handle.clone();
    let upgraded_app = std::sync::Arc::clone(&app);
    let upgrade_stopper = handle.clone();
    tokio::spawn(async move {
        upgraded_app.upgraded().await;
        println!("visioncraft-runtime: upgraded, stopping so the new program can start");
        upgrade_stopper.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
    });
    tokio::spawn(async move {
        if stop_signal().await {
            stopper.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
        }
    });
    serve_tls(app, settings.listen, &identity, handle).await?;
    Ok(())
}

/// Waits for Ctrl-C (SIGINT) or SIGTERM, which is what `systemctl stop` sends. Answers `false`
/// when the signals cannot be watched, so the runtime then runs until it is killed.
async fn stop_signal() -> bool {
    use tokio::signal::unix::{SignalKind, signal};
    let Ok(mut terminate) = signal(SignalKind::terminate()) else {
        return false;
    };
    tokio::select! {
        done = tokio::signal::ctrl_c() => done.is_ok(),
        _ = terminate.recv() => true,
    }
}

/// A panic in any thread writes a crash report. A panic in the scan thread also ends the process:
/// a runtime whose scan thread is gone cannot run its program, and a supervisor (systemd, for
/// example) must start it again, which it then does deactivated.
fn install_crash_hook(data_dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_owned();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_owned());
        let report = runtime::crash::CrashInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            when: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            thread: name.clone(),
            message,
            location: info.location().map_or_else(
                || "unknown".to_owned(),
                |place| format!("{}:{}", place.file(), place.line()),
            ),
            context: runtime::crash::context(),
            backtrace: std::backtrace::Backtrace::force_capture().to_string(),
        };
        if let Err(error) = runtime::crash::write_report(&data_dir, &report) {
            eprintln!("visioncraft-runtime: cannot write the crash report: {error}");
        }
        if name == "scan" {
            std::process::exit(101);
        }
    }));
}
