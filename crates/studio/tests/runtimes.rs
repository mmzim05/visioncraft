//! The Runtimes pane against a real runtime service over HTTPS: trust by fingerprint, sign in,
//! deploy the program, activate.

use std::error::Error;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use runtime::{GpuChoice, Runtime, RuntimeConfig};
use service::{App, Handle, TlsIdentity, serve_tls};
use studio::Studio;

struct Server {
    address: String,
    handle: Handle<std::net::SocketAddr>,
    fingerprint: String,
}

fn start(name: &str) -> Result<Server, Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("studio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Software;
    let mut tools = tool_api::Registry::new();
    visiontools::register_all(&mut tools)?;
    let runtime = Runtime::open(config, tools, &driver_api::DriverRegistry::new())?;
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
        address: address.to_string(),
        handle,
        fingerprint,
    })
}

/// Steps the window until `done` holds: the calls run on other threads.
fn wait(harness: &mut Harness<'_, Studio>, done: impl Fn(&Studio) -> bool) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        harness.step();
        if done(harness.state()) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(format!("timed out: {:?}", harness.state().log()))
}

/// Focuses a text field, then types into it, a frame apart so the text reaches that field.
fn type_into(harness: &mut Harness<'_, Studio>, role: Role, label: &str, text: &str) {
    harness.get_by_role_and_label(role, label).focus();
    harness.run();
    harness.get_by_role_and_label(role, label).type_text(text);
    harness.run();
}

#[test]
fn trust_the_fingerprint_sign_in_and_deploy_from_the_pane() -> Result<(), Box<dyn Error>> {
    let server = start("pane")?;
    let file = std::env::temp_dir().join(format!("studio-runtimes-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let studio = Studio::new().with_runtimes_file(file.clone());
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1000.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Runtimes").click();
    harness.run();

    type_into(&mut harness, Role::TextInput, "Name", "Bench");
    type_into(&mut harness, Role::TextInput, "Address", &server.address);
    harness.run();
    harness.get_by_label("Add runtime").click();
    harness.run();
    assert_eq!(
        harness.state().runtimes().known().len(),
        1,
        "{:?}",
        harness.state().log()
    );
    assert!(harness.state().runtimes().known()[0].fingerprint.is_none());

    // Nothing is trusted until the user confirms the fingerprint the runtime printed.
    harness.get_by_label("Fetch fingerprint").click();
    wait(&mut harness, |studio| studio.runtimes().seen().is_some())?;
    harness.get_by_label(&server.fingerprint);
    harness.get_by_label("Trust this fingerprint").click();
    harness.run();
    assert_eq!(
        harness.state().runtimes().known()[0].fingerprint.as_deref(),
        Some(server.fingerprint.as_str())
    );
    // The choice is saved: a new studio knows it.
    let saved = std::fs::read_to_string(&file)?;
    assert!(saved.contains(&server.fingerprint));

    type_into(&mut harness, Role::TextInput, "Account", "admin");
    type_into(
        &mut harness,
        Role::PasswordInput,
        "Password",
        "correct horse",
    );
    harness.run();
    harness.get_by_label("Create the first account").click();
    wait(&mut harness, |studio| studio.runtimes().status().is_some())?;
    harness.run();
    // The port in the runtime's address differs every run: a few hundred pixels may change.
    harness.snapshot_options(
        "runtimes_signed_in",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(600),
    );

    harness.get_by_label("Deploy program").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .status()
            .is_some_and(|status| status.program.is_some())
    })?;
    let log = harness.state().log().join("\n");
    assert!(log.contains("Deployed to Bench"), "{log}");
    harness.get_by_label("Activate").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .status()
            .is_some_and(|status| status.state == "activated")
    })?;
    server.handle.shutdown();
    let _ = std::fs::remove_file(&file);
    Ok(())
}
