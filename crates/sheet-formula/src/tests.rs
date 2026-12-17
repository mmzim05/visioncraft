use std::collections::BTreeMap;

use crate::{Addr, Cell, CellError, Edit, Expr, Grid, Value, calculate, column_name, parse, print};

type Test = Result<(), Box<dyn std::error::Error>>;

fn grid(cells: &[(&str, &str)]) -> Result<Grid, Box<dyn std::error::Error>> {
    let mut grid = Grid::new();
    for (name, text) in cells {
        let Expr::Ref(at) = parse(name)? else {
            return Err("not a cell".into());
        };
        let cell = if let Some(formula) = text.strip_prefix('=') {
            Cell::Formula(parse(formula)?)
        } else if let Ok(number) = text.parse::<f64>() {
            Cell::Value(Value::Number(number))
        } else {
            Cell::Value(Value::Text((*text).to_owned()))
        };
        grid.insert((at.col, at.row), cell);
    }
    Ok(grid)
}

fn value_of(text: &str, cells: &[(&str, &str)]) -> Result<Value, Box<dyn std::error::Error>> {
    let mut all = grid(cells)?;
    all.insert((9, 99), Cell::Formula(parse(text)?));
    let done = calculate(&all, &|_| None);
    done.get(&(9, 99)).cloned().ok_or_else(|| "no value".into())
}

fn number(text: &str) -> Result<f64, Box<dyn std::error::Error>> {
    match value_of(text, &[])? {
        Value::Number(number) => Ok(number),
        other => Err(format!("{text} gave {other:?}").into()),
    }
}

#[test]
fn arithmetic_follows_the_usual_order_and_a_minus_binds_before_a_power() -> Test {
    assert!((number("1+2*3")? - 7.0).abs() < 1e-12);
    assert!((number("(1+2)*3")? - 9.0).abs() < 1e-12);
    assert!((number("-2^2")? - 4.0).abs() < 1e-12);
    assert!((number("2^3^2")? - 64.0).abs() < 1e-12);
    assert!((number("50%*4")? - 2.0).abs() < 1e-12);
    assert!((number("10/4")? - 2.5).abs() < 1e-12);
    assert_eq!(value_of("1/0", &[])?, Value::Error(CellError::Div0));
    Ok(())
}

#[test]
fn cells_ranges_and_functions_are_read_from_the_grid() -> Test {
    let cells = [("A1", "2"), ("A2", "3"), ("A3", "=A1*A2"), ("B1", "text")];
    assert_eq!(value_of("A3", &cells)?, Value::Number(6.0));
    assert_eq!(value_of("SUM(A1:A3)", &cells)?, Value::Number(11.0));
    assert_eq!(value_of("AVERAGE(A1:A2)", &cells)?, Value::Number(2.5));
    assert_eq!(value_of("MAX(A1:A3,1)", &cells)?, Value::Number(6.0));
    assert_eq!(value_of("COUNT(A1:B3)", &cells)?, Value::Number(3.0));
    assert_eq!(value_of("COUNTA(A1:B3)", &cells)?, Value::Number(4.0));
    assert_eq!(value_of("SUM(B1)", &cells)?, Value::Number(0.0));
    assert_eq!(value_of("B1+1", &cells)?, Value::Error(CellError::Value));
    assert_eq!(value_of("SUMIF(A1:A3,\">2\")", &cells)?, Value::Number(9.0));
    assert_eq!(value_of("COUNTIF(A1:A3,3)", &cells)?, Value::Number(1.0));
    Ok(())
}

#[test]
fn text_logic_and_errors() -> Test {
    let none: [(&str, &str); 0] = [];
    assert_eq!(value_of("\"a\"&\"b\"&1", &none)?, Value::Text("ab1".into()));
    assert_eq!(
        value_of("IF(1<2,\"yes\",\"no\")", &none)?,
        Value::Text("yes".into())
    );
    assert_eq!(value_of("IF(1>2,1/0,5)", &none)?, Value::Number(5.0));
    assert_eq!(value_of("IFERROR(1/0,-1)", &none)?, Value::Number(-1.0));
    assert_eq!(value_of("AND(1,2>1)", &none)?, Value::Bool(true));
    assert_eq!(
        value_of("LEFT(\"hello\",2)", &none)?,
        Value::Text("he".into())
    );
    assert_eq!(
        value_of("MID(\"hello\",2,3)", &none)?,
        Value::Text("ell".into())
    );
    assert_eq!(value_of("LEN(\"héllo\")", &none)?, Value::Number(5.0));
    assert_eq!(value_of("ROUND(2.567,2)", &none)?, Value::Number(2.57));
    assert_eq!(value_of("MOD(-1,3)", &none)?, Value::Number(2.0));
    assert_eq!(value_of("NOSUCH(1)", &none)?, Value::Error(CellError::Name));
    assert_eq!(value_of("\"b\">\"A\"", &none)?, Value::Bool(true));
    assert_eq!(value_of("HYPOT(3,4)", &none)?, Value::Number(5.0));
    Ok(())
}

#[test]
fn a_loop_is_circular_and_so_is_everything_that_reads_it() -> Test {
    let cells = [
        ("A1", "=B1"),
        ("B1", "=A1"),
        ("C1", "=A1+1"),
        ("D1", "=SUM(1,2)"),
    ];
    let done = calculate(&grid(&cells)?, &|_| None);
    assert_eq!(done[&(0, 0)], Value::Error(CellError::Circular));
    assert_eq!(done[&(2, 0)], Value::Error(CellError::Circular));
    assert_eq!(done[&(3, 0)], Value::Number(3.0));
    Ok(())
}

#[test]
fn a_name_is_read_from_outside_the_grid() -> Test {
    let mut all = Grid::new();
    all.insert((0, 0), Cell::Formula(parse("Blob.count*2")?));
    let done = calculate(&all, &|name| {
        (name == "Blob.count").then_some(Value::Number(21.0))
    });
    assert_eq!(done[&(0, 0)], Value::Number(42.0));
    let done = calculate(&all, &|_| None);
    assert_eq!(done[&(0, 0)], Value::Error(CellError::Name));
    Ok(())
}

#[test]
fn a_formula_prints_back_the_way_it_was_read() -> Test {
    for text in [
        "SUM(A1:B3)*2",
        "$A$1+B$2",
        "(1+2)*3",
        "-(2^2)",
        "\"a\"\"b\"&C3",
        "IF(A1>=1,\"x\",#N/A)",
        "10-(3-2)",
        "50%+1",
    ] {
        let tree = parse(text)?;
        assert_eq!(parse(&print(&tree))?, tree, "{text}");
    }
    assert_eq!(print(&parse("sum( a1:b2 , 1.50 )")?), "SUM(A1:B2,1.5)");
    assert_eq!(column_name(0), "A");
    assert_eq!(column_name(26), "AA");
    Ok(())
}

#[test]
fn bad_formulas_are_refused() {
    for text in ["1+", "(1", "\"a", "1 2", "SUM(1", "@"] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_copied_formula_moves_what_is_not_fixed() -> Test {
    let tree = parse("A1+$B$2+C$3+$D4")?;
    assert_eq!(print(&tree.shifted(1, 2)), "B3+$B$2+D$3+$D6");
    assert_eq!(print(&parse("A1")?.shifted(-1, 0)), "#REF!");
    Ok(())
}

#[test]
fn rows_and_columns_that_come_or_go_move_the_references() -> Test {
    let tree = parse("SUM(A2:A5)+B3+C9")?;
    // A row put in before row 4 (index 3): A2:A6, B3 stays, C9 moves to C10.
    let inserted = tree.adjusted(Edit::InsertRows { at: 3, count: 1 });
    assert_eq!(print(&inserted), "SUM(A2:A6)+B3+C10");
    // Row 3 removed: B3 is gone, the block shrinks, C9 moves up.
    let deleted = tree.adjusted(Edit::DeleteRows { at: 2, count: 1 });
    assert_eq!(print(&deleted), "SUM(A2:A4)+#REF!+C8");
    // A column put in before A.
    let columns = tree.adjusted(Edit::InsertCols { at: 0, count: 2 });
    assert_eq!(print(&columns), "SUM(C2:C5)+D3+E9");
    // The whole block removed.
    let gone = parse("SUM(A2:A3)")?.adjusted(Edit::DeleteRows { at: 1, count: 2 });
    assert_eq!(print(&gone), "SUM(#REF!)");
    assert_eq!(Edit::DeleteRows { at: 1, count: 2 }.cell(0, 2), None);
    assert_eq!(
        Edit::InsertCols { at: 1, count: 1 }.cell(1, 0),
        Some((2, 0))
    );
    let _ = (Addr::new(0, 0), BTreeMap::<u8, u8>::new());
    Ok(())
}
