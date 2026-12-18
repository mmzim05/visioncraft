//! The Runtimes pane against a real runtime service over HTTPS: trust by fingerprint, sign in,
//! deploy the program, activate.

use std::error::Error;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::Studio;

fn start(name: &str) -> Result<testserver::Server, Box<dyn Error>> {
    let mut tools = tool_api::Registry::new();
    visiontools::register_all(&mut tools)?;
    testserver::start(&format!("studio-{name}"), tools)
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
    let studio = Studio::new()
        .with_example()
        .with_runtimes_file(file.clone());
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

    // The review: the runtime has no camera named cam yet, which the program grabs from. The
    // warning is shown, and the deploy waits for the user to accept it.
    harness.get_by_label_contains("no camera with that name");
    harness.get_by_label("Deploy program").click();
    harness.run();
    assert!(
        harness
            .state()
            .runtimes()
            .status()
            .is_some_and(|status| status.program.is_none())
    );
    harness
        .get_by_label("Deploy despite these warnings")
        .click();
    harness.run();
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

    // The Devices pane reads the runtime's devices and drivers, edits a draft and applies it.
    harness.get_by_label("Devices").click();
    wait(&mut harness, |studio| {
        studio.runtimes().devices().is_loaded()
    })?;
    let pictures =
        std::env::temp_dir().join(format!("studio-device-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&pictures)?;
    image::GrayImage::new(4, 4).save(pictures.join("a.png"))?;
    type_into(&mut harness, Role::TextInput, "Camera name", "cam");
    harness.get_by_label("Add camera").click();
    harness.run();
    assert!(
        harness
            .state()
            .runtimes()
            .devices()
            .draft()
            .cameras
            .contains_key("cam")
    );
    assert!(harness.state().runtimes().devices().changed());
    type_into(
        &mut harness,
        Role::TextInput,
        "File or folder",
        &pictures.display().to_string(),
    );
    harness.get_by_label("Add protocol").scroll_to_me();
    harness.run();
    harness.get_by_label("Add protocol").click();
    harness.run();
    assert_eq!(
        harness.state().runtimes().devices().draft().protocols.len(),
        1
    );
    harness.get_by_label("Add a tag").scroll_to_me();
    harness.run();
    harness.get_by_label("Add a tag").click();
    harness.run();
    harness.get_by_label("Apply to the runtime").scroll_to_me();
    harness.run();
    harness.get_by_label("Apply to the runtime").click();
    wait(&mut harness, |studio| {
        !studio.runtimes().devices().changed()
    })?;
    let applied = harness.state().runtimes().devices().draft().clone();
    assert_eq!(applied.cameras.len(), 1);
    assert_eq!(
        applied.protocols[0].mappings.len(),
        1,
        "the empty mapping was sent too"
    );
    let log = harness.state().log().join("\n");
    assert!(log.contains("Devices applied to Bench"), "{log}");

    // With the camera set up the review has nothing to say.
    harness.get_by_label("Runtimes").click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("no camera with that name")
            .is_none()
    );
    // A scan on the runtime brings its image, tag values and node timings back into the studio.
    assert!(!harness.state().has_image());
    harness.get_by_label("Scan now").scroll_to_me();
    harness.run();
    harness.get_by_label("Scan now").click();
    wait(&mut harness, |studio| studio.has_image())?;
    let count = harness
        .state()
        .project()
        .job
        .tags
        .tags
        .values()
        .find(|tag| tag.name == "Blob count")
        .map(|tag| tag.id)
        .ok_or("the example has a Blob count tag")?;
    assert!(
        harness.state().tag_values().contains_key(&count),
        "the tag value came back from the runtime"
    );
    let grab = harness
        .state()
        .project()
        .job
        .graph
        .nodes
        .iter()
        .find(|(_, node)| node.name == "Acquire")
        .map(|(id, _)| *id)
        .ok_or("the example has an Acquire node")?;
    assert!(
        harness.state().timings().of(&grab).is_some(),
        "node timings came back too"
    );
    let _ = std::fs::remove_dir_all(&pictures);
    server.handle.shutdown();
    let _ = std::fs::remove_file(&file);
    Ok(())
}

#[test]
fn the_pane_shows_the_crash_reports_and_acknowledges_them() -> Result<(), Box<dyn Error>> {
    let server = start("crashpane")?;
    runtime::crash::write_report(
        &server.data,
        &runtime::crash::CrashInfo {
            version: "test".to_owned(),
            when: 7,
            thread: "scan".to_owned(),
            message: "boom in the scan".to_owned(),
            location: "here:1".to_owned(),
            context: "scan 1".to_owned(),
            backtrace: String::new(),
        },
    )?;
    let file =
        std::env::temp_dir().join(format!("studio-crash-runtimes-{}.json", std::process::id()));
    std::fs::write(
        &file,
        format!(
            r#"[{{"name":"Bench","address":"{}","fingerprint":"{}"}}]"#,
            server.address, server.fingerprint
        ),
    )?;
    let studio = Studio::new().with_example().with_runtimes_file(file);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1000.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Runtimes").click();
    harness.run();
    harness.get_by_label_contains("Bench").click();
    harness.run();
    type_into(&mut harness, Role::TextInput, "Account", "admin");
    type_into(
        &mut harness,
        Role::PasswordInput,
        "Password",
        "correct horse",
    );
    harness.get_by_label("Create the first account").click();
    wait(&mut harness, |studio| studio.runtimes().status().is_some())?;
    harness.run();
    assert_eq!(harness.state().runtimes().crash_count(), 1);
    harness.get_by_label_contains("The runtime crashed 1 time(s)");
    harness.get_by_label("crash-7.txt").click();
    harness.run();
    harness.get_by_label_contains("boom in the scan");

    harness
        .get_by_label("Acknowledge the crash reports")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Acknowledge the crash reports")
        .click();
    wait(&mut harness, |studio| studio.runtimes().crash_count() == 0)?;
    harness.run();
    assert!(
        harness
            .query_by_label_contains("The runtime crashed")
            .is_none()
    );
    Ok(())
}

#[test]
fn the_pane_manages_the_accounts_of_a_runtime() -> Result<(), Box<dyn Error>> {
    let server = start("accountspane")?;
    let file = std::env::temp_dir().join(format!(
        "studio-accounts-runtimes-{}.json",
        std::process::id()
    ));
    std::fs::write(
        &file,
        format!(
            r#"[{{"name":"Bench","address":"{}","fingerprint":"{}"}}]"#,
            server.address, server.fingerprint
        ),
    )?;
    let studio = Studio::new().with_example().with_runtimes_file(file);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1400.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Runtimes").click();
    harness.run();
    harness.get_by_label_contains("Bench").click();
    harness.run();
    type_into(&mut harness, Role::TextInput, "Account", "admin");
    type_into(
        &mut harness,
        Role::PasswordInput,
        "Password",
        "correct horse",
    );
    harness.get_by_label("Create the first account").click();
    wait(&mut harness, |studio| studio.runtimes().status().is_some())?;
    harness.run();

    // Opening the section reads the accounts.
    harness.get_by_label("Accounts").click();
    wait(&mut harness, |studio| {
        studio.runtimes().accounts().is_loaded()
    })?;
    harness.run();
    harness.get_by_label("administrator");

    // A role, then an account with it.
    type_into(&mut harness, Role::TextInput, "Role name", "viewer");
    harness.get_by_label("view_status").scroll_to_me();
    harness.run();
    harness.get_by_label("view_status").click();
    harness.run();
    harness.get_by_label("Save the role").scroll_to_me();
    harness.run();
    harness.get_by_label("Save the role").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .accounts()
            .answer()
            .is_some_and(|answer| answer.roles.contains_key("viewer"))
    })?;
    harness.run();
    type_into(&mut harness, Role::TextInput, "New account name", "ann");
    type_into(
        &mut harness,
        Role::PasswordInput,
        "First password",
        "first password",
    );
    harness
        .get_by_role_and_label(Role::PasswordInput, "First password")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("Add account").scroll_to_me();
    harness.run();
    harness.get_by_label("Add account").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .accounts()
            .answer()
            .is_some_and(|answer| answer.accounts.contains_key("ann"))
    })?;
    harness.run();
    let role = harness
        .state()
        .runtimes()
        .accounts()
        .answer()
        .and_then(|answer| answer.accounts.get("ann").cloned());
    assert!(role.is_some(), "{:?}", harness.state().log());

    // Removing asks first; "Keep it" leaves the account, "Yes, remove it" removes it.
    let remove = harness.get_all_by_label("Remove").count();
    assert_eq!(remove, 2, "one button for each account");
    let buttons: Vec<_> = harness.get_all_by_label("Remove").collect();
    buttons[1].click();
    harness.run();
    harness.get_by_label_contains("Remove the account ann?");
    harness.get_by_label("Keep it").click();
    harness.run();
    assert!(
        harness
            .state()
            .runtimes()
            .accounts()
            .answer()
            .is_some_and(|answer| answer.accounts.contains_key("ann"))
    );
    let buttons: Vec<_> = harness.get_all_by_label("Remove").collect();
    buttons[1].click();
    harness.run();
    harness.get_by_label("Yes, remove it").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .accounts()
            .answer()
            .is_some_and(|answer| !answer.accounts.contains_key("ann"))
    })?;
    Ok(())
}

#[test]
fn an_earlier_program_can_be_made_active_again_from_the_pane() -> Result<(), Box<dyn Error>> {
    let server = start("rollback")?;
    let file = std::env::temp_dir().join(format!("studio-rollback-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1000.0))
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new()
                .with_example()
                .with_runtimes_file(file.clone()),
        );
    harness.run();
    harness.get_by_label("Runtimes").click();
    harness.run();
    type_into(&mut harness, Role::TextInput, "Name", "Bench");
    type_into(&mut harness, Role::TextInput, "Address", &server.address);
    harness.get_by_label("Add runtime").click();
    harness.run();
    harness.get_by_label("Fetch fingerprint").click();
    wait(&mut harness, |studio| studio.runtimes().seen().is_some())?;
    harness.get_by_label("Trust this fingerprint").click();
    harness.run();
    type_into(&mut harness, Role::TextInput, "Account", "admin");
    type_into(
        &mut harness,
        Role::PasswordInput,
        "Password",
        "correct horse",
    );
    harness.get_by_label("Create the first account").click();
    wait(&mut harness, |studio| studio.runtimes().status().is_some())?;
    harness.run();
    harness
        .get_by_label("Deploy despite these warnings")
        .click();
    harness.run();

    // Two different programs, one after the other.
    harness.get_by_label("Deploy program").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .status()
            .is_some_and(|status| status.program.is_some())
    })?;
    let first = harness
        .state()
        .runtimes()
        .status()
        .and_then(|status| status.program.clone())
        .ok_or("no first program")?;
    harness.state_mut().new_project_from_example(1);
    harness.run();
    harness.get_by_label("Deploy program").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .status()
            .is_some_and(|status| status.program.as_ref().is_some_and(|id| *id != first))
    })?;

    // The earlier program is listed and can be rolled back to.
    harness.get_by_label("Earlier programs").click();
    wait(&mut harness, |studio| {
        studio.runtimes().packages().is_some()
    })?;
    harness.run();
    harness.get_by_label("Roll back").click();
    wait(&mut harness, |studio| {
        studio
            .runtimes()
            .status()
            .is_some_and(|status| status.program.as_deref() == Some(first.as_str()))
    })?;
    let log = harness.state().log().join("\n");
    assert!(log.contains("rolled back to package"), "{log}");
    server.handle.shutdown();
    let _ = std::fs::remove_file(&file);
    Ok(())
}

#[test]
fn a_runtime_that_announces_itself_is_found_on_the_network_and_can_be_added()
-> Result<(), Box<dyn Error>> {
    let name = format!("shop-floor-{}", std::process::id());
    let _announcement = discovery::announce(&name, 28443)?;
    let mut pane = studio::Runtimes::default();
    pane.search_network(Duration::from_secs(4));
    let end = Instant::now() + Duration::from_secs(20);
    while pane.is_searching() && Instant::now() < end {
        pane.poll_search();
        std::thread::sleep(Duration::from_millis(50));
    }
    let mine = pane
        .found_on_network()
        .iter()
        .find(|runtime| runtime.name == name)
        .ok_or("the announced runtime was not found")?;
    assert_eq!(mine.port, 28443);
    let url = mine.url().ok_or("no address")?;
    let address = url.trim_start_matches("https://");
    pane.add(&name, address);
    assert_eq!(pane.known().len(), 1);
    assert_eq!(pane.known()[0].address, address);
    Ok(())
}
