//! The spreadsheet view of a program: cell references in parameters, copies of a function cell,
//! and a sheet for each folder.

use std::collections::BTreeSet;
use std::error::Error;

use studio_core::Project;
use tool_api::{ParamValue, Registry};
use visioncore::{Binding, CellPos, NodeId, NodeKind};

fn tools() -> Registry {
    let mut tools = Registry::new();
    // `visiontools` has its own test that every built-in tool registers.
    let _ = visiontools::register_all(&mut tools);
    tools
}

/// The example program with its cells placed, and the ids of its three tools.
fn example() -> (Project, NodeId, NodeId, NodeId) {
    let (mut project, placed) = Project::example(tools());
    project.sheet_place_missing();
    (project, placed[0].0, placed[1].0, placed[2].0)
}

fn level(project: &Project, node: NodeId) -> Option<Binding<ParamValue>> {
    match &project.graph().nodes.get(&node)?.kind {
        NodeKind::Tool(tool) => tool.params.get("level").cloned(),
        _ => None,
    }
}

#[test]
fn a_parameter_reads_the_result_a_cell_reference_points_at() -> Result<(), Box<dyn Error>> {
    let (mut project, acquire, threshold, blob) = example();
    // B3 shows the blob count, which is a whole number: it can be the threshold's level.
    let (from, output) = project.sheet_reference("=B3")?;
    assert_eq!(from, blob);
    assert_eq!(output, "count");
    project.sheet_bind_param(threshold, "level", " =b3 ")?;
    assert_eq!(
        project.sheet_param_wire(threshold, "level"),
        Some((blob, "count".to_owned(), Some("=B3".to_owned())))
    );
    assert!(matches!(
        level(&project, threshold),
        Some(Binding::Wire { .. })
    ));
    // Taking the reference away makes the parameter a plain value again.
    project.sheet_unbind_param(threshold, "level");
    assert!(matches!(
        level(&project, threshold),
        Some(Binding::Literal(ParamValue::Integer(_)))
    ));
    assert_eq!(project.sheet_param_wire(threshold, "level"), None);

    // What cannot be a reference, and why.
    let message = |text: &str, project: &mut Project| {
        project
            .sheet_bind_param(threshold, "level", text)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default()
    };
    assert!(message("B3", &mut project).contains("starts with ="));
    assert!(message("=7", &mut project).contains("not a cell"));
    assert!(message("=D9", &mut project).contains("is empty"));
    // A1 is the Acquire tool, whose only result is a picture: it is not a level.
    assert!(message("=A1", &mut project).contains("cannot be used as"));
    // A tool cannot read its own result: B2 shows the threshold's level.
    assert!(message("=B2", &mut project).contains("its own result"));
    let _ = acquire;
    Ok(())
}

#[test]
fn a_function_cell_is_a_reference_to_its_only_result() -> Result<(), Box<dyn Error>> {
    let (project, acquire, _, blob) = example();
    assert_eq!(
        project.sheet_reference("=A1")?,
        (acquire, "image".to_owned())
    );
    // The Blob tool has several results: its function cell does not say which.
    let found = project.sheet_reference("=A3");
    assert!(found.is_err(), "{found:?} {blob:?}");
    Ok(())
}

#[test]
fn a_pasted_tool_has_the_same_values_wires_and_result_cells() -> Result<(), Box<dyn Error>> {
    let (mut project, _, threshold, _) = example();
    project.set_param(threshold, "level", ParamValue::Integer(77));
    let cells = |project: &Project| project.sheet_extent();
    assert_eq!(cells(&project), Some(CellPos::new(1, 2)));
    let copy = project.sheet_paste(threshold, CellPos::new(4, 0))?;
    assert_ne!(copy, threshold);
    let (original, copied) = (
        &project.graph().nodes[&threshold],
        &project.graph().nodes[&copy],
    );
    assert_eq!(copied.name, format!("{} copy", original.name));
    match (&original.kind, &copied.kind) {
        (NodeKind::Tool(a), NodeKind::Tool(b)) => {
            assert_eq!(a.params, b.params);
            assert_eq!(a.inputs, b.inputs, "the copy reads the same outputs");
        }
        _ => return Err("not tools".into()),
    }
    assert_eq!(project.sheet.cells[&copy], CellPos::new(4, 0));
    // Its result cells keep their distance from the function cell.
    let shown = project
        .sheet
        .readouts
        .iter()
        .filter(|readout| readout.node == copy)
        .count();
    let original_shown = project
        .sheet
        .readouts
        .iter()
        .filter(|readout| readout.node == threshold)
        .count();
    assert_eq!(shown, original_shown);
    // A taken cell is refused, and a folder cannot be copied.
    assert!(project.sheet_paste(threshold, CellPos::new(4, 0)).is_err());
    Ok(())
}

#[test]
fn each_folder_has_a_sheet_of_its_own() -> Result<(), Box<dyn Error>> {
    let (mut project, _, threshold, blob) = example();
    let folder = project.group(&BTreeSet::from([threshold, blob]), "Find")?;
    project.sheet_place_missing();
    // The top level has the Acquire tool and the folder, which took the cell the Threshold tool
    // had: that cell is free on this level.
    assert_eq!(project.sheet_function_at(CellPos::new(0, 1)), Some(folder));
    project.enter(folder)?;
    project.sheet_place_missing();
    // Inside the folder the tools keep their cells, and the folder's own cell is on the level above.
    assert_eq!(
        project.sheet_function_at(CellPos::new(0, 1)),
        Some(threshold)
    );
    assert_eq!(project.sheet_function_at(CellPos::new(0, 2)), Some(blob));
    let inner = project.sheet_add_tool("vision.math", CellPos::new(5, 5))?;
    assert_eq!(project.sheet.cells[&inner], CellPos::new(5, 5));
    project.leave_to(0);
    assert_eq!(project.sheet_function_at(CellPos::new(5, 5)), None);
    Ok(())
}

#[test]
fn a_result_cell_moves_to_a_free_cell_only() -> Result<(), Box<dyn Error>> {
    let (mut project, _, _, _) = example();
    let index = project
        .sheet_readout_at(CellPos::new(1, 2))
        .ok_or("no result cell at B3")?;
    project.sheet_move_readout(index, CellPos::new(3, 3))?;
    assert_eq!(project.sheet_readout_at(CellPos::new(3, 3)), Some(index));
    assert!(
        project
            .sheet_move_readout(index, CellPos::new(0, 0))
            .is_err()
    );
    assert!(project.sheet_move_readout(99, CellPos::new(5, 5)).is_err());
    Ok(())
}
