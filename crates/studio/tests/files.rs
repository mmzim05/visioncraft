//! Saving and opening a project folder.

use std::error::Error;
use std::path::PathBuf;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{FileError, Project, Studio};

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("studio-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_project_round_trips_with_its_node_positions_kept_apart_from_the_program()
-> Result<(), Box<dyn Error>> {
    let folder = folder("roundtrip");
    let (project, placed) = Project::example();
    let positions = placed.into_iter().collect();
    project.save(&folder, &positions)?;
    let job = std::fs::read_to_string(folder.join("job.json"))?;
    let layout = std::fs::read_to_string(folder.join("job.layout.json"))?;
    assert!(!job.contains("\"x\""), "positions must not be in the job");
    assert!(layout.contains("\"x\""));
    // Saving twice gives the same text: git diffs stay small.
    project.save(&folder, &positions)?;
    assert_eq!(job, std::fs::read_to_string(folder.join("job.json"))?);
    assert!(!folder.join("job.tmp").exists());

    let (opened, opened_positions) = Project::open(&folder)?;
    assert_eq!(opened.job, project.job);
    assert_eq!(opened_positions, positions);

    // Without the layout file the program still opens.
    std::fs::remove_file(folder.join("job.layout.json"))?;
    let (again, none) = Project::open(&folder)?;
    assert_eq!(again.job, project.job);
    assert!(none.is_empty());

    // A broken program file is an error that names the file, and a missing folder too.
    std::fs::write(folder.join("job.json"), "{ not json")?;
    let broken = Project::open(&folder).err().ok_or("expected an error")?;
    assert!(matches!(broken, FileError::Job(..)));
    assert!(broken.to_string().contains("job.json"));
    assert!(matches!(
        Project::open(&folder.join("missing")),
        Err(FileError::Io(..))
    ));
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_file_menu_saves_the_project_and_opens_it_again() -> Result<(), Box<dyn Error>> {
    let folder = folder("menu");
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), Studio::new());
    harness.run();
    let saved_job = harness.state().project().job.clone();

    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("Save as...").click();
    harness.run();
    // The window offers a path to type over.
    harness.get_by_role_and_label(Role::TextInput, "Folder path");
    let path = folder.display().to_string();
    harness.state_mut().set_dialog_path(&path);
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    assert!(folder.join("job.json").exists());
    assert_eq!(harness.state().project_folder(), Some(folder.as_path()));

    // A new project has other ids; opening the folder brings the saved program back.
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("New project").click();
    harness.run();
    assert_ne!(harness.state().project().job, saved_job);
    assert!(harness.state().project_folder().is_none());
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("Open project...").click();
    harness.run();
    harness.state_mut().set_dialog_path(&path);
    harness.run();
    harness.get_by_label("Open").click();
    harness.run();
    assert_eq!(harness.state().project().job, saved_job);
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn a_function_block_is_exported_from_one_studio_and_imported_into_another()
-> Result<(), Box<dyn Error>> {
    use tool_api::PortType;
    let dir = folder("blocks");
    let mut project = Project::new();
    let block = project.add_block("Smooth");
    project.add_block_pin(block, true, "in", PortType::LReal)?;
    project.save(&dir.join("first"), &std::collections::BTreeMap::new())?;

    let mut first = Studio::new();
    first.open_project(&dir.join("first"))?;
    let file = dir.join("library").join("smooth.block.json");
    first.export_block(block, &file)?;
    assert!(file.is_file());

    let mut second = Studio::new();
    second.import_block(&file)?;
    let log = second.log().join("\n");
    assert!(log.contains("Imported the function block Smooth"), "{log}");
    assert_eq!(second.project().job.blocks.len(), 1);
    // A file that is not a function block is an error that names the file.
    std::fs::write(&file, "nonsense")?;
    let error = second
        .import_block(&file)
        .err()
        .ok_or("expected an error")?;
    assert!(error.to_string().contains("smooth.block.json"), "{error}");
    Ok(())
}

#[test]
fn the_sheet_is_saved_next_to_the_job_and_comes_back() -> Result<(), Box<dyn Error>> {
    let dir = folder("sheet");
    let (mut project, placed) = Project::example();
    project.sheet_place_missing();
    // Move the last function: the saved sheet remembers where the user put it.
    let last = placed[2].0;
    project.sheet_move(last, visioncore::CellPos::new(3, 6))?;
    project.save(&dir, &placed.into_iter().collect())?;
    let job = std::fs::read_to_string(dir.join("job.json"))?;
    let sheet = std::fs::read_to_string(dir.join("job.sheet.json"))?;
    assert!(sheet.contains("\"col\""), "the cells are in their own file");
    assert!(!job.contains("\"col\""), "and not in the job");

    let (opened, _) = Project::open(&dir)?;
    assert_eq!(opened.sheet, project.sheet);
    assert_eq!(
        opened.sheet.cells.get(&last),
        Some(&visioncore::CellPos::new(3, 6))
    );
    // Without the file, or with a broken one, the project still opens and the cells are placed.
    std::fs::write(dir.join("job.sheet.json"), "{ nonsense")?;
    let (mut again, _) = Project::open(&dir)?;
    assert!(again.sheet.cells.is_empty());
    again.sheet_place_missing();
    assert_eq!(again.sheet.cells.len(), 3);
    Ok(())
}
