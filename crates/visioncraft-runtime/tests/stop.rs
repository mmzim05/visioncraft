//! The program stops on SIGTERM, which is what `systemctl stop` sends.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn sigterm_stops_the_runtime_with_success() -> Result<(), Box<dyn std::error::Error>> {
    let data = std::env::temp_dir().join(format!("runtime-stop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data)?;
    let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = socket.local_addr()?.port();
    drop(socket);
    let settings = data.join("runtime.toml");
    std::fs::write(
        &settings,
        format!(
            "data_dir = \"{}\"\nlisten = \"127.0.0.1:{port}\"\ngpu = \"software\"\n",
            data.display()
        ),
    )?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_visioncraft-runtime"))
        .arg(&settings)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;

    // Wait until it listens, then ask it to stop.
    let started = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        if started.elapsed() > Duration::from_secs(20) {
            child.kill()?;
            return Err("the runtime did not start listening".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let sent = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()?;
    assert!(sent.success());

    let asked = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if asked.elapsed() > Duration::from_secs(15) {
            child.kill()?;
            return Err("the runtime ignored SIGTERM".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "exit status {status}");
    let _ = std::fs::remove_dir_all(&data);
    Ok(())
}
