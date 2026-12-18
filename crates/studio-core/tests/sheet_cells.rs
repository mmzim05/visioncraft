//! The cells of the spreadsheet: what is typed in, formats, rows and columns that come and go,
//! copy and fill, and the values the formulas give.

use std::error::Error;

use sheet_formula::{Edit, Value};
use studio_core::{Project, content_text, parse_typed};
use tool_api::{IntKind, Registry};
use visioncore::{Align, CellPos, Content};

fn tools() -> Registry {
    let mut tools = Registry::new();
    let _ = visiontools::register_all(&mut tools);
    tools
}

fn cell(name: &str) -> Result<CellPos, Box<dyn Error>> {
    CellPos::parse(name).ok_or_else(|| format!("{name} is not a cell").into())
}

fn project() -> Project {
    // The example's nodes sit in column A, its result cells in column B, below row 1.
    let (mut project, _) = Project::example(tools());
    project.sheet_place_missing();
    project
}

#[test]
fn typed_text_becomes_a_number_a_flag_a_formula_or_text() -> Result<(), Box<dyn Error>> {
    assert_eq!(parse_typed("")?, None);
    assert_eq!(parse_typed("3.5")?, Some(Content::Number(3.5)));
    assert_eq!(parse_typed("true")?, Some(Content::Bool(true)));
    assert_eq!(parse_typed("hello")?, Some(Content::Text("hello".into())));
    assert_eq!(
        parse_typed("= sum(a1:a3) * 2")?,
        Some(Content::Formula("SUM(A1:A3)*2".into()))
    );
    assert!(parse_typed("=1+").is_err());
    assert_eq!(content_text(&Content::Formula("A1+1".into())), "=A1+1");
    Ok(())
}

#[test]
fn a_function_cell_is_not_typed_over() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    // A1 is the first function cell of the example.
    assert!(project.sheet_set_text(cell("A1")?, "x").is_err());
    project.sheet_set_text(cell("F10")?, "7")?;
    assert_eq!(project.sheet_cell_text(cell("F10")?), "7");
    project.sheet_set_text(cell("F10")?, "")?;
    assert_eq!(project.sheet_cell_text(cell("F10")?), "");
    Ok(())
}

#[test]
fn rows_put_in_move_contents_formats_and_formulas() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("F2")?, "5")?;
    project.sheet_set_text(cell("F3")?, "=F2*2")?;
    project.sheet_restyle(cell("F3")?, cell("F3")?, &|style| {
        style.bold = true;
        style.align = Align::Right;
    });
    project.sheet_set_row_height(2, Some(40.0));
    project.sheet_edit(Edit::InsertRows { at: 1, count: 2 })?;
    // F2 moved to F4 and F3 to F5; the formula follows its cell.
    assert_eq!(project.sheet_cell_text(cell("F4")?), "5");
    assert_eq!(project.sheet_cell_text(cell("F5")?), "=F4*2");
    assert!(project.sheet_style(cell("F5")?).bold);
    assert!(!project.sheet_style(cell("F3")?).bold);
    assert_eq!(project.page().row_heights.get(&4), Some(&40.0));
    // A function cell moved too: the first one was in A1 and stays, the second moved down.
    assert!(project.sheet.function_at(cell("A1")?).is_some());
    Ok(())
}

#[test]
fn deleting_the_row_of_a_function_cell_is_refused_and_other_rows_close_up()
-> Result<(), Box<dyn Error>> {
    let mut project = project();
    assert!(
        project
            .sheet_edit(Edit::DeleteRows { at: 0, count: 1 })
            .is_err()
    );
    project.sheet_set_text(cell("F20")?, "1")?;
    project.sheet_set_text(cell("G20")?, "=F20+F21")?;
    project.sheet_edit(Edit::DeleteRows { at: 20, count: 1 })?;
    // Row 21 is gone, so the formula in row 20 lost the cell it named.
    assert_eq!(project.sheet_cell_text(cell("G20")?), "=F20+#REF!");
    project.sheet_edit(Edit::DeleteRows { at: 19, count: 1 })?;
    assert_eq!(project.sheet_cell_text(cell("F20")?), "");
    Ok(())
}

#[test]
fn copy_paste_and_fill_shift_the_formulas() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("F1")?, "2")?;
    project.sheet_set_text(cell("G1")?, "=F1*10+$F$1")?;
    let copied = project.sheet_copy_cells(cell("F1")?, cell("G1")?);
    assert_eq!(copied.len(), 2);
    project.sheet_paste_cells(cell("F5")?, &copied, cell("F1")?);
    assert_eq!(project.sheet_cell_text(cell("G5")?), "=F5*10+$F$1");
    // Fill G1 down to G4.
    project.sheet_fill(cell("G1")?, cell("G4")?, true);
    assert_eq!(project.sheet_cell_text(cell("G4")?), "=F4*10+$F$1");
    Ok(())
}

#[test]
fn formulas_read_cells_result_cells_and_node_names() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    // B3 is Blob's first result cell in the example, with the count in one of the cells.
    let blob = project
        .graph()
        .nodes
        .values()
        .find(|node| node.name == "Blob")
        .map(|node| node.id)
        .ok_or("no Blob node")?;
    let count = tool_api::Value::Integer(tool_api::Integer::new(IntKind::DInt, 4)?);
    let output = |node: visioncore::NodeId, port: &str| {
        (node == blob && port == "count").then(|| count.clone())
    };
    project.sheet_set_text(cell("F1")?, "=Blob.count*10")?;
    project.sheet_set_text(cell("F2")?, "=F1+1")?;
    project.sheet_set_text(cell("F3")?, "=Nope.count")?;
    let values = project.sheet_values(&output);
    assert_eq!(values.get(cell("F1")?), Value::Number(40.0));
    assert_eq!(values.get(cell("F2")?), Value::Number(41.0));
    assert!(values.get(cell("F3")?).is_error());
    // The readout that shows the count has the count, and a formula can read it.
    let readout = project
        .sheet
        .readouts
        .iter()
        .find(|readout| readout.node == blob && readout.output == "count")
        .ok_or("no readout of the count")?
        .at;
    project.sheet_set_text(cell("F4")?, &format!("={}+1", readout.name()))?;
    assert_eq!(
        project.sheet_values(&output).get(cell("F4")?),
        Value::Number(5.0)
    );
    Ok(())
}

#[test]
fn the_sheet_with_contents_is_saved_and_read_back() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("F1")?, "=1+2")?;
    project.sheet_restyle(cell("F1")?, cell("F1")?, &|style| style.italic = true);
    let text = project.sheet.to_json()?;
    let read = visioncore::Sheet::from_json(&text)?;
    assert_eq!(read, project.sheet);
    // An older file with no contents still reads.
    let old = r#"{"schema_version":1,"cells":{},"readouts":[]}"#;
    assert!(visioncore::Sheet::from_json(old)?.page.contents.is_empty());
    Ok(())
}

#[test]
fn numbers_show_in_their_format() {
    use studio_core::display;
    use visioncore::NumberFormat;
    let shown = |number: f64, format| display(&Value::Number(number), format);
    assert_eq!(shown(1234567.5, NumberFormat::General), "1234567.5");
    assert_eq!(
        shown(
            1234567.5,
            NumberFormat::Number {
                decimals: 2,
                thousands: true
            }
        ),
        "1,234,567.50"
    );
    assert_eq!(
        shown(
            -12.0,
            NumberFormat::Number {
                decimals: 0,
                thousands: true
            }
        ),
        "-12"
    );
    assert_eq!(shown(0.256, NumberFormat::Percent { decimals: 1 }), "25.6%");
    assert_eq!(
        shown(1234.0, NumberFormat::Scientific { decimals: 2 }),
        "1.23E+03"
    );
    assert_eq!(
        display(
            &Value::Text("x".into()),
            NumberFormat::Percent { decimals: 0 }
        ),
        "x"
    );
}
