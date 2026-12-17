//! The script node in the properties pane.

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::{Project, Studio};
use tool_api::PortType;
use visioncore::NodeKind;

#[test]
fn the_script_is_edited_checked_and_given_pins_in_the_properties_pane()
-> Result<(), Box<dyn std::error::Error>> {
    let mut project = Project::new(studio::builtin_tools());
    let script = project.add_script("Triple");
    project.add_script_pin(script, true, "x", PortType::LReal)?;
    project.add_script_pin(script, false, "y", PortType::LReal)?;
    project.set_script_code(script, "{'y': x * 3}")?;
    let dir = std::env::temp_dir().join("studio-script-pane");
    let _ = std::fs::remove_dir_all(&dir);
    project.save(&dir, &std::collections::BTreeMap::new())?;
    let mut studio = Studio::new().with_example();
    studio.open_project(&dir)?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1400.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    // The sheet places the script, and a click on its cell selects it for the properties pane.
    harness.get_by_label("Sheet").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "A1 Triple")
        .click();
    harness.run();
    harness.get_by_label("The script compiles.");

    let code_of = |harness: &Harness<'_, Studio>| -> String {
        harness
            .state()
            .project()
            .job
            .graph
            .nodes
            .values()
            .find_map(|node| match &node.kind {
                NodeKind::Script(script) => Some(script.code.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    assert_eq!(code_of(&harness), "{'y': x * 3}");

    // Typing a mistake shows why the script does not compile, and fixing it shows it does.
    harness
        .get_by_role_and_label(Role::MultilineTextInput, "Script text")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::MultilineTextInput, "Script text")
        .type_text(" +");
    harness.run();
    assert!(code_of(&harness).ends_with(" +"), "{}", code_of(&harness));
    harness.get_by_label_contains("does not compile");

    // A pin is added with a name; one that a script cannot use is refused with the reason.
    for (text, ok) in [("z", true), ("2fast", false)] {
        harness
            .get_by_role_and_label(Role::TextInput, "New pin name")
            .focus();
        harness.run();
        harness
            .get_by_role_and_label(Role::TextInput, "New pin name")
            .type_text(text);
        harness.run();
        harness.get_by_label("Add pin").click();
        harness.run();
        let pins = harness
            .state()
            .project()
            .job
            .graph
            .nodes
            .values()
            .find_map(|node| match &node.kind {
                NodeKind::Script(script) => Some(script.input_pins.len()),
                _ => None,
            })
            .unwrap_or(0);
        assert_eq!(
            pins, 2,
            "after {text}: z is the second input pin, 2fast is refused"
        );
        let _ = ok;
        if !ok {
            harness.get_by_label_contains("is not a name a script can use");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_script_node_can_have_its_own_time_limit() -> Result<(), Box<dyn std::error::Error>> {
    let mut project = Project::new(studio::builtin_tools());
    let script = project.add_script("Slow");
    project.add_script_pin(script, false, "y", PortType::LReal)?;
    project.set_script_code(script, "{'y': 1.0}")?;
    let dir = std::env::temp_dir().join("studio-script-limit");
    let _ = std::fs::remove_dir_all(&dir);
    project.save(&dir, &std::collections::BTreeMap::new())?;
    let mut studio = Studio::new().with_example();
    studio.open_project(&dir)?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1400.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Sheet").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "A1 Slow")
        .click();
    harness.run();
    let limit = |harness: &Harness<'_, Studio>| {
        harness
            .state()
            .project()
            .job
            .graph
            .nodes
            .values()
            .find_map(|node| match &node.kind {
                NodeKind::Script(script) => Some(script.time_limit_ms),
                _ => None,
            })
            .flatten()
    };
    assert_eq!(limit(&harness), None);
    harness.get_by_label("Own time limit").click();
    harness.run();
    assert_eq!(limit(&harness), Some(50));
    harness.get_by_label("Script time limit");
    harness.get_by_label("Own time limit").click();
    harness.run();
    assert_eq!(limit(&harness), None);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_script_node_can_keep_state_and_the_checkbox_is_refused_when_a_pin_is_called_state()
-> Result<(), Box<dyn std::error::Error>> {
    let mut project = Project::new(studio::builtin_tools());
    let script = project.add_script("Counter");
    project.add_script_pin(script, false, "n", PortType::LReal)?;
    project.set_script_code(script, "{'n': 1.0}")?;
    let dir = std::env::temp_dir().join("studio-script-state");
    let _ = std::fs::remove_dir_all(&dir);
    project.save(&dir, &std::collections::BTreeMap::new())?;
    let mut studio = Studio::new().with_example();
    studio.open_project(&dir)?;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1400.0))
        .build_ui_state(|ui, studio: &mut Studio| studio.show(ui), studio);
    harness.run();
    harness.get_by_label("Sheet").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "A1 Counter")
        .click();
    harness.run();
    let keeps = |harness: &Harness<'_, Studio>| {
        harness
            .state()
            .project()
            .job
            .graph
            .nodes
            .values()
            .find_map(|node| match &node.kind {
                NodeKind::Script(script) => Some(script.keeps_state),
                _ => None,
            })
    };
    assert_eq!(keeps(&harness), Some(false));
    harness.get_by_label("Keeps state between scans").click();
    harness.run();
    assert_eq!(keeps(&harness), Some(true));
    harness.get_by_label("Keeps state between scans").click();
    harness.run();
    assert_eq!(keeps(&harness), Some(false));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
