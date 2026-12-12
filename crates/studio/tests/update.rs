//! The update check: the news of a newer version, what is remembered, and when the studio asks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::Studio;

static ASKED: AtomicUsize = AtomicUsize::new(0);

const NEWER: &str = r#"{"tag_name":"v9.0.0","body":"Faster blobs and a spreadsheet.",
    "draft":false,"prerelease":false,"assets":[]}"#;
const SAME: &str =
    r#"{"tag_name":"v0.0.1","body":"","draft":false,"prerelease":false,"assets":[]}"#;

fn newer() -> Result<String, String> {
    Ok(NEWER.to_owned())
}

fn same() -> Result<String, String> {
    Ok(SAME.to_owned())
}

fn offline() -> Result<String, String> {
    Err("could not resolve host".to_owned())
}

fn counted() -> Result<String, String> {
    ASKED.fetch_add(1, Ordering::SeqCst);
    Ok(NEWER.to_owned())
}

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-update-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("update.json")
}

fn open(studio: Studio) -> Harness<'static, Studio> {
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness
}

/// Steps the window until `done` holds: the check runs on another thread.
fn wait(
    harness: &mut Harness<'_, Studio>,
    done: impl Fn(&Harness<'_, Studio>) -> bool,
) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        harness.step();
        if done(harness) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(format!("timed out: {:?}", harness.state().log()))
}

fn ask_now(harness: &mut Harness<'_, Studio>) {
    harness.get_by_label("Help").click();
    harness.run();
    harness.get_by_label("Check for updates...").click();
}

#[test]
fn a_newer_release_shows_a_card_with_its_notes_and_is_remembered_offline()
-> Result<(), Box<dyn std::error::Error>> {
    let file = file("newer");
    let mut harness = open(Studio::new().with_example().with_updates(
        file.clone(),
        newer,
        false,
        None,
    ));
    assert!(harness.query_by_label_contains("Update 9").is_none());
    ask_now(&mut harness);
    wait(&mut harness, |harness| {
        harness
            .query_by_label("Version 9.0.0 is available")
            .is_some()
    })?;
    harness.get_by_label("Faster blobs and a spreadsheet.");
    harness.get_by_label("Release page");
    harness.get_by_label("This is VisionCraft 0.0.1.");

    // Next session, offline: the answer was kept, so the button is there at once.
    let mut again = open(Studio::new().with_example().with_updates(
        file.clone(),
        offline,
        false,
        None,
    ));
    again.get_by_label("Update 9.0.0").click();
    again.run();
    again.get_by_label("Version 9.0.0 is available");
    let _ = std::fs::remove_dir_all(file.parent().ok_or("no folder")?);
    Ok(())
}

#[test]
fn skipping_a_version_hides_it_until_a_newer_one_comes() -> Result<(), Box<dyn std::error::Error>> {
    let file = file("skip");
    let mut harness = open(Studio::new().with_example().with_updates(
        file.clone(),
        newer,
        false,
        None,
    ));
    ask_now(&mut harness);
    wait(&mut harness, |harness| {
        harness.query_by_label("Skip this version").is_some()
    })?;
    harness.get_by_label("Skip this version").click();
    harness.run();
    assert!(!harness.state().update_card_open());
    assert!(harness.query_by_label_contains("Update 9").is_none());
    // The choice is kept.
    let again = open(
        Studio::new()
            .with_example()
            .with_updates(file.clone(), offline, false, None),
    );
    assert!(again.query_by_label_contains("Update 9").is_none());
    let _ = std::fs::remove_dir_all(file.parent().ok_or("no folder")?);
    Ok(())
}

#[test]
fn up_to_date_and_failed_checks_say_so_when_the_user_asked()
-> Result<(), Box<dyn std::error::Error>> {
    let mut harness = open(Studio::new().with_example().with_updates(
        file("same"),
        same,
        false,
        None,
    ));
    ask_now(&mut harness);
    wait(&mut harness, |harness| {
        harness
            .query_by_label("You have the latest version.")
            .is_some()
    })?;

    let mut harness = open(Studio::new().with_example().with_updates(
        file("offline"),
        offline,
        false,
        None,
    ));
    ask_now(&mut harness);
    wait(&mut harness, |harness| {
        harness
            .query_by_label_contains("could not resolve host")
            .is_some()
    })?;
    harness.get_by_label_contains("Could not check for updates");
    Ok(())
}

#[test]
fn a_launcher_that_manages_the_install_gets_the_update() -> Result<(), Box<dyn std::error::Error>> {
    let mut harness = open(Studio::new().with_example().with_updates(
        file("managed"),
        newer,
        false,
        Some("ArtCraft Launcher".to_owned()),
    ));
    ask_now(&mut harness);
    wait(&mut harness, |harness| {
        harness
            .query_by_label_contains("managed by ArtCraft Launcher")
            .is_some()
    })?;
    assert!(harness.query_by_label("Release page").is_none());
    Ok(())
}

#[test]
fn the_studio_asks_by_itself_only_when_allowed_and_a_day_has_passed()
-> Result<(), Box<dyn std::error::Error>> {
    // A development build: not allowed, so it never asks by itself.
    let before = ASKED.load(Ordering::SeqCst);
    let mut harness = open(Studio::new().with_example().with_updates(
        file("dev"),
        counted,
        false,
        None,
    ));
    harness.run();
    std::thread::sleep(Duration::from_millis(100));
    harness.run();
    assert_eq!(ASKED.load(Ordering::SeqCst), before);

    // A release build: it asks at the first frame, quietly, and the button shows.
    let file = file("auto");
    let mut harness = open(Studio::new().with_example().with_updates(
        file.clone(),
        counted,
        true,
        None,
    ));
    wait(&mut harness, |harness| {
        harness.query_by_label("Update 9.0.0").is_some()
    })?;
    assert_eq!(ASKED.load(Ordering::SeqCst), before + 1);
    assert!(
        !harness.state().update_card_open(),
        "an automatic check opens nothing"
    );
    // Asked less than a day ago: the next session does not ask again.
    let mut again = open(Studio::new().with_example().with_updates(
        file.clone(),
        counted,
        true,
        None,
    ));
    again.run();
    std::thread::sleep(Duration::from_millis(100));
    again.run();
    assert_eq!(ASKED.load(Ordering::SeqCst), before + 1);
    let _ = std::fs::remove_dir_all(file.parent().ok_or("no folder")?);
    Ok(())
}
