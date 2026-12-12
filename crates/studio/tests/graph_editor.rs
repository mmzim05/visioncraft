//! The node editor on its own: backgrounds and snapping to them.

use egui_kittest::Harness;
use studio::{
    Background, Controls, EditorPrefs, GraphEditor, NodePreviews, Project, Timings, builtin_tools,
};

struct State {
    project: Project,
    editor: GraphEditor,
    timings: Timings,
    prefs: EditorPrefs,
}

fn state(prefs: EditorPrefs) -> State {
    let (project, placed) = Project::example(builtin_tools());
    let mut editor = GraphEditor::new();
    editor.rebuild(&project, &placed.into_iter().collect());
    State {
        project,
        editor,
        timings: Timings::default(),
        prefs,
    }
}

fn harness(state: State) -> Harness<'static, State> {
    Harness::builder()
        .with_size(eframe::egui::vec2(700.0, 400.0))
        .build_ui_state(
            |ui, state: &mut State| {
                state.editor.show(
                    ui,
                    &mut state.project,
                    &studio::LastRun {
                        timings: &state.timings,
                        tag_values: &Default::default(),
                    },
                    &Controls::default(),
                    &state.prefs,
                    &NodePreviews::default(),
                );
            },
            state,
        )
}

#[test]
fn the_background_is_plain_a_grid_or_points() {
    let mut results = egui_kittest::SnapshotResults::new();
    for (background, name) in [
        (Background::None, "editor_plain"),
        (Background::Grid, "editor_grid"),
        (Background::Points, "editor_points"),
    ] {
        let mut harness = harness(state(EditorPrefs {
            background,
            ..EditorPrefs::default()
        }));
        harness.run();
        harness.snapshot(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn snapping_puts_every_node_on_a_crossing_of_the_grid() {
    let spacing = 40.0;
    let mut harness = harness(state(EditorPrefs {
        snap: true,
        spacing,
        ..EditorPrefs::default()
    }));
    harness.run();
    let positions = harness.state().editor.positions();
    assert!(positions.len() >= 3);
    for (id, position) in positions {
        for coordinate in [position.x, position.y] {
            let steps = coordinate / spacing;
            assert!(
                (steps - steps.round()).abs() < 1e-3,
                "{id:?} is at {coordinate}, off the grid of {spacing}"
            );
        }
    }
}

#[test]
fn without_snapping_nodes_stay_where_they_were_put() {
    let mut harness = harness(state(EditorPrefs::default()));
    let before = harness.state().editor.positions();
    harness.run();
    assert_eq!(harness.state().editor.positions(), before);
}

#[test]
fn nodes_added_from_the_tool_list_do_not_cover_each_other() -> Result<(), Box<dyn std::error::Error>>
{
    let State {
        mut project,
        mut editor,
        ..
    } = state(EditorPrefs::default());
    for _ in 0..5 {
        editor.add_tool(&mut project, "vision.math")?;
    }
    let positions: Vec<_> = editor.positions().into_values().collect();
    assert_eq!(positions.len(), 8, "three from the example and five new");
    for (index, one) in positions.iter().enumerate() {
        for other in &positions[index + 1..] {
            // A node is about 140 wide and, with a picture under it, 170 tall.
            let apart = (one.x - other.x).abs() >= 140.0 || (one.y - other.y).abs() >= 170.0;
            assert!(
                apart,
                "({}, {}) and ({}, {})",
                one.x, one.y, other.x, other.y
            );
        }
    }
    Ok(())
}
