//! Colors from an Omarchy theme file.

use std::error::Error;

use eframe::egui::Color32;
use egui_kittest::kittest::Queryable;
use studio::{Mode, Palette, Studio};

const DARK: &str = r##"
mode = "dark"
accent = "#3d7bff"
selection = "#12254d"
muted = "#4d4f52"
background = "#0a0b0c"
dark_background = "#060707"
darker_background = "#020202"
lighter_background = "#1a1c1e"
foreground = "#d6d4cd"
dark_foreground = "#77787a"
"##;

#[test]
fn an_omarchy_palette_gives_the_studio_its_colors() -> Result<(), Box<dyn Error>> {
    let palette = Palette::from_omarchy(DARK)?;
    assert_eq!(palette.mode, Mode::Dark);
    assert_eq!(palette.accent, Color32::from_rgb(0x3d, 0x7b, 0xff));
    assert_eq!(palette.panel, Color32::from_rgb(0x0a, 0x0b, 0x0c));
    assert_eq!(palette.background, Color32::from_rgb(0x06, 0x07, 0x07));
    assert_eq!(palette.foreground, Color32::from_rgb(0xd6, 0xd4, 0xcd));
    // A light theme puts what lies behind the panes on the darker side.
    let light = Palette::from_omarchy(&DARK.replace("dark\"", "light\""))?;
    assert_eq!(light.mode, Mode::Light);
    assert_eq!(light.background, Color32::from_rgb(0x02, 0x02, 0x02));
    // A missing or malformed color says which.
    let error =
        Palette::from_omarchy(&DARK.replace("accent = \"#3d7bff\"", "accent = \"blue\"")).err();
    assert!(error.is_some_and(|text| text.contains("'accent'")));
    assert!(Palette::from_omarchy("not = [toml").is_err());
    Ok(())
}

#[test]
fn the_studio_follows_a_theme_file_and_notices_when_it_changes() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("studio-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("colors.toml");
    std::fs::write(&file, DARK)?;
    let studio = Studio::new().following_theme(file.clone());
    assert!(studio.follows_theme());
    assert_eq!(studio.palette().accent, Color32::from_rgb(0x3d, 0x7b, 0xff));
    let mut harness = egui_kittest::Harness::builder()
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.step();
    // The user picks another theme: Omarchy rewrites the file.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, DARK.replace("#3d7bff", "#ff7b3d"))?;
    harness.step();
    assert_eq!(
        harness.state().palette().accent,
        Color32::from_rgb(0xff, 0x7b, 0x3d)
    );
    // A broken file leaves the colors and says so in the log.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, "mode = ")?;
    harness.step();
    assert_eq!(
        harness.state().palette().accent,
        Color32::from_rgb(0xff, 0x7b, 0x3d)
    );
    assert!(
        harness
            .state()
            .log()
            .iter()
            .any(|line| line.contains("Cannot follow the theme"))
    );
    harness.state_mut().stop_following_theme();
    assert!(!harness.state().follows_theme());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_studio_remembers_the_theme_the_user_chose() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("studio-theme-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("settings").join("theme");

    // A saved choice is applied at start.
    std::fs::create_dir_all(dir.join("settings"))?;
    std::fs::write(&file, "light")?;
    let studio = Studio::new().with_theme_file(file.clone());
    assert_eq!(studio.palette().mode, Mode::Light);
    assert!(!studio.follows_theme());

    // The choice in the View menu is saved, also into a folder that does not exist yet.
    std::fs::remove_dir_all(dir.join("settings"))?;
    let mut harness = egui_kittest::Harness::builder()
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.step();
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Dark theme").click();
    harness.run();
    assert_eq!(harness.state().palette().mode, Mode::Dark);
    assert_eq!(std::fs::read_to_string(&file)?, "dark");

    // The next session starts dark again.
    let next = Studio::new().with_theme_file(file.clone());
    assert_eq!(next.palette().mode, Mode::Dark);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
