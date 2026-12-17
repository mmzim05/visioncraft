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
fn an_omarchy_theme_is_copied_once_and_not_followed() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("studio-theme-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let omarchy = dir.join("omarchy");
    std::fs::create_dir_all(omarchy.join("nordic"))?;
    std::fs::write(omarchy.join("nordic/colors.toml"), DARK)?;
    let file = dir.join("settings").join("theme");
    let mut studio = Studio::new().with_example().with_theme_file(file.clone());
    studio.import_theme_from(std::slice::from_ref(&omarchy), "nordic")?;
    assert_eq!(studio.palette().accent, Color32::from_rgb(0x3d, 0x7b, 0xff));
    assert_eq!(studio.saved_themes(), vec!["nordic".to_owned()]);
    assert_eq!(std::fs::read_to_string(&file)?, "nordic");
    // Omarchy changes its theme: the studio keeps the colors it copied.
    std::fs::write(
        omarchy.join("nordic/colors.toml"),
        DARK.replace("#3d7bff", "#ff7b3d"),
    )?;
    let next = Studio::new().with_example().with_theme_file(file.clone());
    assert_eq!(next.palette().accent, Color32::from_rgb(0x3d, 0x7b, 0xff));
    // A theme that is not installed, or a name that leaves the folder, is an error.
    let mut studio = next;
    assert!(
        studio
            .import_theme_from(std::slice::from_ref(&omarchy), "missing")
            .is_err()
    );
    assert!(studio.use_saved_theme("../x").is_err());
    // A saved name whose file is gone gives the dark theme.
    std::fs::remove_dir_all(dir.join("settings/themes"))?;
    let gone = Studio::new().with_example().with_theme_file(file);
    assert_eq!(gone.palette().mode, Mode::Dark);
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
    let studio = Studio::new().with_example().with_theme_file(file.clone());
    assert_eq!(studio.palette().mode, Mode::Light);

    // The choice in the View menu is saved, also into a folder that does not exist yet.
    std::fs::remove_dir_all(dir.join("settings"))?;
    let mut harness = egui_kittest::Harness::builder()
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.step();
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label_contains("Preferences...").click();
    harness.run();
    harness.get_by_label("VisionCraft dark").click();
    harness.run();
    assert_eq!(harness.state().palette().mode, Mode::Dark);
    assert_eq!(std::fs::read_to_string(&file)?, "dark");

    // The next session starts dark again.
    let next = Studio::new().with_example().with_theme_file(file.clone());
    assert_eq!(next.palette().mode, Mode::Dark);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn every_omarchy_theme_ships_with_the_studio_and_works_without_any_folder() {
    let mut studio = Studio::new().with_example();
    let themes = studio.themes();
    assert_eq!(themes.len(), 24);
    for name in ["catppuccin", "nord", "tokyo-night", "white"] {
        assert!(themes.contains(&name.to_owned()), "{name}");
    }
    // Every one of them is a palette the studio can use.
    for name in &themes {
        assert_eq!(studio.use_saved_theme(name), Ok(()), "{name}");
    }
    assert_eq!(studio.use_saved_theme("nord"), Ok(()));
    assert_eq!(studio.palette().accent, Color32::from_rgb(0x81, 0xa1, 0xc1));
    assert_eq!(studio.palette().mode, Mode::Dark);
    assert!(studio.use_saved_theme("no-such-theme").is_err());
}
