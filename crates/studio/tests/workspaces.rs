//! Saving the layout as a named workspace and getting it back, also as the last session's layout.

use std::error::Error;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_tiles::{Tiles, Tree};
use studio::{Pane, Studio, Workspaces};

/// A layout that is not the default: only the image and the log. Every call makes the same one.
fn small() -> Tree<Pane> {
    #[allow(deprecated)]
    let id = eframe::egui::Id::new("small");
    let mut tiles = Tiles::default();
    let viewer = tiles.insert_pane(Pane::Viewer);
    let log = tiles.insert_pane(Pane::Log);
    let root = tiles.insert_horizontal_tile(vec![viewer, log]);
    Tree::new(id, root, tiles)
}

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-workspaces-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_workspace_name_is_a_plain_name_that_cannot_leave_its_folder() {
    for good in ["Wide", "two monitors", "lab-2_a"] {
        assert!(Workspaces::valid_name(good), "{good}");
    }
    for bad in [
        "",
        "   ",
        "../x",
        "a/b",
        "a\\b",
        "dots.json",
        &"x".repeat(61),
    ] {
        assert!(!Workspaces::valid_name(bad), "{bad}");
    }
}

#[test]
fn layouts_are_saved_listed_loaded_and_deleted() -> Result<(), Box<dyn Error>> {
    let dir = dir("files");
    let workspaces = Workspaces::new(dir.clone());
    assert!(workspaces.names().is_empty());
    workspaces.save("Small", &small())?;
    workspaces.save("last", &small())?;
    assert!(workspaces.save("../escape", &small()).is_err());
    // The last session's layout is not offered by name.
    assert_eq!(workspaces.names(), vec!["Small".to_owned()]);
    let loaded = workspaces.load("Small").ok_or("the saved layout loads")?;
    assert_eq!(
        serde_json::to_value(&loaded)?,
        serde_json::to_value(small())?
    );
    assert!(workspaces.load("Missing").is_none());
    // A file that is not a layout (another version, damage) is not an error: it is just not there.
    std::fs::write(dir.join("Broken.json"), "{ not a layout")?;
    assert!(workspaces.load("Broken").is_none());
    workspaces.delete("Small")?;
    assert!(workspaces.load("Small").is_none());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_view_menu_saves_the_layout_and_offers_it_again_and_the_last_layout_returns()
-> Result<(), Box<dyn Error>> {
    let dir = dir("menu");
    let mut studio = Studio::new()
        .with_example()
        .with_workspaces_dir(dir.clone());
    studio.set_layout(small());
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    // The tile tree gives every pane its tab bar when it is first drawn: that is the layout saved.
    let mine = harness.state().layout();
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Save layout as workspace...").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Workspace name")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Workspace name")
        .type_text("Mine");
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(
        Workspaces::new(dir.clone()).names(),
        vec!["Mine".to_owned()]
    );
    // Back to the default layout, then the saved one from the menu.
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Reset layout").click();
    harness.run();
    assert_ne!(harness.state().layout(), mine);
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Workspaces").click();
    harness.run();
    harness.get_by_label("Mine").click();
    harness.run();
    assert_eq!(harness.state().layout(), mine);
    // The layout of the last session is what a new studio starts with.
    harness.state().save_last_workspace()?;
    let next = Studio::new()
        .with_example()
        .with_workspaces_dir(dir.clone());
    assert_eq!(next.layout(), mine);
    // A workspace can be deleted from the menu; the layout of the last session stays.
    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Delete workspace").click();
    harness.run();
    harness.get_by_label("Mine").click();
    harness.run();
    assert!(Workspaces::new(dir.clone()).names().is_empty());
    assert!(dir.join("last.json").is_file());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
