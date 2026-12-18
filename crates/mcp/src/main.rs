//! `visioncraft-mcp`: the MCP server over standard input and output, one JSON-RPC message a line.
//!
//! `visioncraft-mcp [--mode edit|auto] [--token NAME] [--audit FILE] [PROJECT-FOLDER]`

use visioncraft_mcp::{Mode, Server};

fn main() {
    let mut mode = Mode::Edit;
    let mut token = "agent".to_owned();
    let mut audit = Some(std::path::PathBuf::from("visioncraft-mcp-audit.jsonl"));
    let mut folder = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mode" => match args.next().as_deref() {
                Some("edit") => mode = Mode::Edit,
                Some("auto") => mode = Mode::Auto,
                Some("read") => mode = Mode::Read,
                other => {
                    eprintln!(
                        "--mode takes read, edit or auto (Manual needs the studio), not {other:?}"
                    );
                    std::process::exit(2);
                }
            },
            "--token" => token = args.next().unwrap_or(token),
            "--audit" => audit = args.next().map(std::path::PathBuf::from),
            other => folder = Some(std::path::PathBuf::from(other)),
        }
    }
    let mut tools = tool_api::Registry::new();
    if let Err(error) = visiontools::register_all(&mut tools) {
        eprintln!("cannot register the tools: {error}");
        std::process::exit(1);
    }
    let mut server = Server::new(tools, mode, &token, audit);
    if let Some(folder) = folder
        && let Err(error) = server.open(&folder)
    {
        eprintln!("cannot open {}: {error}", folder.display());
        std::process::exit(1);
    }
    visioncraft_mcp::serve(&mut server, std::io::stdin().lock(), std::io::stdout());
}
