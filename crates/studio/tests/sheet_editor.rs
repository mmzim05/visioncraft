//! The sheet as a spreadsheet: typing into cells, formulas, ranges, formats, and rows and columns.

use eframe::egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use studio::Studio;
use visioncore::CellPos;

type Test = Result<(), Box<dyn std::error::Error>>;

fn open() -> Harness<'static, Studio> {
    let mut harness = Harness::builder()
        .with_size(vec2(2000.0, 1000.0))
        .with_step_dt(0.02)
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        );
    harness.run();
    harness.get_by_label("Sheet").click();
    harness.run();
    harness
}

fn cell(name: &str) -> Result<CellPos, Box<dyn std::error::Error>> {
    CellPos::parse(name).ok_or_else(|| format!("{name} is not a cell").into())
}

fn text_of(
    harness: &Harness<'static, Studio>,
    name: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    Ok(harness.state().project().sheet_cell_text(cell(name)?))
}

fn click(harness: &mut Harness<'static, Studio>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

fn press(harness: &mut Harness<'static, Studio>, key: Key, modifiers: Modifiers) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
}

/// Types text into the chosen cell and ends it with Enter.
fn type_in(harness: &mut Harness<'static, Studio>, text: &str) {
    harness.event(Event::Text(text.to_owned()));
    harness.run();
    press(harness, Key::Enter, Modifiers::NONE);
}

#[test]
fn typing_in_a_cell_makes_a_number_and_a_formula_that_is_calculated() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "10");
    type_in(&mut harness, "20");
    type_in(&mut harness, "=SUM(C5:C6)*2");
    assert_eq!(text_of(&harness, "C5")?, "10");
    assert_eq!(text_of(&harness, "C6")?, "20");
    assert_eq!(text_of(&harness, "C7")?, "=SUM(C5:C6)*2");
    // The formula shows its value, and the number is on the right of its cell.
    harness.get_by_label("C7 60");
    Ok(())
}

#[test]
fn the_arrow_keys_move_the_cursor_and_shift_chooses_a_block() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    press(&mut harness, Key::ArrowDown, Modifiers::NONE);
    press(&mut harness, Key::ArrowRight, Modifiers::NONE);
    type_in(&mut harness, "x");
    assert_eq!(text_of(&harness, "D6")?, "x");
    // Enter moved down, so the cursor is in D7; shift and arrows choose D7:E8.
    press(&mut harness, Key::ArrowRight, Modifiers::SHIFT);
    press(&mut harness, Key::ArrowDown, Modifiers::SHIFT);
    harness.get_by_label("D7:E8");
    Ok(())
}

#[test]
fn keys_make_the_chosen_cells_bold_and_clear_them() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "1");
    type_in(&mut harness, "2");
    press(&mut harness, Key::ArrowUp, Modifiers::NONE);
    press(&mut harness, Key::ArrowUp, Modifiers::SHIFT);
    press(&mut harness, Key::B, Modifiers::COMMAND);
    let style = |harness: &Harness<'static, Studio>, name: &str| {
        harness
            .state()
            .project()
            .sheet_style(CellPos::parse(name).unwrap_or(CellPos::new(0, 0)))
    };
    assert!(style(&harness, "C5").bold && style(&harness, "C6").bold);
    // Bold again takes it off.
    press(&mut harness, Key::B, Modifiers::COMMAND);
    assert!(!style(&harness, "C5").bold);
    press(&mut harness, Key::Delete, Modifiers::NONE);
    assert_eq!(text_of(&harness, "C5")?, "");
    assert_eq!(text_of(&harness, "C6")?, "");
    Ok(())
}

#[test]
fn the_formula_bar_edits_the_chosen_cell() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    let bar = || (eframe::egui::accesskit::Role::TextInput, "Formula");
    harness.get_by_role_and_label(bar().0, bar().1).click();
    harness.run();
    harness
        .get_by_role_and_label(bar().0, bar().1)
        .type_text("=1+2");
    harness.run();
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert_eq!(text_of(&harness, "C5")?, "=1+2");
    harness.get_by_label("C5 3");
    Ok(())
}

#[test]
fn a_function_cell_is_not_typed_over() -> Test {
    let mut harness = open();
    click(&mut harness, "A1 Acquire");
    harness.event(Event::Text("5".to_owned()));
    harness.run();
    harness.get_by_label_contains("is a function or result cell");
    assert_eq!(text_of(&harness, "A1")?, "");
    Ok(())
}

#[test]
fn rows_and_columns_are_put_in_and_taken_out_with_the_buttons_and_the_headers() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "7");
    click(&mut harness, "Column B");
    click(&mut harness, "Insert column");
    // The number moved from C to D.
    assert_eq!(text_of(&harness, "D5")?, "7");
    // The result cells in B moved to C with the function cells staying in A.
    harness.get_by_label_contains("C3 Blobs:");
    click(&mut harness, "Row 5");
    click(&mut harness, "Delete row");
    assert_eq!(text_of(&harness, "D5")?, "");
    // A row with a function cell in it is refused.
    click(&mut harness, "Row 1");
    click(&mut harness, "Delete row");
    harness.get_by_label_contains("a function cell is in the way");
    Ok(())
}

#[test]
fn copy_and_paste_shift_formulas_and_fill_down_copies_them() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "2");
    type_in(&mut harness, "=C5*10");
    press(&mut harness, Key::ArrowUp, Modifiers::NONE);
    press(&mut harness, Key::C, Modifiers::COMMAND);
    click(&mut harness, "E6 empty");
    press(&mut harness, Key::V, Modifiers::COMMAND);
    // The cell moved two columns right and the formula's address with it.
    assert_eq!(text_of(&harness, "E6")?, "=E5*10");
    // Fill down: E6 over E6:E9.
    press(&mut harness, Key::ArrowDown, Modifiers::SHIFT);
    press(&mut harness, Key::ArrowDown, Modifiers::SHIFT);
    press(&mut harness, Key::D, Modifiers::COMMAND);
    assert_eq!(text_of(&harness, "E8")?, "=E7*10");
    Ok(())
}

#[test]
fn a_typed_cell_is_undone_and_redone_like_a_node() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "42");
    press(&mut harness, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(text_of(&harness, "C5")?, "42");
    press(&mut harness, Key::Z, Modifiers::COMMAND);
    assert_eq!(text_of(&harness, "C5")?, "");
    press(&mut harness, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(text_of(&harness, "C5")?, "42");
    Ok(())
}

#[test]
fn a_typed_formula_is_a_node_of_the_job_that_undo_takes_away_with_it() -> Test {
    let mut harness = open();
    let before = harness.state().project().job.graph.nodes.len();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "=1+2");
    let project = harness.state().project();
    assert_eq!(project.job.graph.nodes.len(), before + 1);
    assert_eq!(project.page().formula_nodes.len(), 1);
    // The node editor does not draw it.
    harness.get_by_label("Nodes").click();
    harness.run();
    harness.get_by_label("Threshold");
    assert!(harness.query_by_label("=C5").is_none());
    harness.get_by_label("Sheet").click();
    harness.run();
    // One undo takes back the cell and its node together.
    press(&mut harness, Key::Z, Modifiers::COMMAND);
    let project = harness.state().project();
    assert_eq!(project.job.graph.nodes.len(), before);
    assert!(project.page().formula_nodes.is_empty());
    assert_eq!(text_of(&harness, "C5")?, "");
    Ok(())
}

#[test]
fn a_folder_has_its_own_typed_cells() -> Test {
    let mut harness = open();
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "42");
    let project = harness.state_mut().project_mut();
    let named = |project: &studio::Project, name: &str| {
        project
            .job
            .graph
            .nodes
            .iter()
            .find(|(_, node)| node.name == name)
            .map(|(id, _)| *id)
    };
    let threshold = named(project, "Threshold").ok_or("no Threshold")?;
    let blob = named(project, "Blob").ok_or("no Blob")?;
    project.group(&std::collections::BTreeSet::from([threshold, blob]), "Find")?;
    let folder = named(project, "Find").ok_or("no folder")?;
    project.enter(folder)?;
    harness.run();
    // The folder's sheet does not show the top level's 42, and takes its own.
    harness.get_by_label_contains("C5 empty");
    click(&mut harness, "C5 empty");
    type_in(&mut harness, "7");
    assert_eq!(
        harness
            .state()
            .project()
            .sheet_cell_text(visioncore::CellPos::new(2, 4)),
        "7"
    );
    harness.state_mut().project_mut().leave_to(0);
    harness.run();
    assert_eq!(
        harness
            .state()
            .project()
            .sheet_cell_text(visioncore::CellPos::new(2, 4)),
        "42"
    );
    Ok(())
}

#[test]
fn the_help_window_opens_from_the_help_menu_and_shows_the_pages() -> Test {
    let mut harness = open();
    harness.get_by_label("Help").click();
    harness.run();
    // The menu is open: its first item is Help again.
    harness
        .get_all_by_label("Help")
        .nth(1)
        .ok_or("no Help item")?
        .click();
    harness.run();
    // The window's page buttons come after the Tools pane's tab.
    harness
        .get_all_by_label("Tools")
        .last()
        .ok_or("no Tools page")?
        .click();
    harness.run();
    harness.get_by_label_contains("vision.threshold");
    harness
        .get_all_by_label("Sheet and formulas")
        .last()
        .ok_or("no Sheet page")?
        .click();
    harness.run();
    harness.get_by_label_contains("GETCOUNT(Tool)");
    Ok(())
}
