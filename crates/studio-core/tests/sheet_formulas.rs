//! Formulas typed into the sheet are nodes of the job: wired to the cells and names they read,
//! kept while the cell has a formula, and run by the executor.

use std::collections::BTreeMap;
use std::error::Error;

use sheet_formula::Edit;
use studio_core::Project;
use tool_api::{Registry, Value};
use visioncore::{
    Binding, CellPos, Event, Executor, NodeId, NodeKind, NodeStatus, ScanOptions, ScriptLanguage,
    TagSnapshot, validate,
};

fn tools() -> Registry {
    let mut tools = Registry::new();
    let _ = visiontools::register_all(&mut tools);
    tools
}

fn cell(name: &str) -> Result<CellPos, Box<dyn Error>> {
    CellPos::parse(name).ok_or_else(|| format!("{name} is not a cell").into())
}

fn project() -> Project {
    let (mut project, _) = Project::example(tools());
    project.sheet_place_missing();
    project
}

fn formula_nodes(project: &Project) -> Vec<(String, NodeId)> {
    project
        .job
        .graph
        .nodes
        .values()
        .filter(|node| {
            matches!(&node.kind, NodeKind::Script(script) if script.language == ScriptLanguage::Formula)
        })
        .map(|node| (node.name.clone(), node.id))
        .collect()
}

fn run(project: &Project) -> BTreeMap<String, Option<Value>> {
    let registry = tools();
    let mut executor = Executor::new(&project.job, &registry);
    let mut found = BTreeMap::new();
    executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |event| {
        if let Event::NodeFinished(report) = event {
            let name = project
                .job
                .graph
                .nodes
                .get(&report.path.last().copied().unwrap_or_default())
                .map(|node| node.name.clone())
                .unwrap_or_default();
            if report.status == NodeStatus::Ok {
                found.insert(
                    name,
                    report
                        .outputs
                        .as_ref()
                        .and_then(|outputs| outputs.get("result").cloned()),
                );
            }
        }
    });
    found
}

#[test]
fn a_formula_becomes_a_node_that_is_wired_and_the_run_computes_it() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("C5")?, "10")?;
    project.sheet_set_text(cell("C6")?, "20")?;
    project.sheet_set_text(cell("C7")?, "=SUM(C5:C6)*2")?;
    project.sheet_set_text(cell("C8")?, "=C7+1")?;
    let nodes = formula_nodes(&project);
    assert_eq!(
        nodes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .len(),
        2
    );
    let problems = validate(&project.job, &tools());
    assert!(problems.is_empty(), "{problems:?}");
    let found = run(&project);
    assert_eq!(found["=C7"], Some(Value::LReal(60.0)));
    assert_eq!(found["=C8"], Some(Value::LReal(61.0)));
    Ok(())
}

#[test]
fn a_formula_reads_a_result_cell_and_a_name_of_the_program() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    // The example's Threshold has a result cell with its level, in B2; Blob's count is named.
    project.sheet_set_text(cell("D1")?, "=B2*2")?;
    project.sheet_set_text(cell("D2")?, "=Threshold.level+1")?;
    let nodes = formula_nodes(&project);
    assert_eq!(nodes.len(), 2);
    for (_, id) in &nodes {
        let Some(NodeKind::Script(script)) = project.job.graph.nodes.get(id).map(|node| &node.kind)
        else {
            return Err("not a script".into());
        };
        assert_eq!(script.input_pins.len(), 1, "{:?}", script.input_pins);
        assert!(matches!(
            script.inputs.values().next(),
            Some(Binding::Wire { .. })
        ));
    }
    assert!(validate(&project.job, &tools()).is_empty());
    Ok(())
}

#[test]
fn the_node_stays_while_the_cell_has_a_formula_and_goes_with_it() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("C7")?, "=1+2")?;
    let first = formula_nodes(&project);
    project.sheet_set_text(cell("C7")?, "=1+3")?;
    assert_eq!(formula_nodes(&project)[0].1, first[0].1, "the same node");
    // Rows put in above move the cell and the node's name, and the node stays.
    project.sheet_edit(Edit::InsertRows { at: 3, count: 2 })?;
    let moved = formula_nodes(&project);
    assert_eq!(moved[0].0, "=C9");
    assert_eq!(moved[0].1, first[0].1);
    // A number typed over the formula takes the node away.
    project.sheet_set_text(cell("C9")?, "5")?;
    assert!(formula_nodes(&project).is_empty());
    assert!(project.page().formula_nodes.is_empty());
    Ok(())
}

#[test]
fn a_formula_that_reads_itself_is_not_made_a_node() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("C5")?, "=C6")?;
    project.sheet_set_text(cell("C6")?, "=C5")?;
    project.sheet_set_text(cell("C7")?, "=1")?;
    let names: Vec<String> = formula_nodes(&project)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, vec!["=C7".to_owned()]);
    assert!(validate(&project.job, &tools()).is_empty());
    Ok(())
}

#[test]
fn a_folder_has_its_own_sheet_and_its_formulas_are_nodes_of_its_own_graph()
-> Result<(), Box<dyn Error>> {
    let mut project = project();
    let named = |project: &Project, name: &str| {
        project
            .job
            .graph
            .nodes
            .values()
            .find(|node| node.name == name)
            .map(|node| node.id)
    };
    let threshold = named(&project, "Threshold").ok_or("no Threshold")?;
    let blob = named(&project, "Blob").ok_or("no Blob")?;
    project.sheet_set_text(cell("F1")?, "=7")?;
    let folder = project.group(&std::collections::BTreeSet::from([threshold, blob]), "Find")?;
    let top_nodes = project.job.graph.nodes.len();
    project.enter(folder)?;
    project.sheet_place_missing();
    // The folder's sheet starts empty: the top level's F1 is not here.
    assert_eq!(project.sheet_cell_text(cell("F1")?), "");
    project.sheet_set_text(cell("F1")?, "=GETCOUNT(Blob)+1")?;
    project.sheet_set_text(cell("F2")?, "=F1*2")?;
    // The formula nodes are in the folder's graph, not the top level's.
    assert_eq!(project.job.graph.nodes.len(), top_nodes);
    let inside: Vec<String> = project
        .graph()
        .nodes
        .values()
        .filter(|node| node.name.starts_with('='))
        .map(|node| node.name.clone())
        .collect();
    assert_eq!(inside.len(), 2, "{inside:?}");
    assert!(validate(&project.job, &tools()).is_empty());
    // A row put in moves the folder's cells and not the top level's.
    project.sheet_edit(Edit::InsertRows { at: 0, count: 1 })?;
    assert_eq!(project.sheet_cell_text(cell("F2")?), "=GETCOUNT(Blob)+1");
    project.leave_to(0);
    // Both sheets are saved with the program and come back as they were.
    let again = visioncore::Sheet::from_json(&project.sheet.to_json()?)?;
    assert_eq!(again, project.sheet);
    assert_eq!(again.pages.len(), 1);
    assert_eq!(project.sheet_cell_text(cell("F1")?), "=7");
    assert_eq!(project.sheet_cell_text(cell("F2")?), "");
    // The top level's formula still works when the folder's page does too.
    let found = run(&project);
    assert_eq!(found["=F1"], Some(Value::LReal(7.0)));
    Ok(())
}

#[test]
fn a_parameter_reads_a_formula_and_the_run_gives_the_tool_the_formulas_value()
-> Result<(), Box<dyn Error>> {
    let mut project = project();
    let threshold = project
        .job
        .graph
        .nodes
        .values()
        .find(|node| node.name == "Threshold")
        .map(|node| node.id)
        .ok_or("no Threshold")?;
    project.sheet_set_text(cell("D1")?, "=100+28")?;
    project.sheet_bind_param(threshold, "level", "=D1")?;
    let formula = project
        .page()
        .formula_nodes
        .get(&cell("D1")?)
        .copied()
        .ok_or("no formula node")?;
    assert_eq!(
        project.sheet_param_wire(threshold, "level"),
        Some((formula, "whole".to_owned(), Some("=D1".to_owned())))
    );
    // The program is valid, and a column put in moves the cell while the parameter stays wired.
    assert!(validate(&project.job, &tools()).is_empty());
    project.sheet_edit(Edit::InsertCols { at: 3, count: 1 })?;
    assert_eq!(
        project.sheet_param_wire(threshold, "level"),
        Some((formula, "whole".to_owned(), Some("=E1".to_owned())))
    );
    Ok(())
}

#[test]
fn a_getter_reads_the_same_output_of_any_tool_by_its_role() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    project.sheet_set_text(cell("D1")?, "=GETCOUNT(Blob)")?;
    project.sheet_set_text(cell("D2")?, "=GET(Threshold, \"level\")+1")?;
    project.sheet_set_text(cell("D3")?, "=Blob.count")?;
    project.sheet_set_text(cell("D4")?, "=GETMEAN(Blob)")?;
    // The getters wire the same output the long name does.
    let source = |at: &str| -> Result<(NodeId, String), Box<dyn Error>> {
        let id = project
            .page()
            .formula_nodes
            .get(&cell(at)?)
            .copied()
            .ok_or("no node")?;
        let Some(NodeKind::Script(script)) =
            project.job.graph.nodes.get(&id).map(|node| &node.kind)
        else {
            return Err("not a script".into());
        };
        match script.inputs.values().next() {
            Some(Binding::Wire { node, output }) => Ok((*node, output.clone())),
            other => Err(format!("not wired: {other:?}").into()),
        }
    };
    assert_eq!(source("D1")?, source("D3")?);
    assert_eq!(source("D2")?.1, "level");
    assert_eq!(source("D1")?.1, "count");
    assert!(validate(&project.job, &tools()).is_empty());
    // A getter for an output the tool does not have is #NAME?, not a made-up zero.
    let values = project.sheet_values(&|_, _| None);
    assert_eq!(
        values.get(cell("D4")?),
        sheet_formula::Value::Error(sheet_formula::CellError::Name)
    );
    Ok(())
}

#[test]
fn every_getter_reads_the_output_named_after_its_role() {
    for (function, role) in sheet_formula::GETTERS {
        let tree = sheet_formula::parse(&format!("{function}(Tool)")).ok();
        let read = tree.and_then(|tree| match tree {
            sheet_formula::Expr::Call(name, arguments) => {
                sheet_formula::getter_name(&name, &arguments)
            }
            _ => None,
        });
        assert_eq!(read, Some(format!("Tool.{role}")), "{function}");
    }
}

#[test]
fn a_formula_reads_a_number_inside_the_shape_a_tool_gives() -> Result<(), Box<dyn Error>> {
    let mut project = project();
    let circle = project.add_tool("vision.find-circle")?;
    project.sheet_place_missing();
    if let Some(node) = project.job.graph.nodes.get_mut(&circle) {
        node.name = "Ring".to_owned();
    }
    project.sheet_set_text(cell("H1")?, "=GET(Ring, \"circle.radius\")*2")?;
    project.sheet_set_text(cell("H2")?, "=Ring.found")?;
    let id = project
        .page()
        .formula_nodes
        .get(&cell("H1")?)
        .copied()
        .ok_or("no node")?;
    let Some(NodeKind::Script(script)) = project.job.graph.nodes.get(&id).map(|node| &node.kind)
    else {
        return Err("not a script".into());
    };
    // The pin is the whole circle, wired to the tool's circle output; the formula takes the radius.
    assert_eq!(script.input_pins.len(), 1);
    assert_eq!(script.input_pins[0].port_type, tool_api::PortType::Circle);
    assert_eq!(
        script.inputs.values().next(),
        Some(&Binding::Wire {
            node: circle,
            output: "circle".to_owned()
        })
    );
    // The tool itself has no picture wired, but the formulas have nothing wrong.
    let problems: Vec<String> = validate(&project.job, &tools())
        .into_iter()
        .map(|problem| problem.message)
        .filter(|message| message.contains("'=H"))
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    Ok(())
}
