//! The agent connection: an MCP server inside the studio on a local socket, in Manual mode.
//!
//! An AI agent that speaks MCP connects to the socket (`mcp.sock` in the studio folder). The agent
//! works on a project of its own in the server (it can save it into a folder, and the user opens
//! it from File). It starts from a copy of the project that is open in the window. Every call that changes something stops here: the window shows what the agent
//! wants to do and the user allows or refuses it. Reads need no answer. An unanswered request is
//! refused after two minutes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui;
use serde_json::Value;

/// How long a request waits for an answer before it is refused.
const PATIENCE: Duration = Duration::from_secs(120);

/// A change the agent asks to make.
struct Request {
    operation: String,
    arguments: Value,
    answer: Sender<bool>,
}

/// The open connection. Dropping it closes the socket.
pub struct Agent {
    socket: PathBuf,
    requests: Receiver<Request>,
    pending: Option<Request>,
    stop: Arc<AtomicBool>,
}

#[cfg(unix)]
impl Agent {
    /// Opens the socket `path` and serves agents that connect to it, one at a time.
    ///
    /// # Errors
    ///
    /// The socket cannot be made.
    pub fn open(
        path: &Path,
        tools: tool_api::Registry,
        audit: PathBuf,
        start: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        use std::os::unix::net::UnixListener;
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        listener.set_nonblocking(true)?;
        let (send, requests) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let send = send.clone();
                        let approver: visioncraft_mcp::Approver =
                            Box::new(move |operation, arguments| ask(&send, operation, arguments));
                        let mut server = visioncraft_mcp::Server::new(
                            tools.clone(),
                            visioncraft_mcp::Mode::Manual,
                            "agent",
                            Some(audit.clone()),
                        )
                        .with_approver(approver);
                        // The agent starts from a copy of the project that is open in the window.
                        if let Some(folder) = &start
                            && let Err(error) = server.open(folder)
                        {
                            eprintln!("agent: cannot open {}: {error}", folder.display());
                        }
                        if let Ok(reader) = stream.try_clone() {
                            visioncraft_mcp::serve(
                                &mut server,
                                std::io::BufReader::new(reader),
                                &stream,
                            );
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        Ok(Self {
            socket: path.to_owned(),
            requests,
            pending: None,
            stop,
        })
    }
}

#[cfg(not(unix))]
impl Agent {
    /// The agent connection needs a Unix socket, so it is not available on this system.
    ///
    /// # Errors
    ///
    /// Always.
    pub fn open(
        _: &Path,
        _: tool_api::Registry,
        _: PathBuf,
        _: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        Err(std::io::Error::other(
            "the agent connection is not available on this system yet",
        ))
    }
}

fn ask(send: &Sender<Request>, operation: &str, arguments: &Value) -> bool {
    let (answer, reply) = channel();
    let request = Request {
        operation: operation.to_owned(),
        arguments: arguments.clone(),
        answer,
    };
    send.send(request).is_ok() && reply.recv_timeout(PATIENCE).unwrap_or(false)
}

impl Agent {
    /// The socket an agent connects to.
    #[must_use]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Takes the next request that waits for an answer, when none is shown now.
    pub fn poll(&mut self) {
        if self.pending.is_none() {
            self.pending = self.requests.try_recv().ok();
        }
    }

    /// What the agent asks for now: the operation and its arguments.
    #[must_use]
    pub fn pending(&self) -> Option<(&str, &Value)> {
        self.pending
            .as_ref()
            .map(|request| (request.operation.as_str(), &request.arguments))
    }

    /// Answers the request that is shown.
    pub fn answer(&mut self, allow: bool) {
        if let Some(request) = self.pending.take() {
            let _ = request.answer.send(allow);
        }
    }

    /// Draws the window that asks the user, when a request waits.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.poll();
        let Some((operation, arguments)) = self.pending() else {
            return;
        };
        let (operation, arguments) = (operation.to_owned(), arguments.to_string());
        let mut choice = None;
        egui::Window::new("An agent asks")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("The agent wants to run '{operation}'."));
                ui.add(egui::Label::new(egui::RichText::new(arguments).monospace()).wrap());
                ui.horizontal(|ui| {
                    if ui.button("Allow").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Refuse").clicked() {
                        choice = Some(false);
                    }
                });
            });
        if let Some(allow) = choice {
            self.answer(allow);
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // A request that waits is refused.
        if let Some(request) = self.pending.take() {
            let _ = request.answer.send(false);
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    use super::*;

    fn call(
        stream: &mut UnixStream,
        reader: &mut BufReader<UnixStream>,
        name: &str,
        arguments: Value,
    ) -> Value {
        let request = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let _ = writeln!(stream, "{request}");
        let mut line = String::new();
        let _ = reader.read_line(&mut line);
        serde_json::from_str(&line).unwrap_or_default()
    }

    #[test]
    fn a_change_asked_over_the_socket_waits_for_the_user_and_a_read_does_not()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("agent-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let socket = folder.join("mcp.sock");
        let mut agent = Agent::open(
            &socket,
            crate::builtin_tools(),
            folder.join("audit.jsonl"),
            None,
        )?;
        let client = std::thread::spawn(move || -> Result<(Value, Value, Value), String> {
            let mut stream = UnixStream::connect(&socket).map_err(|e| e.to_string())?;
            let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
            let read = call(
                &mut stream,
                &mut reader,
                "get_program",
                serde_json::json!({}),
            );
            let allowed = call(
                &mut stream,
                &mut reader,
                "add_tool",
                serde_json::json!({"tool_id": "vision.threshold"}),
            );
            let refused = call(
                &mut stream,
                &mut reader,
                "add_tool",
                serde_json::json!({"tool_id": "vision.blob"}),
            );
            Ok((read, allowed, refused))
        });
        // The user allows the first change and refuses the second.
        let mut answers = vec![false, true].into_iter().rev();
        let mut shown = Vec::new();
        let end = Instant::now() + Duration::from_secs(20);
        while shown.len() < 2 && Instant::now() < end {
            agent.poll();
            if let Some((operation, arguments)) = agent.pending() {
                shown.push((operation.to_owned(), arguments.to_string()));
                agent.answer(answers.next().unwrap_or(false));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let (read, allowed, refused) = client.join().map_err(|_| "client panicked")??;
        // Only the two changes were shown to the user, not the read.
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert_eq!(shown[0].0, "add_tool");
        assert!(shown[0].1.contains("vision.threshold"));
        assert_eq!(read["result"]["isError"], false);
        assert_eq!(allowed["result"]["isError"], false, "{allowed}");
        assert_eq!(refused["result"]["isError"], true);
        assert!(
            refused["result"]["content"][0]["text"]
                .as_str()
                .is_some_and(|t| t.contains("did not allow"))
        );
        drop(agent);
        assert!(!folder.join("mcp.sock").exists());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn the_agent_starts_from_a_copy_of_the_open_project() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = std::env::temp_dir().join(format!("agent-copy-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let (project, placed) = studio_core::Project::example(crate::builtin_tools());
        let copy = folder.join("copy");
        project.save(&copy, &placed.into_iter().collect())?;
        let socket = folder.join("mcp.sock");
        let _agent = Agent::open(
            &socket,
            crate::builtin_tools(),
            folder.join("audit.jsonl"),
            Some(copy),
        )?;
        let mut stream = UnixStream::connect(&socket)?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let program = call(
            &mut stream,
            &mut reader,
            "get_program",
            serde_json::json!({}),
        );
        let text = program["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(
            text.contains("vision.threshold") && text.contains("vision.blob"),
            "{program}"
        );
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }
}
