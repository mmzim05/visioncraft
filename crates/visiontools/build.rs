//! Writes the list of built-in tools from the `tool-*` dependencies in `Cargo.toml`, so adding a
//! tool is one line there (`scripts/new-tool.sh` adds it) and nothing in the Rust code.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=Cargo.toml");
    let manifest = std::fs::read_to_string("Cargo.toml")?;
    let mut list = String::from("[\n");
    for line in manifest.lines() {
        let Some((name, _)) = line.split_once(" = ") else {
            continue;
        };
        // `tool-api.workspace = true` has a dot and is the interface, not a tool.
        if name.starts_with("tool-") && !name.contains('.') {
            writeln!(list, "    {}::tool(),", name.replace('-', "_"))?;
        }
    }
    list.push_str("]\n");
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("tools.rs");
    std::fs::write(out, list)?;
    Ok(())
}
