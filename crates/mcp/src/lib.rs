//! The MCP server: an agent programs a VisionCraft project through typed operations.
//!
//! The messages are JSON-RPC 2.0 as the Model Context Protocol uses them (`initialize`,
//! `tools/list`, `tools/call`). The operations are the same ones the studio has (add a tool,
//! connect ports, set a parameter, type into the sheet), checked against the tool descriptors, so
//! an invalid edit is refused with a message and nothing is written as text. Every call is written
//! to an audit log with the name of the token, and each call that changes the project can be undone
//! as one changeset.
//!
//! This is the headless server. Its modes are Edit and Auto: Manual, where the studio asks the user
//! before each change, needs the studio. Deploying, activating and writing tags are not operations
//! here, so Edit and Auto allow the same things for now.

mod run;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use studio_core::Project;
use studio_core::files::FileError;
use tool_api::{ParamKind, ParamValue, Registry};
use visioncore::{CellPos, Job, NodeId, NodePosition, Sheet};

/// Serves one connection: reads one JSON-RPC message a line from `input` and writes the answers
/// to `output`, until the input ends or the output fails.
pub fn serve<R: std::io::BufRead, W: std::io::Write>(server: &mut Server, input: R, mut output: W) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => server.handle(&request),
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": {"code": -32700, "message": format!("not JSON: {error}")}
            })),
        };
        if let Some(reply) = reply
            && (writeln!(output, "{reply}").is_err() || output.flush().is_err())
        {
            break;
        }
    }
}

/// How much the agent may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The agent only reads: the program, the sheet, the last image and the diff.
    Read,
    /// Every call that changes something is shown to a person first (see
    /// [`Server::with_approver`]) and runs only when they approve. Reads need no approval.
    Manual,
    /// The agent edits the project freely.
    Edit,
    /// The agent also writes tag values of the program it runs.
    Auto,
}

/// A person's answer to "may the agent do this?": the operation name and its arguments.
pub type Approver = Box<dyn FnMut(&str, &Value) -> bool + Send>;

/// What undo gives back.
struct Snapshot {
    job: Job,
    sheet: Sheet,
    positions: BTreeMap<NodeId, NodePosition>,
}

/// The server: a project, who is using it, and where the audit log goes.
pub struct Server {
    project: Project,
    folder: Option<PathBuf>,
    positions: BTreeMap<NodeId, NodePosition>,
    mode: Mode,
    token: String,
    audit: Option<PathBuf>,
    undo: Vec<Snapshot>,
    /// Asked before a change in [`Mode::Manual`]: the operation and its arguments.
    approver: Option<Approver>,
    /// The program as it was when it was opened, created or saved: what `diff` compares with.
    baseline: Job,
    /// The runtime of this machine, opened by the first `run_once`.
    local: Option<run::Local>,
    /// Where a runtime keeps its files.
    data_dir: PathBuf,
}

/// What an operation says back: JSON, or the reason it was refused.
type Outcome = Result<Value, String>;

fn text(arguments: &Value, name: &str) -> Result<String, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("the argument '{name}' (text) is missing"))
}

fn node(arguments: &Value, name: &str) -> Result<NodeId, String> {
    text(arguments, name)?
        .parse::<NodeId>()
        .map_err(|_| format!("'{name}' is not a node id"))
}

fn cell(arguments: &Value, name: &str) -> Result<CellPos, String> {
    let name = text(arguments, name)?;
    CellPos::parse(&name).ok_or_else(|| format!("'{name}' is not a cell such as B3"))
}

/// A parameter value as an agent writes it (a number, a flag, text, `{"x":1,"y":2}` for a point),
/// turned into what the parameter's kind takes.
fn param_value(kind: &ParamKind, value: &Value) -> Result<ParamValue, String> {
    let wrong = || format!("{value} does not fit this parameter ({kind:?})");
    match kind {
        ParamKind::Number { .. } => value.as_f64().map(ParamValue::Number).ok_or_else(wrong),
        ParamKind::Integer { .. } => value.as_i64().map(ParamValue::Integer).ok_or_else(wrong),
        ParamKind::Bool => value.as_bool().map(ParamValue::Bool).ok_or_else(wrong),
        ParamKind::Text => value
            .as_str()
            .map(|text| ParamValue::Text(text.to_owned()))
            .ok_or_else(wrong),
        ParamKind::Choice { .. } => value
            .as_str()
            .map(|text| ParamValue::Choice(text.to_owned()))
            .ok_or_else(wrong),
        ParamKind::Point => {
            let (x, y) = (value.get("x"), value.get("y"));
            match (x.and_then(Value::as_f64), y.and_then(Value::as_f64)) {
                (Some(x), Some(y)) => Ok(ParamValue::Point(tool_api::Point::new(x, y))),
                _ => Err(wrong()),
            }
        }
        _ => serde_json::from_value(value.clone()).map_err(|_| wrong()),
    }
}

impl Server {
    /// A server with an empty project. `audit` is the file every call is appended to.
    #[must_use]
    pub fn new(tools: Registry, mode: Mode, token: &str, audit: Option<PathBuf>) -> Self {
        let project = Project::new(tools);
        Self {
            baseline: project.job.clone(),
            approver: None,
            project,
            folder: None,
            positions: BTreeMap::new(),
            mode,
            token: token.to_owned(),
            audit,
            undo: Vec::new(),
            local: None,
            data_dir: std::env::temp_dir().join(format!("visioncraft-mcp-{}", std::process::id())),
        }
    }

    /// Sets who is asked in [`Mode::Manual`]. Without one, Manual refuses every change.
    #[must_use]
    pub fn with_approver(mut self, approver: Approver) -> Self {
        self.approver = Some(approver);
        self
    }

    /// The mode the server runs in.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Opens a project folder.
    ///
    /// # Errors
    ///
    /// The folder has no valid program.
    pub fn open(&mut self, folder: &Path) -> Result<(), FileError> {
        let (project, positions) = Project::open(folder, self.project.tools.clone())?;
        self.project = project;
        self.positions = positions;
        self.folder = Some(folder.to_owned());
        self.baseline = self.project.job.clone();
        self.undo.clear();
        Ok(())
    }

    /// Answers one JSON-RPC message. `None` for a notification, which has no answer.
    pub fn handle(&mut self, request: &Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2024-11-05"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "visioncraft-mcp", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Program a VisionCraft project: list_tools, new_project or \
                    open_project, add_tool, connect, set_param, sheet_set, validate, save_project."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": operations()})),
            "tools/call" => Ok(self.call(&params)),
            _ if method.starts_with("notifications/") || id.is_none() => return None,
            _ => Err((-32601, format!("no method '{method}'"))),
        };
        let id = id?;
        Some(match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        })
    }

    /// A `tools/call`: runs the operation, writes the audit line, and says the outcome as MCP does.
    fn call(&mut self, params: &Value) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let outcome = self.operate(name, &arguments);
        self.write_audit(name, &arguments, &outcome);
        match outcome {
            Ok(value) if value.get("mimeType").is_some() && value.get("data").is_some() => json!({
                "content": [{"type": "image", "data": value["data"], "mimeType": value["mimeType"]}],
                "isError": false
            }),
            Ok(value) => json!({
                "content": [{"type": "text", "text": value.to_string()}],
                "structuredContent": value,
                "isError": false
            }),
            Err(message) => json!({
                "content": [{"type": "text", "text": message}],
                "isError": true
            }),
        }
    }

    fn write_audit(&self, operation: &str, arguments: &Value, outcome: &Outcome) {
        let Some(path) = &self.audit else { return };
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let line = json!({
            "unix_time": time,
            "token": self.token,
            "mode": format!("{:?}", self.mode),
            "operation": operation,
            "arguments": arguments,
            "ok": outcome.is_ok(),
            "message": outcome.as_ref().err(),
        });
        // A log that cannot be written must not stop the agent's work, but it must not be silent
        // either: the message goes to the error output.
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| {
                use std::io::Write;
                writeln!(file, "{line}")
            });
        if let Err(error) = written {
            eprintln!("cannot write the audit log {}: {error}", path.display());
        }
    }

    fn snapshot(&mut self) {
        self.undo.push(Snapshot {
            job: self.project.job.clone(),
            sheet: self.project.sheet.clone(),
            positions: self.positions.clone(),
        });
    }

    /// Gives the sheet and the layout what a change left out: a cell for every node, formula
    /// nodes for every formula, a place on the canvas for every node.
    fn settle(&mut self) {
        self.project.sheet_place_missing();
        self.project.sync_formulas();
        let top: Vec<NodeId> = self.project.job.graph.nodes.keys().copied().collect();
        for (index, id) in top.into_iter().enumerate() {
            self.positions.entry(id).or_insert(NodePosition {
                x: 20.0 + 150.0 * (index % 6) as f32,
                y: 60.0 + 120.0 * (index / 6) as f32,
            });
        }
    }

    /// Whether an operation only reads.
    fn is_read(name: &str) -> bool {
        [
            "list_tools",
            "get_program",
            "validate",
            "sheet_get",
            "last_image",
            "diff",
        ]
        .contains(&name)
    }

    /// Whether this server's mode allows the operation. A read-only token changes nothing, and
    /// only the highest mode writes tag values.
    fn allowed(&self, name: &str) -> Result<(), String> {
        let needs = if Self::is_read(name) {
            Mode::Read
        } else if name == "set_tag" {
            Mode::Auto
        } else {
            Mode::Edit
        };
        let rank = |mode: Mode| match mode {
            Mode::Read => 0,
            Mode::Manual | Mode::Edit => 1,
            Mode::Auto => 2,
        };
        if rank(self.mode) >= rank(needs) {
            Ok(())
        } else {
            Err(format!(
                "the token '{}' may not do '{name}': it needs the {needs:?} mode and has {:?}",
                self.token, self.mode
            ))
        }
    }

    fn operate(&mut self, name: &str, arguments: &Value) -> Outcome {
        self.allowed(name)?;
        if self.mode == Mode::Manual && !Self::is_read(name) {
            let approved = self
                .approver
                .as_mut()
                .is_some_and(|ask| ask(name, arguments));
            if !approved {
                return Err(format!(
                    "the person using this project did not allow '{name}'"
                ));
            }
        }
        match name {
            "diff" => Ok(self.diff()),
            "set_tag" => self.set_tag(arguments),
            "list_tools" => Ok(self.list_tools()),
            "get_program" => Ok(self.program()),
            "validate" => Ok(self.validate()),
            "run_once" => self.run_once(arguments),
            "last_image" => self.last_image(),
            "sheet_get" => Ok(self.sheet_get()),
            "new_project" => {
                let title = text(arguments, "name")?;
                self.undo.clear();
                self.project = Project::new(self.project.tools.clone());
                self.project.job.name = title;
                self.positions.clear();
                self.folder = None;
                self.baseline = self.project.job.clone();
                Ok(json!({"ok": true}))
            }
            "open_project" => {
                let folder = PathBuf::from(text(arguments, "folder")?);
                self.open(&folder).map_err(|error| error.to_string())?;
                Ok(self.program())
            }
            "save_project" => {
                let folder = match arguments.get("folder").and_then(Value::as_str) {
                    Some(folder) => PathBuf::from(folder),
                    None => self
                        .folder
                        .clone()
                        .ok_or("the project has no folder yet: give 'folder'")?,
                };
                self.project
                    .save(&folder, &self.positions)
                    .map_err(|error| error.to_string())?;
                self.folder = Some(folder.clone());
                self.baseline = self.project.job.clone();
                Ok(json!({"saved_to": folder.display().to_string()}))
            }
            "undo" => {
                let before = self.undo.pop().ok_or("nothing to undo")?;
                self.project.job = before.job;
                self.project.sheet = before.sheet;
                self.positions = before.positions;
                Ok(json!({"ok": true, "changes_left_to_undo": self.undo.len()}))
            }
            _ => self.change(name, arguments),
        }
    }

    /// The operations that change the project: each is one changeset, so undo takes it back whole.
    fn change(&mut self, name: &str, arguments: &Value) -> Outcome {
        self.snapshot();
        let outcome = self.edit(name, arguments);
        if outcome.is_err() {
            // A refused edit leaves nothing behind.
            self.undo.pop();
            return outcome;
        }
        self.settle();
        outcome
    }

    fn edit(&mut self, name: &str, arguments: &Value) -> Outcome {
        match name {
            "add_tool" => {
                let tool = text(arguments, "tool_id")?;
                let id = self
                    .project
                    .add_tool(&tool)
                    .map_err(|error| error.to_string())?;
                Ok(json!({"node": id.to_string()}))
            }
            "remove_node" => {
                let id = node(arguments, "node")?;
                if !self.project.graph().nodes.contains_key(&id) {
                    return Err("that node does not exist".to_owned());
                }
                self.project.remove_node(id);
                Ok(json!({"ok": true}))
            }
            "connect" => {
                let (from, to) = (node(arguments, "from")?, node(arguments, "to")?);
                self.project
                    .connect(
                        from,
                        &text(arguments, "output")?,
                        to,
                        &text(arguments, "input")?,
                    )
                    .map_err(|error| error.to_string())?;
                Ok(json!({"ok": true}))
            }
            "disconnect" => {
                self.project
                    .disconnect(node(arguments, "to")?, &text(arguments, "input")?);
                Ok(json!({"ok": true}))
            }
            "set_param" => {
                let id = node(arguments, "node")?;
                let param = text(arguments, "param")?;
                let value = arguments
                    .get("value")
                    .ok_or("the argument 'value' is missing")?;
                let found = self
                    .project
                    .graph()
                    .nodes
                    .get(&id)
                    .ok_or("that node does not exist")?;
                let spec = self
                    .project
                    .descriptor_of(found)
                    .and_then(|descriptor| descriptor.params.iter().find(|spec| spec.name == param))
                    .ok_or_else(|| format!("the tool has no parameter '{param}'"))?
                    .clone();
                let value = param_value(&spec.kind, value)?;
                spec.check(&value).map_err(|error| error.to_string())?;
                self.project.set_param(id, &param, value);
                Ok(json!({"ok": true}))
            }
            "sheet_set" => {
                let at = cell(arguments, "cell")?;
                self.project
                    .sheet_set_text(at, &text(arguments, "text")?)
                    .map_err(|error| error.to_string())?;
                Ok(json!({"ok": true}))
            }
            other => Err(format!("no operation '{other}'")),
        }
    }

    /// Runs one scan of the project. `pictures` is the folder the camera `cam` reads; it is needed
    /// the first time and again to change it.
    fn run_once(&mut self, arguments: &Value) -> Outcome {
        let wanted = arguments.get("pictures").and_then(Value::as_str);
        let reopen = match (&self.local, wanted) {
            (None, None) => {
                return Err(
                    "the argument 'pictures' (a folder of test pictures) is missing".into(),
                );
            }
            (Some(local), Some(folder)) => local.pictures() != Path::new(folder),
            (None, Some(_)) => true,
            (Some(_), None) => false,
        };
        if reopen && let Some(folder) = wanted {
            if !Path::new(folder).is_dir() {
                return Err(format!("{folder} is not a folder"));
            }
            // The old runtime goes first, so two never share a data folder.
            self.local = None;
            self.local = Some(run::Local::open(
                self.project.tools.clone(),
                Path::new(folder),
                self.data_dir.clone(),
            )?);
        }
        let local = self.local.as_mut().ok_or("no runtime")?;
        local.run_once(&self.project.job)
    }

    /// What changed since the program was opened, created or saved: the review of a changeset.
    fn diff(&self) -> Value {
        let describe = |job: &Job| -> BTreeMap<String, String> {
            job.graph
                .nodes
                .values()
                .map(|node| {
                    (
                        node.id.to_string(),
                        format!("{} {:?}", node.name, node.kind),
                    )
                })
                .collect()
        };
        let (before, now) = (describe(&self.baseline), describe(&self.project.job));
        let name_of = |job: &Job, id: &str| {
            job.graph
                .nodes
                .values()
                .find(|node| node.id.to_string() == id)
                .map(|node| node.name.clone())
                .unwrap_or_default()
        };
        let added: Vec<Value> = now
            .keys()
            .filter(|id| !before.contains_key(*id))
            .map(|id| json!({"id": id, "name": name_of(&self.project.job, id)}))
            .collect();
        let removed: Vec<Value> = before
            .keys()
            .filter(|id| !now.contains_key(*id))
            .map(|id| json!({"id": id, "name": name_of(&self.baseline, id)}))
            .collect();
        let changed: Vec<Value> = now
            .iter()
            .filter(|(id, text)| before.get(*id).is_some_and(|old| old != *text))
            .map(|(id, _)| json!({"id": id, "name": name_of(&self.project.job, id)}))
            .collect();
        json!({
            "added": added,
            "removed": removed,
            "changed": changed,
            "unchanged": self.baseline == self.project.job,
        })
    }

    /// Writes a tag of the program that runs on this machine, by the tag's name. The value has
    /// the form the runtime's API uses, for example `{"Bool": true}`.
    fn set_tag(&mut self, arguments: &Value) -> Outcome {
        let name = text(arguments, "tag")?;
        let id = self
            .project
            .job
            .tags
            .tags
            .values()
            .find(|tag| tag.name == name)
            .map(|tag| tag.id)
            .ok_or_else(|| format!("the program has no tag named '{name}'"))?;
        let value: tool_api::Value = serde_json::from_value(
            arguments
                .get("value")
                .cloned()
                .ok_or("the argument 'value' is missing")?,
        )
        .map_err(|error| format!("'value' is not a value: {error}"))?;
        let local = self
            .local
            .as_ref()
            .ok_or("nothing runs yet: run_once first")?;
        local.set_tag(id, value)?;
        Ok(json!({"written": name}))
    }

    /// The last image of the last scan, as an MCP image.
    fn last_image(&self) -> Outcome {
        use base64::Engine;
        let png = self
            .local
            .as_ref()
            .ok_or("nothing has run yet: run_once first")?
            .last_image_png()?;
        Ok(json!({
            "mimeType": "image/png",
            "data": base64::engine::general_purpose::STANDARD.encode(png),
        }))
    }

    fn list_tools(&self) -> Value {
        let ports = |ports: &[tool_api::PortSpec]| -> Vec<Value> {
            ports
                .iter()
                .map(|port| {
                    json!({"name": port.name, "type": port.port_type.to_string(), "optional": port.optional})
                })
                .collect()
        };
        let tools: Vec<Value> = self
            .project
            .tools
            .descriptors()
            .map(|descriptor| {
                json!({
                    "id": descriptor.id,
                    "name": descriptor.name,
                    "category": descriptor.category,
                    "inputs": ports(&descriptor.inputs),
                    "outputs": ports(&descriptor.outputs),
                    "params": descriptor.params.iter().map(|param| json!({
                        "name": param.name,
                        "label": param.label,
                        "kind": format!("{:?}", param.kind),
                        "default": format!("{:?}", param.default),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({"tools": tools})
    }

    fn program(&self) -> Value {
        let nodes: Vec<Value> = self
            .project
            .graph()
            .nodes
            .values()
            .map(|node| {
                let tool = match &node.kind {
                    visioncore::NodeKind::Tool(tool) => Some(tool),
                    _ => None,
                };
                json!({
                    "id": node.id.to_string(),
                    "name": node.name,
                    "tool": tool.map(|tool| tool.tool.clone()),
                    "formula": self.project.is_formula_node(node.id),
                    "inputs": tool.map(|tool| tool.inputs.iter().map(|(input, binding)| {
                        (input.clone(), format!("{binding:?}"))
                    }).collect::<BTreeMap<_, _>>()),
                    "params": tool.map(|tool| tool.params.iter().map(|(param, binding)| {
                        (param.clone(), format!("{binding:?}"))
                    }).collect::<BTreeMap<_, _>>()),
                    "cell": self.project.sheet.cells.get(&node.id).map(|at| at.name()),
                })
            })
            .collect();
        let tags: Vec<Value> = self
            .project
            .job
            .tags
            .tags
            .values()
            .map(|tag| json!({"name": tag.name, "type": format!("{:?}", tag.data_type)}))
            .collect();
        json!({"name": self.project.job.name, "nodes": nodes, "tags": tags})
    }

    fn validate(&self) -> Value {
        let problems: Vec<Value> = visioncore::validate(&self.project.job, &self.project.tools)
            .into_iter()
            .map(|problem| {
                json!({"node": problem.node.map(|id| id.to_string()), "message": problem.message})
            })
            .collect();
        json!({"valid": problems.is_empty(), "problems": problems})
    }

    fn sheet_get(&self) -> Value {
        let extent = self.project.sheet_extent().unwrap_or(CellPos::new(0, 0));
        let values = self.project.sheet_values(&|_, _| None);
        let mut cells = Vec::new();
        for row in 0..=extent.row {
            for col in 0..=extent.col {
                let at = CellPos::new(col, row);
                let typed = self.project.sheet_cell_text(at);
                if typed.is_empty() {
                    continue;
                }
                cells.push(json!({
                    "cell": at.name(),
                    "typed": typed,
                    "shown": studio_core::sheet_cells::display(&values.get(at), self.project.sheet_style(at).format),
                }));
            }
        }
        json!({"cells": cells})
    }
}

/// The operations, as `tools/list` describes them.
fn operations() -> Vec<Value> {
    let object = |properties: Value, required: &[&str]| json!({"type": "object", "properties": properties, "required": required});
    let string = json!({"type": "string"});
    vec![
        json!({"name": "list_tools", "description": "Every tool with its ports and parameters.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "new_project", "description": "Start an empty project.",
            "inputSchema": object(json!({"name": string}), &["name"])}),
        json!({"name": "open_project", "description": "Open a project folder.",
            "inputSchema": object(json!({"folder": string}), &["folder"])}),
        json!({"name": "save_project", "description": "Save the project into its folder, or into 'folder'.",
            "inputSchema": object(json!({"folder": string}), &[])}),
        json!({"name": "get_program", "description": "The nodes, their wires and parameters, and the tags.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "add_tool", "description": "Add a tool (an id from list_tools) and give its node id.",
            "inputSchema": object(json!({"tool_id": string}), &["tool_id"])}),
        json!({"name": "remove_node", "description": "Remove a node and its wires.",
            "inputSchema": object(json!({"node": string}), &["node"])}),
        json!({"name": "connect", "description": "Wire an output of one node to an input of another; refused when the types differ.",
            "inputSchema": object(json!({"from": string, "output": string, "to": string, "input": string}),
                &["from", "output", "to", "input"])}),
        json!({"name": "disconnect", "description": "Take the wire off an input.",
            "inputSchema": object(json!({"to": string, "input": string}), &["to", "input"])}),
        json!({"name": "set_param", "description": "Set a parameter: a number, a flag, text, or {\"x\":1,\"y\":2} for a point; refused when it does not fit the parameter.",
            "inputSchema": object(json!({"node": string, "param": string, "value": {}}), &["node", "param", "value"])}),
        json!({"name": "sheet_set", "description": "Type a number, text or a formula (=B3*2, =GETCOUNT(Blob)) into a sheet cell.",
            "inputSchema": object(json!({"cell": string, "text": string}), &["cell", "text"])}),
        json!({"name": "sheet_get", "description": "The cells that hold something, as typed and as shown.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "validate", "description": "What is wrong with the program, in words.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "run_once", "description": "Run one scan of the project on this machine. 'pictures' is a folder of test pictures that the camera named cam reads (needed the first time). Gives the status and outputs of every node, the failed ones first, and the tag values.",
            "inputSchema": object(json!({"pictures": string}), &[])}),
        json!({"name": "last_image", "description": "The last image of the last scan (run_once first), as a PNG.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "diff", "description": "What changed since the program was opened, created or saved: nodes added, removed and changed. Use it to review a changeset before saving.",
            "inputSchema": object(json!({}), &[])}),
        json!({"name": "set_tag", "description": "Write a tag of the program that run_once runs, by the tag's name. Needs the auto mode. 'value' looks like {\"Bool\": true} or {\"Integer\": {\"kind\": \"DInt\", \"value\": 3}}.",
            "inputSchema": object(json!({"tag": string, "value": json!({"type": "object"})}), &["tag", "value"])}),
        json!({"name": "undo", "description": "Take back the last change (each change is one changeset).",
            "inputSchema": object(json!({}), &[])}),
    ]
}
