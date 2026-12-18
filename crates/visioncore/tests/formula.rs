//! Formula nodes run by the executor without any script engine: a formula over the pins that are
//! its cells and names, and a formula that reads another formula.

use std::collections::BTreeMap;

use tool_api::{PortType, Registry, Value};
use visioncore::{
    Binding, Event, Executor, Job, Node, NodeId, NodeKind, NodeStatus, Pin, ScanOptions,
    ScriptLanguage, ScriptNode, TagSnapshot, formula, validate,
};

fn pin(name: &str) -> Pin {
    Pin {
        name: name.to_owned(),
        port_type: PortType::LReal,
    }
}

fn formula_node(code: &str, inputs: &[(&str, Binding<Value>)]) -> ScriptNode {
    ScriptNode {
        input_pins: inputs.iter().map(|(name, _)| pin(name)).collect(),
        output_pins: formula::output_pins(),
        inputs: inputs
            .iter()
            .map(|(name, binding)| ((*name).to_owned(), binding.clone()))
            .collect(),
        code: code.to_owned(),
        language: ScriptLanguage::Formula,
        ..ScriptNode::default()
    }
}

/// Runs one scan with no script engine and gives each node's `result` or its failure.
fn results(job: &Job) -> BTreeMap<NodeId, Result<Value, String>> {
    let registry = Registry::new();
    let mut executor = Executor::new(job, &registry);
    let mut found = BTreeMap::new();
    executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |event| {
        if let Event::NodeFinished(report) = event {
            let id = report.path.last().copied().unwrap_or_default();
            found.insert(
                id,
                match &report.status {
                    NodeStatus::Ok => report
                        .outputs
                        .as_ref()
                        .and_then(|outputs| outputs.get("result").cloned())
                        .ok_or_else(|| "no result".to_owned()),
                    other => Err(format!("{other:?}")),
                },
            );
        }
    });
    found
}

#[test]
fn a_formula_reads_its_pins_as_cells_and_a_second_formula_reads_the_first() {
    let mut job = Job::new("formulas");
    let sum = job.graph.add(Node::new(
        "=C7",
        NodeKind::Script(formula_node(
            "SUM(C5:C6)*2+Blob_count",
            &[
                ("C5", Binding::Literal(Value::LReal(10.0))),
                ("C6", Binding::Literal(Value::LReal(20.0))),
                ("Blob_count", Binding::Literal(Value::LReal(1.0))),
            ],
        )),
    ));
    let next = job.graph.add(Node::new(
        "=C8",
        NodeKind::Script(formula_node(
            "=IF(C7>60,C7/2,0)",
            &[(
                "C7",
                Binding::Wire {
                    node: sum,
                    output: "result".to_owned(),
                },
            )],
        )),
    ));
    assert!(validate(&job, &Registry::new()).is_empty());
    let found = results(&job);
    assert_eq!(found[&sum], Ok(Value::LReal(61.0)));
    assert_eq!(found[&next], Ok(Value::LReal(30.5)));
}

#[test]
fn a_formula_that_gives_an_error_or_text_fails_its_node_with_the_reason() {
    let mut job = Job::new("errors");
    let divide = job
        .graph
        .add(Node::new("=A1", NodeKind::Script(formula_node("1/0", &[]))));
    let text = job.graph.add(Node::new(
        "=A2",
        NodeKind::Script(formula_node("\"a\"&\"b\"", &[])),
    ));
    let found = results(&job);
    assert!(found[&divide].is_err());
    assert!(found[&text].is_err());
}

#[test]
fn a_formula_node_is_saved_with_its_language_and_a_python_node_is_not()
-> Result<(), serde_json::Error> {
    let formula = serde_json::to_value(formula_node("1+1", &[]))?;
    assert_eq!(formula["language"], "Formula");
    let python = serde_json::to_value(ScriptNode::default())?;
    assert!(python.get("language").is_none());
    let back: ScriptNode = serde_json::from_value(formula)?;
    assert_eq!(back.language, ScriptLanguage::Formula);
    Ok(())
}

#[test]
fn a_formula_takes_a_number_out_of_a_shape() {
    use tool_api::{Circle, Line, Point};
    let mut job = Job::new("parts");
    let mut node = |code: &str, pin_name: &str, port_type: PortType, value: Value| {
        let mut script = formula_node(code, &[(pin_name, Binding::Literal(value))]);
        script.input_pins = vec![Pin {
            name: pin_name.to_owned(),
            port_type,
        }];
        job.graph.add(Node::new(code, NodeKind::Script(script)))
    };
    let radius = node(
        "=Find.circle.radius*2",
        "Find_circle",
        PortType::Circle,
        Value::Circle(Circle {
            center: Point::new(10.0, 20.0),
            radius: 4.5,
        }),
    );
    let length = node(
        "=Edge.line.length",
        "Edge_line",
        PortType::Line,
        Value::Line(Line {
            a: Point::new(0.0, 0.0),
            b: Point::new(3.0, 4.0),
        }),
    );
    let missing = node(
        "=Find.point.z",
        "Find_point",
        PortType::Point,
        Value::Point(Point::new(1.0, 2.0)),
    );
    let found = results(&job);
    assert_eq!(found[&radius], Ok(Value::LReal(9.0)));
    assert_eq!(found[&length], Ok(Value::LReal(5.0)));
    // A part the shape does not have is #N/A, and a formula that is an error fails its node.
    assert!(found[&missing].is_err());
}
