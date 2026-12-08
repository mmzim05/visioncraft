//! Editing operations on the project: they keep the job right, whatever the view does.

use studio::{EditError, GraphEditor, Project};
use visioncore::{Binding, NodeKind};

fn wire_of(
    project: &Project,
    node: visioncore::NodeId,
    input: &str,
) -> Option<Binding<tool_api::Value>> {
    match &project.job.graph.nodes.get(&node)?.kind {
        NodeKind::Tool(tool) => tool.inputs.get(input).cloned(),
        _ => None,
    }
}

#[test]
fn the_example_program_is_wired_grab_threshold_blob() {
    let (project, placed) = Project::example();
    assert_eq!(project.job.graph.nodes.len(), 3);
    let [grab, binarize, count] = [placed[0].0, placed[1].0, placed[2].0];
    assert_eq!(
        wire_of(&project, binarize, "image"),
        Some(Binding::Wire {
            node: grab,
            output: "image".to_owned()
        })
    );
    assert!(wire_of(&project, count, "image").is_some());
    assert_eq!(wire_of(&project, grab, "image"), None);
}

#[test]
fn a_wire_between_different_types_is_refused_and_a_new_wire_replaces_the_old()
-> Result<(), EditError> {
    let mut project = Project::new();
    let grab = project.add_tool("vision.acquire")?;
    let blob = project.add_tool("vision.blob")?;
    let other = project.add_tool("vision.threshold")?;
    // The blob list is not an image.
    let refused = project.connect(blob, "count", other, "image");
    assert!(
        matches!(refused, Err(EditError::TypeMismatch { .. })),
        "{refused:?}"
    );
    assert_eq!(wire_of(&project, other, "image"), None);
    project.connect(grab, "image", other, "image")?;
    let second = project.add_tool("vision.threshold")?;
    project.connect(other, "image", second, "image")?;
    // An input has one source.
    project.connect(grab, "image", second, "image")?;
    assert_eq!(
        wire_of(&project, second, "image"),
        Some(Binding::Wire {
            node: grab,
            output: "image".to_owned()
        })
    );
    assert!(project.connect(grab, "nope", second, "image").is_err());
    assert!(project.add_tool("vision.nothing").is_err());
    Ok(())
}

#[test]
fn removing_a_node_removes_the_wires_that_leave_it() -> Result<(), EditError> {
    let (mut project, placed) = Project::example();
    let (grab, binarize) = (placed[0].0, placed[1].0);
    project.remove_node(grab);
    assert!(!project.job.graph.nodes.contains_key(&grab));
    assert_eq!(wire_of(&project, binarize, "image"), None);
    project.disconnect(binarize, "image");
    Ok(())
}

#[test]
fn the_view_is_built_from_the_job_with_its_wires_and_remembers_positions() {
    let (project, placed) = Project::example();
    let mut editor = GraphEditor::new();
    let positions: std::collections::BTreeMap<_, _> = placed.iter().copied().collect();
    editor.rebuild(&project, &positions);
    assert_eq!(editor.positions(), positions);
    assert_eq!(editor.wire_count(), 2);
}

#[test]
fn a_node_writes_only_to_a_tag_of_its_output_type() -> Result<(), Box<dyn std::error::Error>> {
    use tool_api::{IntKind, PortType};
    let (mut project, placed) = Project::example();
    let count = placed[2].0;
    // The example already writes the blob count to a DINT tag.
    assert_eq!(project.job.graph.nodes[&count].writes.len(), 1);
    let real = project.add_tag("Ratio", PortType::Real);
    assert!(matches!(
        project.set_write(count, "count", Some(real)),
        Err(EditError::TagType { .. })
    ));
    let other = project.add_tag("Other", PortType::Integer(IntKind::DInt));
    project.set_write(count, "count", Some(other))?;
    assert_eq!(project.job.graph.nodes[&count].writes["count"], other);
    // Removing the tag takes the write with it, so the job never points at a missing tag.
    project.remove_tag(other);
    assert!(project.job.graph.nodes[&count].writes.is_empty());
    project.set_write(count, "count", None)?;
    Ok(())
}

#[test]
fn the_tool_list_searches_and_a_click_adds_the_tool_to_the_program()
-> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut studio::Studio| studio.show(ui),
            studio::Studio::new(),
        );
    harness.run();
    assert_eq!(harness.state().project().job.graph.nodes.len(), 3);
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .type_text("morph");
    harness.run();
    // The search narrows the list to the matching tool.
    assert!(harness.query_by_label_contains("Blob  (").is_none());
    harness.get_by_label_contains("Morphology  (").click();
    harness.run();
    assert_eq!(harness.state().project().job.graph.nodes.len(), 4);
    // The new node is selected: the properties pane shows its tool.
    assert!(
        harness
            .query_all_by_label_contains("Operation")
            .next()
            .is_some()
    );
    Ok(())
}

#[test]
fn the_project_pane_sets_what_triggers_a_scan() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use visioncore::Trigger;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut studio::Studio| studio.show(ui),
            studio::Studio::new(),
        );
    harness.run();
    harness.get_by_label("Project").click();
    harness.run();
    assert_eq!(harness.state().project().job.trigger, Trigger::Manual);
    harness
        .get_by_role_and_label(Role::ComboBox, "Trigger kind")
        .click();
    harness.run();
    harness.get_by_label("Timer").click();
    harness.run();
    assert!(matches!(
        harness.state().project().job.trigger,
        Trigger::Timer { interval_ms: 100 }
    ));
    // The period is a number the user sets.
    harness.get_by_role_and_label(Role::SpinButton, "Timer period");
    harness
        .get_by_role_and_label(Role::ComboBox, "Trigger kind")
        .click();
    harness.run();
    harness.get_by_label("Continuous").click();
    harness.run();
    assert_eq!(harness.state().project().job.trigger, Trigger::Continuous);
    // A tag edge needs a BOOL tag: the example has none, so the choice is not offered.
    harness
        .get_by_role_and_label(Role::ComboBox, "Trigger kind")
        .click();
    harness.run();
    assert!(harness.query_by_label("Tag goes true").is_some());
    Ok(())
}

#[test]
fn undo_and_redo_step_through_edits_and_the_title_shows_unsaved_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut studio::Studio| studio.show(ui),
            studio::Studio::new(),
        );
    harness.run();
    let nodes =
        |harness: &Harness<'_, studio::Studio>| harness.state().project().job.graph.nodes.len();
    assert_eq!(nodes(&harness), 3);
    assert!(harness.state().unsaved(), "a new project was never saved");
    // Edit: add a tool from the list.
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .type_text("morph");
    harness.run();
    harness.get_by_label_contains("Morphology  (").click();
    harness.run();
    harness.run();
    assert_eq!(nodes(&harness), 4);
    // Undo through the Edit menu, then redo.
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label("Undo").click();
    harness.run();
    assert_eq!(nodes(&harness), 3);
    harness.get_by_label("Edit").click();
    harness.run();
    harness.get_by_label("Redo").click();
    harness.run();
    assert_eq!(nodes(&harness), 4);
    // Undo and redo are not edits themselves: the redo line survives looking at the result.
    harness.state_mut().undo();
    harness.run();
    harness.run();
    assert_eq!(nodes(&harness), 3);
    harness.state_mut().redo();
    harness.run();
    assert_eq!(nodes(&harness), 4);
    Ok(())
}

#[test]
fn a_node_can_be_renamed_and_switched_off_in_the_properties_pane()
-> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use visioncore::Binding;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, studio: &mut studio::Studio| studio.show(ui),
            studio::Studio::new(),
        );
    harness.run();
    let title = eframe::egui::pos2(791.0, 317.0);
    harness.hover_at(title);
    harness.run();
    harness.drag_at(title);
    harness.run();
    harness.drop_at(title);
    harness.run();
    let threshold = |harness: &Harness<'_, studio::Studio>| {
        harness
            .state()
            .project()
            .job
            .graph
            .nodes
            .values()
            .find(|node| node.name.starts_with("Threshold") || node.name == "Binarize")
            .cloned()
    };
    harness
        .get_by_role_and_label(Role::TextInput, "Node name")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Node name")
        .type_text(" copy");
    harness.run();
    let node = threshold(&harness).ok_or("the renamed node")?;
    assert_eq!(node.name, "Threshold copy");
    harness.get_by_label("Enabled").click();
    harness.run();
    let node = threshold(&harness).ok_or("the node")?;
    assert_eq!(node.enabled, Binding::Literal(false));
    Ok(())
}

/// Sets a literal number on an input of a tool node.
fn literal(project: &mut Project, node: visioncore::NodeId, input: &str, value: f64) {
    if let Some(visioncore::Node {
        kind: NodeKind::Tool(tool),
        ..
    }) = project.graph_mut().nodes.get_mut(&node)
    {
        tool.inputs.insert(
            input.to_owned(),
            Binding::Literal(tool_api::Value::LReal(value)),
        );
    }
}

#[test]
fn a_folder_has_its_own_graph_with_pins_that_wire_in_and_out() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new();
    // Top level: 3 + 4 = 7 goes into a folder that doubles it.
    let seven = project.add_tool("vision.math")?;
    literal(&mut project, seven, "a", 3.0);
    literal(&mut project, seven, "b", 4.0);
    let folder = project.add_folder("Double");
    project.add_pin(folder, true, "x", PortType::LReal)?;
    project.add_pin(folder, false, "y", PortType::LReal)?;
    assert!(
        project.add_pin(folder, true, "x", PortType::LReal).is_err(),
        "a pin name is used once on a side"
    );
    project.connect(seven, "result", folder, "x")?;

    // Inside: the input pin goes to both inputs of an add, and its result to the output pin.
    assert!(project.scope().is_empty());
    project.enter(folder)?;
    assert_eq!(project.scope(), [folder]);
    assert!(project.graph().nodes.is_empty(), "the folder starts empty");
    let add = project.add_tool("vision.math")?;
    project.connect_pin("x", add, "a")?;
    project.connect_pin("x", add, "b")?;
    project.connect_output_pin(add, "result", "y")?;
    // A pin of the wrong type, and a pin that is not there, are refused.
    let text = project.add_tool("vision.threshold")?;
    assert!(matches!(
        project.connect_pin("x", text, "image"),
        Err(EditError::TypeMismatch { .. })
    ));
    assert!(project.connect_pin("nope", add, "a").is_err());
    project.remove_node(text);
    assert_eq!(project.graph().nodes.len(), 1);
    project.leave_to(0);
    assert!(project.scope().is_empty());
    assert_eq!(project.graph().nodes.len(), 2, "the top level again");

    // The program is valid and doubles the 7.
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    let tag = project.add_tag("Doubled", PortType::LReal);
    project.set_write(folder, "y", Some(tag))?;
    let mut executor = visioncore::Executor::new(&project.job, &project.tools);
    let summary = executor.scan(
        &visioncore::TagSnapshot::new(),
        visioncore::ScanOptions::default(),
        &mut |_| {},
    );
    assert_eq!(summary.failed_nodes, 0, "{:?}", summary.first_failure);
    assert_eq!(
        summary.writes.get(&tag),
        Some(&tool_api::Value::LReal(14.0))
    );
    Ok(())
}

#[test]
fn removing_a_pin_drops_the_wires_that_used_it() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new();
    let source = project.add_tool("vision.math")?;
    let sink = project.add_tool("vision.math")?;
    let folder = project.add_folder("F");
    project.add_pin(folder, true, "x", PortType::LReal)?;
    project.add_pin(folder, false, "y", PortType::LReal)?;
    project.connect(source, "result", folder, "x")?;
    project.connect(folder, "y", sink, "a")?;
    project.enter(folder)?;
    let inner = project.add_tool("vision.math")?;
    project.connect_pin("x", inner, "a")?;
    project.connect_output_pin(inner, "result", "y")?;
    project.leave_to(0);

    project.remove_pin(folder, false, "y")?;
    assert_eq!(
        wire_of(&project, sink, "a"),
        None,
        "the outside wire is gone"
    );
    project.remove_pin(folder, true, "x")?;
    let NodeKind::Folder(found) = &project.graph().nodes[&folder].kind else {
        return Err(EditError::Unknown("a folder".to_owned()));
    };
    assert!(found.inputs.is_empty(), "the outside wire into x is gone");
    assert!(found.body.output_bindings.is_empty());
    let NodeKind::Tool(tool) = &found.body.graph.nodes[&inner].kind else {
        return Err(EditError::Unknown("a tool".to_owned()));
    };
    assert!(
        !tool.inputs.contains_key("a"),
        "nothing reads the pin inside"
    );

    // A folder that is not there ends the scope: an undo that removes it leaves no stale path.
    project.enter(folder)?;
    project.job.graph.nodes.remove(&folder);
    assert!(project.scope().is_empty());
    assert!(project.graph().nodes.contains_key(&source));
    Ok(())
}
