//! The menus and buttons that help while the studio is in development: Quit, About, Report a
//! problem, the sample pictures and the announcement of a crash.

use std::path::PathBuf;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{GpuChoice, Studio};

mod common;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("studio-help-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn open(studio: Studio) -> Harness<'static, Studio> {
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness
}

#[test]
fn quit_in_the_file_menu_asks_the_window_to_close() {
    let mut harness = open(Studio::new().with_example());
    assert!(!harness.state().wants_to_quit());
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label_contains("Quit").click();
    harness.run();
    assert!(harness.state().wants_to_quit());
}

#[test]
fn about_shows_the_version_and_closes() {
    let mut harness = open(Studio::new().with_example());
    harness.get_by_label("Help").click();
    harness.run();
    harness.get_by_label_contains("About VisionCraft").click();
    harness.run();
    harness.get_by_label(&format!("Version {}", env!("CARGO_PKG_VERSION")));
    harness.get_by_label("Close window").click();
    harness.run();
    assert!(harness.query_by_label("VisionCraft studio").is_none());
}

#[test]
fn report_a_problem_writes_the_log_and_the_program_and_says_where()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = folder("report");
    let mut harness = open(Studio::new().with_example().with_studio_dir(dir.clone()));
    harness.get_by_label("Help").click();
    harness.run();
    harness.get_by_label("Report a problem...").click();
    harness.run();
    let path = harness
        .state()
        .problem_report_path()
        .map(std::path::Path::to_path_buf)
        .ok_or("no report was written")?;
    assert!(path.starts_with(dir.join("reports")), "{}", path.display());
    let text = std::fs::read_to_string(&path)?;
    assert!(text.starts_with("VisionCraft studio "), "{text}");
    assert!(text.contains("Log:") && text.contains("Program:"), "{text}");
    assert!(text.contains("Count blobs"), "the example program is in it");
    // The window names the file and offers the path for copying.
    harness.get_by_label(&path.display().to_string());
    harness.get_by_label("Copy the path");
    harness.get_by_label("Close window").click();
    harness.run();
    assert!(harness.state().problem_report_path().is_none());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_sample_pictures_run_the_example_program_without_any_folder_of_the_users()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = folder("samples");
    let studio = Studio::new()
        .with_example()
        .with_studio_dir(dir.clone())
        .with_data_dir(dir.join("runtime"))
        .with_gpu(GpuChoice::Software);
    let mut harness = open(studio);
    common::click_at(&mut harness, common::ACQUIRE_TITLE);
    harness.get_by_label("Use the sample pictures").click();
    harness.run();
    assert!(dir.join("sample-pictures").join("washers.jpg").is_file());
    harness.get_by_label("Run once").click();
    harness.run();
    let log = harness.state().log().join("\n");
    assert!(log.contains("sample pictures"), "{log}");
    assert!(
        log.contains("Scan 1") && log.contains("0 node(s) failed"),
        "{log}"
    );
    assert!(harness.state().has_image(), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_crash_report_left_by_the_last_session_is_announced_once()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = folder("crashed");
    std::fs::create_dir_all(dir.join("crashes"))?;
    std::fs::write(dir.join("crashes").join("crash-1.txt"), "boom")?;
    let studio = Studio::new().with_example().with_studio_dir(dir.clone());
    let log = studio.log().join("\n");
    assert!(
        log.contains("crashed last time") && log.contains("crash-1.txt"),
        "{log}"
    );
    let again = Studio::new().with_example().with_studio_dir(dir.clone());
    assert!(again.log().iter().all(|line| !line.contains("crashed")));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
