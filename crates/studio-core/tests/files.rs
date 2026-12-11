//! Saving and opening a project folder.

use std::error::Error;
use std::path::PathBuf;

use studio_core::{FileError, Project};
use tool_api::Registry;

/// The built-in tools.
fn tools() -> Registry {
    let mut tools = Registry::new();
    // `visiontools` has its own test that every built-in tool registers.
    let _ = visiontools::register_all(&mut tools);
    tools
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("studio-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_project_round_trips_with_its_node_positions_kept_apart_from_the_program()
-> Result<(), Box<dyn Error>> {
    let folder = folder("roundtrip");
    let (project, placed) = Project::example(tools());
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

    let (opened, opened_positions) = Project::open(&folder, tools())?;
    assert_eq!(opened.job, project.job);
    assert_eq!(opened_positions, positions);

    // Without the layout file the program still opens.
    std::fs::remove_file(folder.join("job.layout.json"))?;
    let (again, none) = Project::open(&folder, tools())?;
    assert_eq!(again.job, project.job);
    assert!(none.is_empty());

    // A broken program file is an error that names the file, and a missing folder too.
    std::fs::write(folder.join("job.json"), "{ not json")?;
    let broken = Project::open(&folder, tools())
        .err()
        .ok_or("expected an error")?;
    assert!(matches!(broken, FileError::Job(..)));
    assert!(broken.to_string().contains("job.json"));
    assert!(matches!(
        Project::open(&folder.join("missing"), tools()),
        Err(FileError::Io(..))
    ));
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

#[test]
fn the_sheet_is_saved_next_to_the_job_and_comes_back() -> Result<(), Box<dyn Error>> {
    let dir = folder("sheet");
    let (mut project, placed) = Project::example(tools());
    project.sheet_place_missing();
    // Move the last function: the saved sheet remembers where the user put it.
    let last = placed[2].0;
    project.sheet_move(last, visioncore::CellPos::new(3, 6))?;
    project.save(&dir, &placed.into_iter().collect())?;
    let job = std::fs::read_to_string(dir.join("job.json"))?;
    let sheet = std::fs::read_to_string(dir.join("job.sheet.json"))?;
    assert!(sheet.contains("\"col\""), "the cells are in their own file");
    assert!(!job.contains("\"col\""), "and not in the job");

    let (opened, _) = Project::open(&dir, tools())?;
    assert_eq!(opened.sheet, project.sheet);
    assert_eq!(
        opened.sheet.cells.get(&last),
        Some(&visioncore::CellPos::new(3, 6))
    );
    // Without the file, or with a broken one, the project still opens and the cells are placed.
    std::fs::write(dir.join("job.sheet.json"), "{ nonsense")?;
    let (mut again, _) = Project::open(&dir, tools())?;
    assert!(again.sheet.cells.is_empty());
    again.sheet_place_missing();
    assert_eq!(again.sheet.cells.len(), 3);
    Ok(())
}

#[test]
fn the_bends_of_wires_are_saved_next_to_the_job_and_come_back() -> Result<(), Box<dyn Error>> {
    let dir = folder("bends");
    let (mut project, placed) = Project::example(tools());
    let (first, second) = (placed[0].0, placed[1].0);
    let wire = visioncore::WireKey {
        from: first,
        output: "image".to_owned(),
        to: second,
        input: "image".to_owned(),
    };
    project.bends.set(
        wire.clone(),
        vec![visioncore::NodePosition { x: 10.0, y: 20.0 }],
    );
    project.save(&dir, &placed.into_iter().collect())?;
    let job = std::fs::read_to_string(dir.join("job.json"))?;
    assert!(dir.join("job.wires.json").is_file());
    assert!(!job.contains("\"points\""), "the bends are not in the job");

    let (mut opened, _) = Project::open(&dir, tools())?;
    assert_eq!(
        opened.bends.get(&wire),
        [visioncore::NodePosition { x: 10.0, y: 20.0 }]
    );
    // A project with no bent wire has no file for them, and a broken file is not an error.
    opened.bends.set(wire, Vec::new());
    opened.save(&dir, &std::collections::BTreeMap::new())?;
    assert!(!dir.join("job.wires.json").exists());
    std::fs::write(dir.join("job.wires.json"), "{ nonsense")?;
    let (again, _) = Project::open(&dir, tools())?;
    assert!(again.bends.is_empty());
    Ok(())
}
