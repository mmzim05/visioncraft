//! The Monty engine: what a script can do with vision values, and what stops it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use scripting::MontyEngine;
use tool_api::{Blob, IntKind, Point, PortType, Rect, Value};
use visioncore::{Pin, ScriptEngine, ScriptRequest};

fn pin(name: &str, port_type: PortType) -> Pin {
    Pin {
        name: name.to_owned(),
        port_type,
    }
}

fn run(
    engine: &MontyEngine,
    code: &str,
    inputs: &[(&str, Value)],
    outputs: &[Pin],
) -> Result<BTreeMap<String, Value>, String> {
    let inputs: BTreeMap<String, Value> = inputs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    engine.run(&ScriptRequest {
        code,
        inputs: &inputs,
        outputs,
        time_limit: None,
    })
}

fn blob(area: f64, x: f64, y: f64) -> Value {
    Value::Blob(Blob {
        area,
        center: Point::new(x, y),
        bounding_box: Rect {
            center: Point::new(x, y),
            width: 10.0,
            height: 10.0,
            angle_deg: 0.0,
        },
        perimeter: 40.0,
    })
}

#[test]
fn numbers_in_and_out_with_the_type_of_the_pin() -> Result<(), String> {
    let engine = MontyEngine::new();
    let outputs = [
        pin("sum", PortType::LReal),
        pin("whole", PortType::Integer(IntKind::DInt)),
    ];
    let found = run(
        &engine,
        "{'sum': a + b, 'whole': 7}",
        &[("a", Value::LReal(1.5)), ("b", Value::Real(2.0))],
        &outputs,
    )?;
    assert_eq!(found["sum"], Value::LReal(3.5));
    assert_eq!(
        found["whole"],
        Value::integer(IntKind::DInt, 7).map_err(|e| e.to_string())?
    );
    // An integer from a script fits a float pin, but a float does not fit an integer pin.
    let found = run(&engine, "{'sum': 2, 'whole': 3}", &[], &outputs)?;
    assert_eq!(found["sum"], Value::LReal(2.0));
    assert!(
        run(&engine, "{'sum': 2, 'whole': 3.5}", &[], &outputs)
            .is_err_and(|error| error.contains("not an int"))
    );
    // Out of range for the type of the pin.
    let small = [pin("n", PortType::Integer(IntKind::SInt))];
    assert!(run(&engine, "{'n': 300}", &[], &small).is_err());
    // A flag is not a number, and a number is not a flag.
    assert!(run(&engine, "{'n': True}", &[], &small).is_err_and(|error| error.contains("flag")));
    assert!(
        run(&engine, "{'ok': 1}", &[], &[pin("ok", PortType::Bool)])
            .is_err_and(|error| error.contains("not a bool"))
    );
    Ok(())
}

#[test]
fn a_script_reads_a_list_of_blobs_and_gives_back_a_list_and_a_point() -> Result<(), String> {
    let engine = MontyEngine::new();
    let blobs = Value::list(
        PortType::Blob,
        vec![
            blob(100.0, 10.0, 20.0),
            blob(300.0, 50.0, 60.0),
            blob(40.0, 5.0, 5.0),
        ],
    );
    let outputs = [
        pin("areas", PortType::List(Box::new(PortType::LReal))),
        pin("biggest", PortType::Point),
        pin("count", PortType::Integer(IntKind::DInt)),
    ];
    let found = run(
        &engine,
        "big = [b for b in blobs if b['area'] > 50]\n\
         top = max(big, key=lambda b: b['area'])\n\
         {'areas': sorted([b['area'] for b in big]), 'biggest': top['center'], 'count': len(big)}",
        &[("blobs", blobs)],
        &outputs,
    )?;
    assert_eq!(
        found["areas"],
        Value::list(
            PortType::LReal,
            vec![Value::LReal(100.0), Value::LReal(300.0)]
        )
    );
    assert_eq!(found["biggest"], Value::Point(Point::new(50.0, 60.0)));
    assert_eq!(
        found["count"],
        Value::integer(IntKind::DInt, 2).map_err(|e| e.to_string())?
    );
    // A point may also be a list of two numbers.
    let found = run(&engine, "{'p': [3, 4]}", &[], &[pin("p", PortType::Point)])?;
    assert_eq!(found["p"], Value::Point(Point::new(3.0, 4.0)));
    Ok(())
}

#[test]
fn text_and_records_work_and_the_script_can_format_strings() -> Result<(), String> {
    let engine = MontyEngine::new();
    let record = PortType::Record(BTreeMap::from([
        ("name".to_owned(), PortType::Text),
        ("count".to_owned(), PortType::Integer(IntKind::DInt)),
    ]));
    let found = run(
        &engine,
        "{'line': f'{name}: {n:03d}', 'rec': {'name': name, 'count': n}}",
        &[
            ("name", Value::Text("lot".to_owned())),
            (
                "n",
                Value::integer(IntKind::DInt, 7).map_err(|e| e.to_string())?,
            ),
        ],
        &[pin("line", PortType::Text), pin("rec", record)],
    )?;
    assert_eq!(found["line"], Value::Text("lot: 007".to_owned()));
    assert!(matches!(found["rec"], Value::Record(_)));
    Ok(())
}

#[test]
fn mistakes_come_back_as_sentences_and_never_stop_the_host() {
    let engine = MontyEngine::new();
    let one = [pin("x", PortType::LReal)];
    let said = |code: &str, text: &str| {
        let error = run(&engine, code, &[], &one).err().unwrap_or_default();
        assert!(
            error.contains(text),
            "{code:?} gave '{error}', wanted '{text}'"
        );
    };
    said("{'x': ", "does not compile");
    said("{'x': 1 / 0}", "ZeroDivisionError");
    said("{'x': missing_name}", "missing_name");
    said("42", "must end with a dictionary");
    said("{'y': 1.0}", "no value for the output pin 'x'");
    said(
        "import os\nos.listdir('/')\n{'x': 1.0}",
        "NotImplementedError",
    );
    said("import socket\n{'x': 1.0}", "socket");
    said("{'x': open('/etc/passwd').read()}", "open");
    said(
        "def f(n):\n    return f(n + 1)\nf(0)\n{'x': 1.0}",
        "Recursion",
    );
}

#[test]
fn a_script_that_never_ends_is_stopped_at_the_time_limit() {
    let engine = MontyEngine::with_time_limit(Duration::from_millis(30));
    let started = Instant::now();
    let error = run(
        &engine,
        "while True:\n    pass",
        &[],
        &[pin("x", PortType::LReal)],
    )
    .err()
    .unwrap_or_default();
    assert!(error.contains("longer than 30 ms"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2));
    // The engine still works afterwards.
    assert!(run(&engine, "{'x': 1.0}", &[], &[pin("x", PortType::LReal)]).is_ok());
}

#[test]
fn check_compiles_without_running_and_values_a_script_cannot_see_are_refused() {
    let engine = MontyEngine::new();
    assert!(engine.check("{'x': a}", &["a".to_owned()]).is_ok());
    assert!(engine.check("{'x': ", &[]).is_err());
    // A pin of an image type has no form in a script.
    let image = tool_api::Image::from_u8(1, 1, tool_api::Layout::Mono, vec![0]).map(Value::Image);
    let result = image.map_err(|e| e.to_string()).and_then(|image| {
        run(
            &engine,
            "{'x': 1.0}",
            &[("picture", image)],
            &[pin("x", PortType::LReal)],
        )
    });
    assert!(result.is_err_and(|error| error.contains("no form in a script")));
}

#[test]
fn a_time_limit_in_the_request_replaces_the_limit_of_the_engine() {
    let engine = MontyEngine::with_time_limit(Duration::from_secs(10));
    let inputs = BTreeMap::new();
    let started = Instant::now();
    let error = engine
        .run(&ScriptRequest {
            code: "while True:\n    pass",
            inputs: &inputs,
            outputs: &[pin("x", PortType::LReal)],
            time_limit: Some(Duration::from_millis(30)),
        })
        .err()
        .unwrap_or_default();
    assert!(error.contains("longer than 30 ms"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// One run of a script that keeps state, from the state given.
fn run_kept(
    engine: &MontyEngine,
    code: &str,
    inputs: &[(&str, Value)],
    state: &serde_json::Value,
) -> Result<(BTreeMap<String, Value>, serde_json::Value), String> {
    let inputs: BTreeMap<String, Value> = inputs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    engine.run_with_state(
        &ScriptRequest {
            code,
            inputs: &inputs,
            outputs: &[pin("count", PortType::Integer(IntKind::DInt))],
            time_limit: None,
        },
        state,
    )
}

const COUNTER: &str = "n = state.get('n', 0) + 1\n{'count': n, 'state': {'n': n}}";

#[test]
fn state_starts_empty_and_comes_back_in_the_next_run() -> Result<(), String> {
    let engine = MontyEngine::new();
    let (first, state) = run_kept(&engine, COUNTER, &[], &serde_json::json!({}))?;
    assert_eq!(
        first.get("count"),
        Some(&Value::integer(IntKind::DInt, 1).map_err(|e| e.to_string())?)
    );
    assert_eq!(state, serde_json::json!({"n": 1}));
    let (second, state) = run_kept(&engine, COUNTER, &[], &state)?;
    assert_eq!(
        second.get("count"),
        Some(&Value::integer(IntKind::DInt, 2).map_err(|e| e.to_string())?)
    );
    assert_eq!(state, serde_json::json!({"n": 2}));
    Ok(())
}

#[test]
fn state_holds_plain_data_of_any_shape() -> Result<(), String> {
    let engine = MontyEngine::new();
    let code = "{'count': 0, 'state': {'seen': [1, 2.5, 'x', None, True], 'by': {'a': (1, 2)}}}";
    let (_, state) = run_kept(&engine, code, &[], &serde_json::json!({}))?;
    assert_eq!(
        state,
        serde_json::json!({"seen": [1, 2.5, "x", null, true], "by": {"a": [1, 2]}})
    );
    // And it reads back into the next run unchanged.
    let echo = "{'count': len(state['seen']), 'state': state}";
    let (outputs, again) = run_kept(&engine, echo, &[], &state)?;
    assert_eq!(
        outputs.get("count"),
        Some(&Value::integer(IntKind::DInt, 5).map_err(|e| e.to_string())?)
    );
    assert_eq!(again, state);
    Ok(())
}

#[test]
fn state_that_is_missing_or_not_plain_data_is_refused() {
    let engine = MontyEngine::new();
    let empty = serde_json::json!({});
    let missing = run_kept(&engine, "{'count': 1}", &[], &empty)
        .err()
        .unwrap_or_default();
    assert!(missing.contains("'state' entry"), "{missing}");
    let a_set = run_kept(&engine, "{'count': 1, 'state': {1, 2}}", &[], &empty)
        .err()
        .unwrap_or_default();
    assert!(a_set.contains("state can only hold"), "{a_set}");
    let number_keys = run_kept(&engine, "{'count': 1, 'state': {1: 2}}", &[], &empty)
        .err()
        .unwrap_or_default();
    assert!(
        number_keys.contains("key that is not text"),
        "{number_keys}"
    );
    let too_big = run_kept(
        &engine,
        "{'count': 1, 'state': {'x': 'a' * 70000}}",
        &[],
        &empty,
    )
    .err()
    .unwrap_or_default();
    assert!(too_big.contains("more than the 65536"), "{too_big}");
}

#[test]
fn a_script_without_state_does_not_see_state() {
    let engine = MontyEngine::new();
    let error = run(&engine, "{'x': state}", &[], &[pin("x", PortType::LReal)])
        .err()
        .unwrap_or_default();
    assert!(error.contains("state"), "{error}");
}
