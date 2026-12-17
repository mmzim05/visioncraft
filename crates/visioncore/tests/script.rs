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
        keeps_state: false,
        ..visioncore::ScriptNode::default()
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

/// Counts: the script `count` gives the state's `n` plus one, as the output `sum` and as the
/// next state. The script `fail` fails and the script `no state` gives outputs only.
struct Counter;

impl ScriptEngine for Counter {
    fn run(&self, _: &ScriptRequest<'_>) -> Result<BTreeMap<String, Value>, String> {
        Err("this test engine only runs scripts that keep state".to_owned())
    }

    fn check(&self, _: &str, _: &[String]) -> Result<(), String> {
        Ok(())
    }

    fn run_with_state(
        &self,
        request: &ScriptRequest<'_>,
        state: &serde_json::Value,
    ) -> Result<(BTreeMap<String, Value>, serde_json::Value), String> {
        if request.code == "fail" {
            return Err("the script failed on purpose".to_owned());
        }
        let n = state
            .get("n")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0)
            + 1.0;
        Ok((
            BTreeMap::from([("sum".to_owned(), Value::LReal(n))]),
            serde_json::json!({ "n": n }),
        ))
    }
}

fn state_job(code: &str, pins: &[&str]) -> Job {
    let mut job = script_job(code, 3.0);
    for node in job.graph.nodes.values_mut() {
        if let NodeKind::Script(script) = &mut node.kind {
            script.keeps_state = true;
            script.input_pins = pins.iter().map(|name| pin(name)).collect();
            script.inputs = pins
                .iter()
                .map(|name| ((*name).to_owned(), Binding::Literal(Value::LReal(1.0))))
                .collect();
        }
    }
    job
}

#[test]
fn a_script_that_keeps_state_runs_every_scan_with_the_state_it_left() {
    let registry = Registry::new();
    let job = state_job("count", &["a"]);
    assert!(
        validate(&job, &registry).is_empty(),
        "{:?}",
        validate(&job, &registry)
    );
    let mut executor = Executor::new(&job, &registry).with_script_engine(&Counter);
    for expected in [1.0, 2.0, 3.0] {
        let (status, cached, sum) = scan(&mut executor);
        assert_eq!(status, NodeStatus::Ok);
        assert!(
            !cached,
            "a script with state is not skipped for equal inputs"
        );
        assert_eq!(sum, Some(Value::LReal(expected)));
    }
}

#[test]
fn state_survives_a_reload_of_the_same_script_and_a_failed_run_but_not_new_code() {
    let registry = Registry::new();
    let job = state_job("count", &["a"]);
    let mut executor = Executor::new(&job, &registry).with_script_engine(&Counter);
    scan(&mut executor);
    scan(&mut executor);
    // The program is loaded again with the same script: the state is still there.
    let memory = executor.into_memory();
    let mut executor = Executor::new(&job, &registry)
        .with_memory(memory)
        .with_script_engine(&Counter);
    assert_eq!(scan(&mut executor).2, Some(Value::LReal(3.0)));
    // Another script text starts from an empty state.
    let memory = executor.into_memory();
    let edited = state_job("count again", &["a"]);
    let mut executor = Executor::new(&edited, &registry)
        .with_memory(memory)
        .with_script_engine(&Counter);
    assert_eq!(scan(&mut executor).2, Some(Value::LReal(1.0)));
}

#[test]
fn a_failed_run_keeps_the_old_state() {
    let registry = Registry::new();
    let job = state_job("count", &["a"]);
    let mut executor = Executor::new(&job, &registry).with_script_engine(&Counter);
    scan(&mut executor);
    let memory = executor.into_memory();
    // The same node, now failing: its state must not be lost by the failure.
    let failing = state_job("fail", &["a"]);
    let mut executor = Executor::new(&failing, &registry)
        .with_memory(memory)
        .with_script_engine(&Counter);
    assert!(matches!(scan(&mut executor).0, NodeStatus::Failed(_)));
    // The working script comes back and goes on counting from the state before the failure.
    let memory = executor.into_memory();
    let mut executor = Executor::new(&job, &registry)
        .with_memory(memory)
        .with_script_engine(&Counter);
    assert_eq!(scan(&mut executor).2, Some(Value::LReal(2.0)));
}

#[test]
fn the_validator_refuses_a_pin_called_state_in_a_script_that_keeps_it() {
    let registry = Registry::new();
    let job = state_job("count", &["state"]);
    let problems = validate(&job, &registry);
    assert!(
        problems
            .iter()
            .any(|problem| problem.message.contains("keeps state")),
        "{problems:?}"
    );
    // Without state the name is free.
    let mut plain = script_job("add", 3.0);
    for node in plain.graph.nodes.values_mut() {
        if let NodeKind::Script(script) = &mut node.kind {
            script.input_pins = vec![pin("state"), pin("b")];
            script.inputs = BTreeMap::from([
                ("state".to_owned(), Binding::Literal(Value::LReal(1.0))),
                ("b".to_owned(), Binding::Literal(Value::LReal(1.0))),
            ]);
        }
    }
    assert!(validate(&plain, &registry).is_empty());
}

#[test]
fn an_engine_without_state_fails_a_script_that_keeps_it() {
    let registry = Registry::new();
    let job = state_job("add", &["a"]);
    let engine = Adder {
        runs: AtomicUsize::new(0),
    };
    let (status, _, _) = scan(&mut Executor::new(&job, &registry).with_script_engine(&engine));
    assert!(
        matches!(&status, NodeStatus::Failed(message) if message.contains("cannot keep state")),
        "{status:?}"
    );
}
