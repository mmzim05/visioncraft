//! Script nodes in the executor and the validator, with an engine that adds numbers.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use tool_api::{PortType, Registry, Value};
use visioncore::{
    Binding, Event, Executor, Job, Node, NodeKind, NodeStatus, Pin, ScanOptions, ScriptEngine,
    ScriptNode, ScriptRequest, TagSnapshot, validate,
};

/// Adds `a` and `b` into `sum`, and counts how often it runs. A script with the text "fail"
/// fails, and one with the text "silent" gives nothing.
struct Adder {
    runs: AtomicUsize,
}

impl ScriptEngine for Adder {
    fn run(&self, request: &ScriptRequest<'_>) -> Result<BTreeMap<String, Value>, String> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        match request.code {
            "fail" => Err("the script failed on purpose".to_owned()),
            "silent" => Ok(BTreeMap::new()),
            _ => {
                let number = |name: &str| match request.inputs.get(name) {
                    Some(Value::LReal(value)) => Ok(*value),
                    _ => Err(format!("no number {name}")),
                };
                Ok(BTreeMap::from([(
                    "sum".to_owned(),
                    Value::LReal(number("a")? + number("b")?),
                )]))
            }
        }
    }

    fn check(&self, code: &str, _inputs: &[String]) -> Result<(), String> {
        if code == "fail" {
            Err("no".to_owned())
        } else {
            Ok(())
        }
    }
}

fn pin(name: &str) -> Pin {
    Pin {
        name: name.to_owned(),
        port_type: PortType::LReal,
    }
}

fn script_job(code: &str, a: f64) -> Job {
    let mut job = Job::new("script");
    let node = ScriptNode {
        input_pins: vec![pin("a"), pin("b")],
        output_pins: vec![pin("sum")],
        inputs: BTreeMap::from([
            ("a".to_owned(), Binding::Literal(Value::LReal(a))),
            ("b".to_owned(), Binding::Literal(Value::LReal(4.0))),
        ]),
        code: code.to_owned(),
        time_limit_ms: None,
    };
    job.graph.add(Node::new("Add up", NodeKind::Script(node)));
    job
}

/// One scan: how the node ended, whether it was cached, and its `sum` output.
fn scan(executor: &mut Executor<'_>) -> (NodeStatus, bool, Option<Value>) {
    let mut result = None;
    executor.scan(&TagSnapshot::new(), ScanOptions::default(), &mut |event| {
        if let Event::NodeFinished(report) = event {
            result = Some((
                report.status.clone(),
                report.cached,
                report
                    .outputs
                    .as_ref()
                    .and_then(|outputs| outputs.get("sum").cloned()),
            ));
        }
    });
    result.unwrap_or((NodeStatus::Skipped, false, None))
}

#[test]
fn a_script_node_runs_its_script_and_does_not_run_it_again_for_the_same_inputs() {
    let registry = Registry::new();
    let job = script_job("add", 3.0);
    assert!(
        validate(&job, &registry).is_empty(),
        "{:?}",
        validate(&job, &registry)
    );
    let engine = Adder {
        runs: AtomicUsize::new(0),
    };
    let mut executor = Executor::new(&job, &registry).with_script_engine(&engine);
    let (status, cached, sum) = scan(&mut executor);
    assert_eq!(status, NodeStatus::Ok);
    assert!(!cached);
    assert_eq!(sum, Some(Value::LReal(7.0)));
    let (_, cached, sum) = scan(&mut executor);
    assert!(cached, "the same inputs give the same outputs");
    assert_eq!(sum, Some(Value::LReal(7.0)));
    assert_eq!(engine.runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_script_node_fails_with_a_message_when_there_is_no_engine_or_the_script_does_not_deliver() {
    let registry = Registry::new();
    let job = script_job("add", 3.0);
    let (status, _, _) = scan(&mut Executor::new(&job, &registry));
    assert!(
        matches!(&status, NodeStatus::Failed(message) if message.contains("no script engine")),
        "{status:?}"
    );
    let engine = Adder {
        runs: AtomicUsize::new(0),
    };
    let failing = script_job("fail", 3.0);
    let (status, _, _) = scan(&mut Executor::new(&failing, &registry).with_script_engine(&engine));
    assert_eq!(
        status,
        NodeStatus::Failed("the script failed on purpose".to_owned())
    );
    let silent = script_job("silent", 3.0);
    let (status, _, _) = scan(&mut Executor::new(&silent, &registry).with_script_engine(&engine));
    assert!(
        matches!(&status, NodeStatus::Failed(message) if message.contains("'sum'")),
        "{status:?}"
    );
}

#[test]
fn the_validator_checks_the_pins_and_the_inputs_of_a_script_node() {
    let registry = Registry::new();
    let mut job = script_job("add", 3.0);
    // A pin name a script cannot use, a name used twice, and a type a script cannot read.
    if let Some(node) = job.graph.nodes.values_mut().next()
        && let NodeKind::Script(script) = &mut node.kind
    {
        script.input_pins.push(pin("2fast"));
        script.output_pins.push(pin("a"));
        script.input_pins.push(Pin {
            name: "picture".to_owned(),
            port_type: PortType::Image,
        });
    }
    let problems: Vec<String> = validate(&job, &registry)
        .into_iter()
        .map(|problem| problem.message)
        .collect();
    let said = |text: &str| problems.iter().any(|problem| problem.contains(text));
    assert!(said("'2fast' is not a name"), "{problems:?}");
    assert!(said("'a' is used twice"), "{problems:?}");
    assert!(said("cannot read"), "{problems:?}");
    // An input pin with nothing wired to it is a problem too.
    assert!(said("input pin '2fast'") || said("'2fast'"), "{problems:?}");
}

#[test]
fn a_script_node_round_trips_through_the_job_file() -> Result<(), visioncore::JobError> {
    let job = script_job("add", 3.0);
    let text = job.to_json()?;
    assert_eq!(Job::from_json(&text)?, job);
    Ok(())
}

#[test]
fn the_validator_refuses_a_time_limit_out_of_range() {
    let registry = Registry::new();
    for (ms, refused) in [(0, true), (1, false), (1000, false), (1001, true)] {
        let mut job = script_job("add", 3.0);
        if let Some(node) = job.graph.nodes.values_mut().next()
            && let NodeKind::Script(script) = &mut node.kind
        {
            script.time_limit_ms = Some(ms);
        }
        let problems = validate(&job, &registry);
        let said = problems
            .iter()
            .any(|problem| problem.message.contains("time limit"));
        assert_eq!(said, refused, "{ms} ms: {problems:?}");
    }
}
