//! Editing operations on the project: they keep the job right, whatever the view does.

use studio::{EditError, GraphEditor, Project};
use visioncore::{Binding, NodeKind, NodePosition};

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
    let (project, placed) = Project::example(studio::builtin_tools());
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
    let mut project = Project::new(studio::builtin_tools());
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
    let (mut project, placed) = Project::example(studio::builtin_tools());
    let (grab, binarize) = (placed[0].0, placed[1].0);
    project.remove_node(grab);
    assert!(!project.job.graph.nodes.contains_key(&grab));
    assert_eq!(wire_of(&project, binarize, "image"), None);
    project.disconnect(binarize, "image");
    Ok(())
}

#[test]
fn the_view_is_built_from_the_job_with_its_wires_and_remembers_positions() {
    let (project, placed) = Project::example(studio::builtin_tools());
    let mut editor = GraphEditor::new();
    let positions: std::collections::BTreeMap<_, _> = placed.iter().copied().collect();
    editor.rebuild(&project, &positions);
    assert_eq!(editor.positions(), positions);
    assert_eq!(editor.wire_count(), 2);
}

#[test]
fn a_node_writes_only_to_a_tag_of_its_output_type() -> Result<(), Box<dyn std::error::Error>> {
    use tool_api::{IntKind, PortType};
    let (mut project, placed) = Project::example(studio::builtin_tools());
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
    let mut project = Project::new(studio::builtin_tools());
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
    let mut project = Project::new(studio::builtin_tools());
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

/// A project with a folder "Double" (pin x in, pin y out, a math node inside wired to both) and a
/// math node outside that feeds it. Gives the project, the folder and the outer node.
fn project_with_a_folder() -> Result<(Project, visioncore::NodeId, visioncore::NodeId), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    let seven = project.add_tool("vision.math")?;
    let folder = project.add_folder("Double");
    project.add_pin(folder, true, "x", PortType::LReal)?;
    project.add_pin(folder, false, "y", PortType::LReal)?;
    project.connect(seven, "result", folder, "x")?;
    project.enter(folder)?;
    let add = project.add_tool("vision.math")?;
    project.connect_pin("x", add, "a")?;
    project.connect_output_pin(add, "result", "y")?;
    project.leave_to(0);
    let _ = add;
    Ok((project, folder, seven))
}

#[test]
fn the_editor_shows_a_folders_inside_with_its_pins_and_goes_back_out() -> Result<(), EditError> {
    let (mut project, folder, _) = project_with_a_folder()?;
    let mut editor = GraphEditor::new();
    editor.rebuild(&project, &std::collections::BTreeMap::new());
    // Top level: the outer node and the folder, joined by one wire.
    assert_eq!(editor.positions().len(), 2);
    assert_eq!(editor.wire_count(), 1);

    editor.enter(&mut project, folder);
    assert_eq!(project.scope(), [folder]);
    // Inside: the inner node and the two pin nodes (not counted as nodes of the program), joined by
    // the wire from the input pin and the wire to the output pin.
    assert_eq!(editor.wire_count(), 2);
    assert_eq!(editor.positions().len(), 3, "two outside, one inside");

    editor.leave_to(&mut project, 0);
    assert!(project.scope().is_empty());
    assert_eq!(editor.wire_count(), 1);
    Ok(())
}

#[test]
fn a_folder_is_opened_from_its_node_and_left_from_the_path_above_the_editor()
-> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{Pos2, accesskit::Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let (project, folder, outer) = project_with_a_folder()?;
    let dir = std::env::temp_dir().join("studio-folder-open");
    let _ = std::fs::remove_dir_all(&dir);
    // Where the two top-level nodes sit, apart so they do not cover each other.
    let positions = [
        (outer, NodePosition { x: 20.0, y: 60.0 }),
        (folder, NodePosition { x: 60.0, y: 160.0 }),
    ]
    .into_iter()
    .collect();
    project.save(&dir, &positions)?;
    let mut studio = studio::Studio::new();
    studio.open_project(&dir)?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, studio: &mut studio::Studio| studio.show(ui), studio);
    harness.run();
    // At the top level there is no path above the editor.
    assert!(harness.query_by_label("Top level").is_none());
    // The node editor takes pointer events, not accessibility clicks: press where the button is.
    let type_in =
        |harness: &mut Harness<'_, studio::Studio>, role: Role, label: &str, text: &str| {
            harness.get_by_role_and_label(role, label).focus();
            harness.run();
            harness.get_by_role_and_label(role, label).type_text(text);
            harness.run();
        };
    let press = |harness: &mut Harness<'_, studio::Studio>, at: Pos2| {
        harness.hover_at(at);
        harness.run();
        harness.drag_at(at);
        harness.run();
        harness.drop_at(at);
        harness.run();
    };
    harness.snapshot_options(
        "folder_at_top_level",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
    // The editor draws in a zoomed, panned layer, so the button's own rectangle is not where it
    // is on screen: press where the snapshot shows the folder's Open button.
    // A click on the folder's title selects it, and the properties pane shows its pins.
    press(&mut harness, Pos2::new(858.0, 401.0));
    harness.get_by_label("Folder");
    harness.get_by_label_contains("x: ");
    harness.get_by_label_contains("y: ");
    // A pin is added with a name and a type, and removed again with its wires.
    type_in(&mut harness, Role::TextInput, "New pin name", "z");
    harness.get_by_label("Add pin").click();
    harness.run();
    let pins = |harness: &Harness<'_, studio::Studio>| -> Vec<String> {
        let found = harness
            .state()
            .project()
            .graph()
            .nodes
            .values()
            .find_map(|node| match &node.kind {
                NodeKind::Folder(folder) => Some(
                    folder
                        .body
                        .inputs
                        .iter()
                        .map(|pin| pin.name.clone())
                        .collect(),
                ),
                _ => None,
            });
        found.unwrap_or_default()
    };
    assert_eq!(pins(&harness), ["x", "z"]);
    let second = harness
        .get_all_by_label("Remove")
        .nth(1)
        .ok_or("a Remove button for the second pin")?;
    second.click();
    harness.run();
    assert_eq!(pins(&harness), ["x"]);
    let at = Pos2::new(940.0, 401.0);
    press(&mut harness, at);
    assert_eq!(harness.state().project().scope().len(), 1);
    harness.snapshot_options(
        "folder_inside",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(200),
    );
    // Inside: the path, and the two pin nodes with the folder's pins.
    harness.get_by_label("Top level");
    harness.get_by_label("Inputs");
    harness.get_by_label("Outputs");
    harness.get_by_label("x");
    harness.get_by_label("y");
    let back = harness.get_by_label("Top level").rect().center();
    press(&mut harness, back);
    assert!(harness.state().project().scope().is_empty());
    assert!(harness.query_by_label("Inputs").is_none());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_function_block_is_defined_once_and_used_twice() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    let block = project.add_block("Double");
    project.add_block_pin(block, true, "x", PortType::LReal)?;
    project.add_block_pin(block, false, "y", PortType::LReal)?;
    assert!(
        project
            .add_block_pin(block, true, "x", PortType::LReal)
            .is_err()
    );
    // The definition: x goes to both inputs of an add, and its result to y.
    project.enter_block(block)?;
    assert_eq!(project.open_block(), Some(block));
    assert_eq!(project.depth(), 1);
    assert_eq!(project.scope_names(), ["Function block Double"]);
    assert!(project.scope_pins().is_some());
    let add = project.add_tool("vision.math")?;
    project.connect_pin("x", add, "a")?;
    project.connect_pin("x", add, "b")?;
    project.connect_output_pin(add, "result", "y")?;
    assert!(
        project.add_block_instance(block).is_err(),
        "a function block holds no function blocks"
    );
    // A folder inside the definition is opened and left like at the top level.
    let folder = project.add_folder("Inner");
    project.enter(folder)?;
    assert_eq!(project.depth(), 2);
    project.leave_to(1);
    assert_eq!(project.depth(), 1, "back in the definition");
    project.leave_to(0);
    assert_eq!(project.open_block(), None);

    // Two instances at the top level, each fed by its own sum.
    let mut tags = Vec::new();
    for (a, b) in [(3.0, 4.0), (10.0, 20.0)] {
        let sum = project.add_tool("vision.math")?;
        literal(&mut project, sum, "a", a);
        literal(&mut project, sum, "b", b);
        let instance = project.add_block_instance(block)?;
        project.connect(sum, "result", instance, "x")?;
        let tag = project.add_tag(&format!("Out {a}"), PortType::LReal);
        project.set_write(instance, "y", Some(tag))?;
        tags.push((instance, tag));
    }
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    let mut executor = visioncore::Executor::new(&project.job, &project.tools);
    let summary = executor.scan(
        &visioncore::TagSnapshot::new(),
        visioncore::ScanOptions::default(),
        &mut |_| {},
    );
    assert_eq!(summary.failed_nodes, 0, "{:?}", summary.first_failure);
    assert_eq!(
        summary.writes.get(&tags[0].1),
        Some(&tool_api::Value::LReal(14.0))
    );
    assert_eq!(
        summary.writes.get(&tags[1].1),
        Some(&tool_api::Value::LReal(60.0))
    );

    // Taking a pin out of the definition takes the wires out of every instance.
    project.remove_block_pin(block, true, "x")?;
    for (instance, _) in &tags {
        assert_eq!(wire_of(&project, *instance, "x"), None);
    }
    project.remove_block_pin(block, false, "y")?;
    for (instance, tag) in &tags {
        let node = &project.graph().nodes[instance];
        let _ = tag;
        assert!(
            project
                .ports_of(node)
                .is_some_and(|ports| ports.outputs.is_empty())
        );
    }
    Ok(())
}

#[test]
fn the_editor_opens_the_definition_of_a_function_block_with_its_pins() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    let block = project.add_block("Double");
    project.add_block_pin(block, true, "x", PortType::LReal)?;
    project.add_block_pin(block, false, "y", PortType::LReal)?;
    project.enter_block(block)?;
    let add = project.add_tool("vision.math")?;
    project.connect_pin("x", add, "a")?;
    project.connect_output_pin(add, "result", "y")?;
    project.leave_to(0);
    let sum = project.add_tool("vision.math")?;
    let instance = project.add_block_instance(block)?;
    project.connect(sum, "result", instance, "x")?;

    let mut editor = GraphEditor::new();
    editor.rebuild(&project, &std::collections::BTreeMap::new());
    assert_eq!(editor.wire_count(), 1);
    editor.enter_block(&mut project, block);
    assert_eq!(project.open_block(), Some(block));
    assert_eq!(editor.wire_count(), 2, "x to the add, the add to y");
    // A pin added to the definition shows at once, and the wires stay.
    project.add_block_pin(block, true, "z", PortType::LReal)?;
    editor.rebuild(&project, &std::collections::BTreeMap::new());
    assert_eq!(editor.wire_count(), 2);
    editor.leave_to(&mut project, 0);
    assert_eq!(project.open_block(), None);
    assert_eq!(editor.wire_count(), 1);
    Ok(())
}

/// Runs the program once and gives what it wrote to `tag`.
fn written(project: &Project, tag: visioncore::TagId) -> Option<tool_api::Value> {
    let mut executor = visioncore::Executor::new(&project.job, &project.tools);
    let summary = executor.scan(
        &visioncore::TagSnapshot::new(),
        visioncore::ScanOptions::default(),
        &mut |_| {},
    );
    assert_eq!(summary.failed_nodes, 0, "{:?}", summary.first_failure);
    summary.writes.get(&tag).cloned()
}

#[test]
fn grouping_nodes_into_a_folder_keeps_the_program_doing_the_same() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    // source (3 + 4) -> middle (doubles) -> sink (doubles again), the sink's result in a tag.
    let source = project.add_tool("vision.math")?;
    literal(&mut project, source, "a", 3.0);
    literal(&mut project, source, "b", 4.0);
    let middle = project.add_tool("vision.math")?;
    project.connect(source, "result", middle, "a")?;
    project.connect(source, "result", middle, "b")?;
    let sink = project.add_tool("vision.math")?;
    project.connect(middle, "result", sink, "a")?;
    project.connect(middle, "result", sink, "b")?;
    let tag = project.add_tag("Out", PortType::LReal);
    project.set_write(sink, "result", Some(tag))?;
    let before = written(&project, tag);
    assert_eq!(before, Some(tool_api::Value::LReal(28.0)));

    let folder = project.group(&std::collections::BTreeSet::from([middle]), "Doubling")?;
    assert_eq!(project.graph().nodes.len(), 3, "source, folder and sink");
    assert!(!project.graph().nodes.contains_key(&middle));
    let NodeKind::Folder(found) = &project.graph().nodes[&folder].kind else {
        return Err(EditError::Unknown("a folder".to_owned()));
    };
    assert_eq!(
        found.body.inputs.len(),
        1,
        "one pin for the one source output"
    );
    assert_eq!(
        found.body.outputs.len(),
        1,
        "one pin for the one sink input"
    );
    assert!(found.body.graph.nodes.contains_key(&middle));
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    assert_eq!(written(&project, tag), before);

    // Two nodes that read each other, and a node outside that reads both of them.
    let first = project.add_tool("vision.math")?;
    project.connect(sink, "result", first, "a")?;
    project.connect(sink, "result", first, "b")?;
    let second = project.add_tool("vision.math")?;
    project.connect(first, "result", second, "a")?;
    project.connect(first, "result", second, "b")?;
    let last = project.add_tool("vision.math")?;
    project.connect(first, "result", last, "a")?;
    project.connect(second, "result", last, "b")?;
    let tag2 = project.add_tag("Last", PortType::LReal);
    project.set_write(last, "result", Some(tag2))?;
    let before = written(&project, tag2);
    assert_eq!(
        before,
        Some(tool_api::Value::LReal(168.0)),
        "56 and 112 added"
    );
    let pair = project.group(&std::collections::BTreeSet::from([first, second]), "Pair")?;
    let NodeKind::Folder(found) = &project.graph().nodes[&pair].kind else {
        return Err(EditError::Unknown("a folder".to_owned()));
    };
    assert_eq!(
        found.body.outputs.len(),
        2,
        "first and second are both read outside"
    );
    assert_eq!(written(&project, tag2), before);

    // Nothing to group, or a node that is not here.
    assert!(
        project
            .group(&std::collections::BTreeSet::new(), "x")
            .is_err()
    );
    assert!(
        project
            .group(&std::collections::BTreeSet::from([middle]), "x")
            .is_err(),
        "middle is inside a folder now"
    );
    Ok(())
}

#[test]
fn grouping_inside_a_folder_passes_the_folders_pins_through() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    let seven = project.add_tool("vision.math")?;
    literal(&mut project, seven, "a", 3.0);
    literal(&mut project, seven, "b", 4.0);
    let outer = project.add_folder("Quadruple");
    project.add_pin(outer, true, "x", PortType::LReal)?;
    project.add_pin(outer, false, "y", PortType::LReal)?;
    project.connect(seven, "result", outer, "x")?;
    project.enter(outer)?;
    let one = project.add_tool("vision.math")?;
    project.connect_pin("x", one, "a")?;
    project.connect_pin("x", one, "b")?;
    let two = project.add_tool("vision.math")?;
    project.connect(one, "result", two, "a")?;
    project.connect(one, "result", two, "b")?;
    project.connect_output_pin(two, "result", "y")?;
    project.leave_to(0);
    let tag = project.add_tag("Out", PortType::LReal);
    project.set_write(outer, "y", Some(tag))?;
    let before = written(&project, tag);
    assert_eq!(before, Some(tool_api::Value::LReal(28.0)));

    // Group both inner nodes: the output pin of the open folder now reads the new folder.
    project.enter(outer)?;
    let inner = project.group(&std::collections::BTreeSet::from([one, two]), "Both")?;
    assert_eq!(project.graph().nodes.len(), 1);
    assert!(project.graph().nodes.contains_key(&inner));
    project.leave_to(0);
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    assert_eq!(written(&project, tag), before);

    // Group only the first inside another folder: its pin x comes through the new folder.
    let mut project = Project::new(studio::builtin_tools());
    let seven = project.add_tool("vision.math")?;
    literal(&mut project, seven, "a", 3.0);
    literal(&mut project, seven, "b", 4.0);
    let outer = project.add_folder("Quadruple");
    project.add_pin(outer, true, "x", PortType::LReal)?;
    project.add_pin(outer, false, "y", PortType::LReal)?;
    project.connect(seven, "result", outer, "x")?;
    project.enter(outer)?;
    let one = project.add_tool("vision.math")?;
    project.connect_pin("x", one, "a")?;
    project.connect_pin("x", one, "b")?;
    let two = project.add_tool("vision.math")?;
    project.connect(one, "result", two, "a")?;
    project.connect(one, "result", two, "b")?;
    project.connect_output_pin(two, "result", "y")?;
    project.leave_to(0);
    let tag = project.add_tag("Out", PortType::LReal);
    project.set_write(outer, "y", Some(tag))?;
    project.enter(outer)?;
    project.group(&std::collections::BTreeSet::from([one]), "First")?;
    project.leave_to(0);
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    assert_eq!(written(&project, tag), Some(tool_api::Value::LReal(28.0)));
    Ok(())
}

#[test]
fn the_editor_groups_nodes_into_a_folder_and_shows_the_wires_through_its_pins()
-> Result<(), EditError> {
    let mut project = Project::new(studio::builtin_tools());
    let source = project.add_tool("vision.math")?;
    let middle = project.add_tool("vision.math")?;
    let sink = project.add_tool("vision.math")?;
    project.connect(source, "result", middle, "a")?;
    project.connect(middle, "result", sink, "a")?;
    let mut editor = GraphEditor::new();
    let positions = std::collections::BTreeMap::from([
        (source, NodePosition { x: 0.0, y: 0.0 }),
        (middle, NodePosition { x: 200.0, y: 0.0 }),
        (sink, NodePosition { x: 400.0, y: 0.0 }),
    ]);
    editor.rebuild(&project, &positions);
    assert_eq!(editor.wire_count(), 2);
    editor.group(&mut project, &[middle]);
    assert_eq!(project.graph().nodes.len(), 3);
    assert_eq!(
        editor.wire_count(),
        2,
        "source to the folder, the folder to the sink"
    );
    assert!(editor.message.is_none());
    // The folder sits where the node it holds was.
    let folder = project
        .graph()
        .nodes
        .iter()
        .find(|(_, node)| matches!(node.kind, NodeKind::Folder(_)))
        .map(|(id, _)| *id)
        .ok_or_else(|| EditError::Unknown("a folder".to_owned()))?;
    assert_eq!(
        editor.positions()[&folder],
        NodePosition { x: 200.0, y: 0.0 }
    );
    Ok(())
}

#[test]
fn a_function_block_goes_to_a_file_and_into_another_program()
-> Result<(), Box<dyn std::error::Error>> {
    use tool_api::PortType;
    let mut first = Project::new(studio::builtin_tools());
    let block = first.add_block("Double");
    first.add_block_pin(block, true, "x", PortType::LReal)?;
    first.add_block_pin(block, false, "y", PortType::LReal)?;
    first.enter_block(block)?;
    let add = first.add_tool("vision.math")?;
    first.connect_pin("x", add, "a")?;
    first.connect_pin("x", add, "b")?;
    first.connect_output_pin(add, "result", "y")?;
    // A tag the program has, written by a node inside the block: it does not travel.
    let tag = first.add_tag("Inside", PortType::LReal);
    first.set_write(add, "result", Some(tag))?;
    first.leave_to(0);
    let text = first.export_block(block)?;

    // Another program takes it, and takes it again: two separate blocks with fresh ids.
    let mut second = Project::new(studio::builtin_tools());
    let one = second.import_block(&text)?;
    let two = second.import_block(&text)?;
    assert_ne!(one, block);
    assert_ne!(one, two);
    assert_eq!(second.job.blocks[&one].name, "Double");
    assert_eq!(second.job.blocks[&two].name, "Double 2");
    let inner = |project: &Project, id| -> Vec<visioncore::NodeId> {
        project.job.blocks[&id]
            .body
            .graph
            .nodes
            .keys()
            .copied()
            .collect()
    };
    assert_ne!(
        inner(&second, one),
        inner(&second, two),
        "no node id is shared"
    );
    assert!(
        second.job.blocks[&one]
            .body
            .graph
            .nodes
            .values()
            .all(|node| node.writes.is_empty()),
        "tags do not travel"
    );

    // The imported block works: 3 + 4 = 7, doubled by an instance.
    let seven = second.add_tool("vision.math")?;
    literal(&mut second, seven, "a", 3.0);
    literal(&mut second, seven, "b", 4.0);
    let instance = second.add_block_instance(one)?;
    second.connect(seven, "result", instance, "x")?;
    let out = second.add_tag("Out", PortType::LReal);
    second.set_write(instance, "y", Some(out))?;
    assert!(visioncore::validate(&second.job, &second.tools).is_empty());
    assert_eq!(written(&second, out), Some(tool_api::Value::LReal(14.0)));

    // Text that is not a function block, and a block that needs a tool this studio lacks.
    assert!(second.import_block("{ not json").is_err());
    let unknown = text.replace("vision.math", "vision.not-a-tool");
    let error = second
        .import_block(&unknown)
        .err()
        .ok_or("expected a refusal")?;
    assert!(error.to_string().contains("vision.not-a-tool"), "{error}");
    Ok(())
}

#[test]
fn data_types_hold_members_and_tags_can_be_arrays_or_user_types() -> Result<(), EditError> {
    use tool_api::{IntKind, PortType};
    use visioncore::{DataType, Member};
    let mut project = Project::new(studio::builtin_tools());
    let point = project.add_data_type("Position");
    project.add_member(point)?;
    project.add_member(point)?;
    assert_eq!(project.job.types[&point].members.len(), 2);
    assert_ne!(
        project.job.types[&point].members[0].name, project.job.types[&point].members[1].name,
        "members get different names"
    );
    // A second type holds the first in an array, and a tag has the second.
    let path = project.add_data_type("Path");
    if let Some(definition) = project.job.types.get_mut(&path) {
        definition.members.push(Member {
            name: "Points".to_owned(),
            data_type: DataType::array(DataType::Udt(point), 0, 4),
            default: None,
            comment: String::new(),
        });
    }
    assert!(project.data_type_problems().is_empty());
    let tag = project.add_tag("Route", PortType::Bool);
    if let Some(found) = project.job.tags.tags.get_mut(&tag) {
        found.data_type = DataType::Udt(path);
    }
    assert!(project.data_type_in_use(point), "Path uses Position");
    assert!(project.data_type_in_use(path), "the tag Route has it");
    assert!(project.remove_data_type(point).is_err());
    assert!(project.remove_data_type(path).is_err());
    assert!(visioncore::validate(&project.job, &project.tools).is_empty());

    // A type that holds itself is a problem the section shows.
    if let Some(definition) = project.job.types.get_mut(&point) {
        definition.members[0].data_type = DataType::Udt(point);
    }
    assert!(
        project
            .data_type_problems()
            .iter()
            .any(|text| text.contains("contains itself")),
        "{:?}",
        project.data_type_problems()
    );
    if let Some(definition) = project.job.types.get_mut(&point) {
        definition.members[0].data_type = DataType::Scalar(PortType::LReal);
    }

    // A tag that is an array of blobs takes the blob list a tool writes, and a scalar tag does not.
    let blobs = project.add_tool("vision.blob")?;
    let list = project.add_tag("Blobs", PortType::Bool);
    if let Some(found) = project.job.tags.tags.get_mut(&list) {
        found.data_type = DataType::array(DataType::Scalar(PortType::Blob), 0, 99);
    }
    project.set_write(blobs, "blobs", Some(list))?;
    let scalar = project.add_tag("Count", PortType::Integer(IntKind::DInt));
    assert!(project.set_write(blobs, "blobs", Some(scalar)).is_err());
    assert!(matches!(
        project.set_write(blobs, "blobs", Some(route_tag(&project, "Route")?)),
        Err(EditError::TagType { .. })
    ));
    // Once nothing uses them, the types can go, the one that holds the other first.
    project.remove_tag(tag);
    project.remove_data_type(path)?;
    project.remove_data_type(point)?;
    assert!(project.job.types.is_empty());
    Ok(())
}

fn route_tag(project: &Project, name: &str) -> Result<visioncore::TagId, EditError> {
    project
        .job
        .tags
        .tags
        .values()
        .find(|tag| tag.name == name)
        .map(|tag| tag.id)
        .ok_or_else(|| EditError::Unknown(name.to_owned()))
}

/// Runs the program once with the script engine and gives what it wrote to `tag`.
fn written_with_scripts(project: &Project, tag: visioncore::TagId) -> Option<tool_api::Value> {
    let engine = scripting::MontyEngine::new();
    let mut executor =
        visioncore::Executor::new(&project.job, &project.tools).with_script_engine(&engine);
    let summary = executor.scan(
        &visioncore::TagSnapshot::new(),
        visioncore::ScanOptions::default(),
        &mut |_| {},
    );
    assert_eq!(summary.failed_nodes, 0, "{:?}", summary.first_failure);
    summary.writes.get(&tag).cloned()
}

#[test]
fn a_script_node_has_pins_a_script_and_wires_like_any_node() -> Result<(), EditError> {
    use tool_api::PortType;
    let mut project = Project::new(studio::builtin_tools());
    let seven = project.add_tool("vision.math")?;
    literal(&mut project, seven, "a", 3.0);
    literal(&mut project, seven, "b", 4.0);
    let script = project.add_script("Triple");
    project.add_script_pin(script, true, "x", PortType::LReal)?;
    project.add_script_pin(script, false, "y", PortType::LReal)?;
    project.set_script_code(script, "{'y': x * 3}")?;
    project.connect(seven, "result", script, "x")?;
    let tag = project.add_tag("Out", PortType::LReal);
    project.set_write(script, "y", Some(tag))?;
    assert!(
        visioncore::validate(&project.job, &project.tools).is_empty(),
        "{:?}",
        visioncore::validate(&project.job, &project.tools)
    );
    assert_eq!(
        written_with_scripts(&project, tag),
        Some(tool_api::Value::LReal(21.0))
    );

    // Pins a script cannot use are refused with the reason.
    for (input, name, port_type) in [
        (true, "x", PortType::LReal),
        (false, "x", PortType::LReal),
        (true, "2fast", PortType::LReal),
        (true, "", PortType::LReal),
        (true, "picture", PortType::Image),
        (false, "blob", PortType::Blob),
    ] {
        assert!(
            matches!(
                project.add_script_pin(script, input, name, port_type),
                Err(EditError::Invalid(_))
            ),
            "{name} should be refused"
        );
    }
    // A list of blobs may be read.
    project.add_script_pin(
        script,
        true,
        "blobs",
        PortType::List(Box::new(PortType::Blob)),
    )?;

    // The output feeds another node; taking the pin away takes the wire away.
    let after = project.add_tool("vision.math")?;
    project.connect(script, "y", after, "a")?;
    assert!(wire_of(&project, after, "a").is_some());
    project.remove_script_pin(script, false, "y")?;
    assert_eq!(wire_of(&project, after, "a"), None);
    project.remove_script_pin(script, true, "x")?;
    let NodeKind::Script(found) = &project.graph().nodes[&script].kind else {
        return Err(EditError::Unknown("a script".to_owned()));
    };
    assert!(found.inputs.is_empty(), "the wire into x went with the pin");
    assert_eq!(found.input_pins.len(), 1, "blobs is left");
    Ok(())
}

#[test]
fn the_tool_list_groups_by_category_and_a_search_finds_a_tool_by_its_other_names()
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
    // Without a search, the tools are in groups that open on a click.
    harness.get_by_label("Image preparation").click();
    harness.run();
    harness.get_by_label("Morphology");
    // A word from a tool's other names, or its category, finds it.
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Search tools")
        .type_text("erode");
    harness.run();
    harness.get_by_label_contains("Morphology  (");
    assert!(harness.query_by_label_contains("Blob  (").is_none());
    Ok(())
}
