//! An agent programs a project through the JSON-RPC messages, as an MCP client would.

use serde_json::{Value, json};
use visioncraft_mcp::{Mode, Server};

fn tools() -> tool_api::Registry {
    let mut tools = tool_api::Registry::new();
    let _ = visiontools::register_all(&mut tools);
    tools
}

fn server(audit: Option<std::path::PathBuf>) -> Server {
    Server::new(tools(), Mode::Edit, "test-token", audit)
}

/// Calls an operation and gives the structured result, or the refusal text.
fn call(server: &mut Server, name: &str, arguments: Value) -> Result<Value, String> {
    let reply = server
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}}))
        .ok_or("no answer")?;
    let result = &reply["result"];
    if result["isError"] == json!(true) {
        return Err(result["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_owned());
    }
    Ok(result["structuredContent"].clone())
}

#[test]
fn the_server_says_what_it_is_and_lists_its_operations() {
    let mut server = server(None);
    let init = server
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}))
        .unwrap_or_default();
    assert_eq!(init["result"]["serverInfo"]["name"], "visioncraft-mcp");
    let list = server
        .handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .unwrap_or_default();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool["name"].as_str())
                .collect()
        })
        .unwrap_or_default();
    for wanted in [
        "add_tool",
        "connect",
        "set_param",
        "sheet_set",
        "validate",
        "undo",
    ] {
        assert!(names.contains(&wanted), "{wanted} missing from {names:?}");
    }
    // A notification has no answer.
    assert!(
        server
            .handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .is_none()
    );
}

#[test]
fn an_agent_builds_a_program_and_a_bad_edit_is_refused_with_a_reason() -> Result<(), String> {
    let mut server = server(None);
    call(&mut server, "new_project", json!({"name": "Agent job"}))?;
    let acquire = call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.acquire"}),
    )?;
    let threshold = call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.threshold"}),
    )?;
    let blob = call(&mut server, "add_tool", json!({"tool_id": "vision.blob"}))?;
    let id = |value: &Value| value["node"].as_str().unwrap_or("").to_owned();
    let (acquire, threshold, blob) = (id(&acquire), id(&threshold), id(&blob));
    call(
        &mut server,
        "connect",
        json!({"from": acquire, "output": "image", "to": threshold, "input": "image"}),
    )?;
    call(
        &mut server,
        "connect",
        json!({"from": threshold, "output": "image", "to": blob, "input": "image"}),
    )?;
    call(
        &mut server,
        "set_param",
        json!({"node": acquire, "param": "device", "value": "cam"}),
    )?;

    // The tools check what they are given.
    let refused = call(
        &mut server,
        "set_param",
        json!({"node": acquire, "param": "nope", "value": 1}),
    );
    assert!(refused.is_err_and(|message| message.contains("no parameter")));
    let refused = call(
        &mut server,
        "connect",
        json!({"from": blob, "output": "count", "to": threshold, "input": "image"}),
    );
    assert!(refused.is_err());
    assert!(
        call(
            &mut server,
            "add_tool",
            json!({"tool_id": "vision.no-such"})
        )
        .is_err()
    );

    // The three tools are in the program with their wires and each has a sheet cell.
    let program = call(&mut server, "get_program", json!({}))?;
    assert_eq!(program["nodes"].as_array().map(Vec::len), Some(3));
    assert!(
        program["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.iter().all(|node| node["cell"].is_string()))
    );
    let valid = call(&mut server, "validate", json!({}))?;
    assert_eq!(valid["valid"], json!(true), "{valid}");
    Ok(())
}

#[test]
fn a_formula_typed_by_the_agent_is_in_the_sheet_and_undo_takes_a_change_back() -> Result<(), String>
{
    let mut server = server(None);
    call(&mut server, "new_project", json!({"name": "Sheet job"}))?;
    call(
        &mut server,
        "sheet_set",
        json!({"cell": "A1", "text": "10"}),
    )?;
    call(
        &mut server,
        "sheet_set",
        json!({"cell": "A2", "text": "20"}),
    )?;
    call(
        &mut server,
        "sheet_set",
        json!({"cell": "A3", "text": "=A1-A2"}),
    )?;
    let sheet = call(&mut server, "sheet_get", json!({}))?;
    let cells = sheet["cells"].as_array().cloned().unwrap_or_default();
    let shown = |name: &str| {
        cells
            .iter()
            .find(|cell| cell["cell"] == name)
            .map(|cell| cell["typed"].clone())
    };
    assert_eq!(shown("A1"), Some(json!("10")));
    assert_eq!(shown("A3"), Some(json!("=A1-A2")));
    // The formula is a node of the program.
    let program = call(&mut server, "get_program", json!({}))?;
    assert_eq!(program["nodes"].as_array().map(Vec::len), Some(1));
    // Undo takes the last change (the formula) back, in one step.
    call(&mut server, "undo", json!({}))?;
    let program = call(&mut server, "get_program", json!({}))?;
    assert_eq!(program["nodes"].as_array().map(Vec::len), Some(0));
    assert!(
        call(
            &mut server,
            "sheet_set",
            json!({"cell": "not a cell", "text": "1"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn every_call_is_in_the_audit_log_with_the_token_name_and_the_project_saves_and_opens()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("visioncraft-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let audit = dir.join("audit.jsonl");
    let _ = std::fs::remove_file(&audit);
    let mut server = server(Some(audit.clone()));
    call(&mut server, "new_project", json!({"name": "Saved"}))?;
    call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.acquire"}),
    )?;
    let _ = call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.no-such"}),
    );
    call(
        &mut server,
        "save_project",
        json!({"folder": dir.join("job").display().to_string()}),
    )?;
    let lines: Vec<Value> = std::fs::read_to_string(&audit)?
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|line| line["token"] == "test-token"));
    assert_eq!(lines[2]["ok"], json!(false));
    assert_eq!(lines[1]["operation"], "add_tool");
    let mut again = server_for_open();
    again
        .open(&dir.join("job"))
        .map_err(|error| error.to_string())?;
    let program = call(&mut again, "get_program", json!({}))?;
    assert_eq!(program["nodes"].as_array().map(Vec::len), Some(1));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

fn server_for_open() -> Server {
    server(None)
}

/// The raw reply to a call, for an answer that is not JSON data (an image).
fn raw(server: &mut Server, name: &str, arguments: Value) -> Value {
    server
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}}))
        .map(|reply| reply["result"].clone())
        .unwrap_or_default()
}

#[test]
fn an_agent_runs_its_program_on_test_pictures_and_reads_the_results_and_the_image()
-> Result<(), Box<dyn std::error::Error>> {
    let pictures = std::env::temp_dir().join(format!("mcp-run-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&pictures)?;
    let mut picture = image::GrayImage::from_pixel(40, 30, image::Luma([20]));
    for dy in 0..6 {
        for dx in 0..6 {
            picture.put_pixel(5 + dx, 5 + dy, image::Luma([220]));
        }
    }
    picture.save(pictures.join("a.png"))?;

    let mut server = server(None);
    call(&mut server, "new_project", json!({"name": "Run"}))?;
    let id = |value: Value| value["node"].as_str().unwrap_or("").to_owned();
    let acquire = id(call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.acquire"}),
    )?);
    let threshold = id(call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.threshold"}),
    )?);
    let blob = id(call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.blob"}),
    )?);
    call(
        &mut server,
        "set_param",
        json!({"node": acquire, "param": "device", "value": "cam"}),
    )?;
    call(
        &mut server,
        "connect",
        json!({"from": acquire, "output": "image", "to": threshold, "input": "image"}),
    )?;
    call(
        &mut server,
        "connect",
        json!({"from": threshold, "output": "image", "to": blob, "input": "image"}),
    )?;

    // Nothing to read before a run, and a run needs the pictures the first time.
    assert!(call(&mut server, "last_image", json!({})).is_err());
    assert!(call(&mut server, "run_once", json!({})).is_err());
    let missing = call(
        &mut server,
        "run_once",
        json!({"pictures": "/no/such/folder"}),
    );
    assert!(missing.is_err_and(|message| message.contains("not a folder")));

    let report = call(
        &mut server,
        "run_once",
        json!({"pictures": pictures.display().to_string()}),
    )?;
    assert_eq!(report["failed_nodes"], json!(0), "{report}");
    let nodes = report["nodes"].as_array().ok_or("nodes")?;
    let blob_node = nodes
        .iter()
        .find(|node| node["name"] == "Blob")
        .ok_or("no Blob node in the report")?;
    assert_eq!(blob_node["outputs"]["count"], json!("1"), "{report}");

    // A second run reuses the runtime; a change of the program is deployed again.
    call(
        &mut server,
        "set_param",
        json!({"node": threshold, "param": "level", "value": 250}),
    )?;
    let again = call(&mut server, "run_once", json!({}))?;
    let blob_node = again["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|node| node["name"] == "Blob"))
        .ok_or("no Blob node")?;
    assert_eq!(blob_node["outputs"]["count"], json!("0"), "{again}");

    // The image comes back as an MCP image: a PNG of the size of the picture.
    let answer = raw(&mut server, "last_image", json!({}));
    assert_eq!(answer["isError"], json!(false), "{answer}");
    assert_eq!(answer["content"][0]["type"], "image");
    assert_eq!(answer["content"][0]["mimeType"], "image/png");
    let encoded = answer["content"][0]["data"].as_str().ok_or("data")?;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded)?;
    let decoded = image::load_from_memory(&bytes)?;
    assert_eq!((decoded.width(), decoded.height()), (40, 30));
    std::fs::remove_dir_all(&pictures)?;
    Ok(())
}

#[test]
fn a_read_only_token_cannot_change_anything_and_diff_shows_a_changeset()
-> Result<(), Box<dyn std::error::Error>> {
    let mut reader = Server::new(tools(), Mode::Read, "viewer", None);
    assert!(call(&mut reader, "get_program", json!({})).is_ok());
    let refused = call(
        &mut reader,
        "add_tool",
        json!({"tool_id": "vision.acquire"}),
    );
    assert!(refused.is_err_and(|message| message.contains("viewer") && message.contains("Edit")));

    let mut server = server(None);
    let clean = call(&mut server, "diff", json!({}))?;
    assert_eq!(clean["unchanged"], json!(true));
    let node = call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.threshold"}),
    )?["node"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let diff = call(&mut server, "diff", json!({}))?;
    assert_eq!(diff["unchanged"], json!(false));
    assert_eq!(diff["added"][0]["id"], json!(node));
    call(
        &mut server,
        "set_param",
        json!({"node": node, "param": "level", "value": 9}),
    )?;
    let folder = std::env::temp_dir().join(format!("mcp-diff-{}", std::process::id()));
    call(
        &mut server,
        "save_project",
        json!({"folder": folder.display().to_string()}),
    )?;
    assert_eq!(
        call(&mut server, "diff", json!({}))?["unchanged"],
        json!(true)
    );
    call(
        &mut server,
        "set_param",
        json!({"node": node, "param": "level", "value": 10}),
    )?;
    let diff = call(&mut server, "diff", json!({}))?;
    assert_eq!(diff["changed"][0]["id"], json!(node));
    assert_eq!(diff["added"], json!([]));
    call(&mut server, "remove_node", json!({"node": node}))?;
    assert_eq!(
        call(&mut server, "diff", json!({}))?["removed"][0]["id"],
        json!(node)
    );

    // Writing a tag needs the highest mode, and a tag that does not exist is named in the error.
    let refused = call(
        &mut server,
        "set_tag",
        json!({"tag": "x", "value": {"Bool": true}}),
    );
    assert!(refused.is_err_and(|message| message.contains("Auto")));
    let mut auto = Server::new(tools(), Mode::Auto, "robot", None);
    let missing = call(
        &mut auto,
        "set_tag",
        json!({"tag": "x", "value": {"Bool": true}}),
    );
    assert!(missing.is_err_and(|message| message.contains("no tag named 'x'")));
    std::fs::remove_dir_all(&folder).ok();
    Ok(())
}

#[test]
fn an_auto_token_writes_a_tag_of_the_running_program_and_the_next_scan_shows_it()
-> Result<(), Box<dyn std::error::Error>> {
    let base = std::env::temp_dir().join(format!("mcp-tag-{}", std::process::id()));
    let (project_folder, pictures) = (base.join("project"), base.join("pictures"));
    std::fs::create_dir_all(&pictures)?;
    image::GrayImage::from_pixel(8, 8, image::Luma([0])).save(pictures.join("a.png"))?;
    let mut project = studio_core::Project::new(tools());
    project.add_tag("Gain", tool_api::PortType::LReal);
    project.save(&project_folder, &std::collections::BTreeMap::new())?;

    let mut auto = Server::new(tools(), Mode::Auto, "robot", None);
    call(
        &mut auto,
        "open_project",
        json!({"folder": project_folder.display().to_string()}),
    )?;
    // Nothing runs yet, so there is nothing to write to.
    let early = call(
        &mut auto,
        "set_tag",
        json!({"tag": "Gain", "value": {"LReal": 2.5}}),
    );
    assert!(early.is_err_and(|message| message.contains("run_once first")));
    call(
        &mut auto,
        "run_once",
        json!({"pictures": pictures.display().to_string()}),
    )?;
    call(
        &mut auto,
        "set_tag",
        json!({"tag": "Gain", "value": {"LReal": 2.5}}),
    )?;
    let report = call(&mut auto, "run_once", json!({}))?;
    assert_eq!(report["tags"]["Gain"], json!("2.500000"), "{report}");
    // A value of the wrong shape is refused.
    let wrong = call(
        &mut auto,
        "set_tag",
        json!({"tag": "Gain", "value": {"Nonsense": 1}}),
    );
    assert!(wrong.is_err_and(|message| message.contains("not a value")));
    std::fs::remove_dir_all(&base)?;
    Ok(())
}

#[test]
fn in_manual_mode_every_change_waits_for_a_person_and_reads_do_not()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{Arc, Mutex};
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&asked);
    // The person says yes to adding tools and no to everything else.
    let mut server = Server::new(tools(), Mode::Manual, "agent", None).with_approver(Box::new(
        move |name, _| {
            if let Ok(mut list) = seen.lock() {
                list.push(name.to_owned());
            }
            name == "add_tool"
        },
    ));
    assert!(call(&mut server, "get_program", json!({})).is_ok());
    assert!(
        asked.lock().map_err(|e| e.to_string())?.is_empty(),
        "a read asked"
    );
    let added = call(
        &mut server,
        "add_tool",
        json!({"tool_id": "vision.threshold"}),
    )?;
    let node = added["node"].as_str().unwrap_or("").to_owned();
    let refused = call(&mut server, "remove_node", json!({"node": node}));
    assert!(refused.is_err_and(|message| message.contains("did not allow 'remove_node'")));
    // The refused change did not happen.
    assert_eq!(
        call(&mut server, "get_program", json!({}))?["nodes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        *asked.lock().map_err(|e| e.to_string())?,
        ["add_tool", "remove_node"]
    );
    // Without anyone to ask, nothing changes.
    let mut alone = Server::new(tools(), Mode::Manual, "agent", None);
    assert!(
        call(
            &mut alone,
            "add_tool",
            json!({"tool_id": "vision.threshold"})
        )
        .is_err()
    );
    Ok(())
}
