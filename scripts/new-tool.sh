#!/usr/bin/env bash
set -euo pipefail

# Make a new built-in tool crate and add it to visiontools (issue #87).
# Usage: scripts/new-tool.sh <name>   (kebab-case, for example "min-max")

readonly ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

main() {
  if [[ $# -ne 1 || ! "$1" =~ ^[a-z][a-z0-9]*(-[a-z0-9]+)*$ ]]; then
    echo "Usage: $0 <kebab-case-name>" >&2
    exit 1
  fi
  local name="$1"
  local dir="$ROOT/tools/$name"
  if [[ -e "$dir" ]]; then
    echo "Error: $dir already exists" >&2
    exit 1
  fi
  local title="${name//-/ }"
  title="${title^}"
  mkdir -p "$dir/src"
  cat > "$dir/Cargo.toml" <<TOML
[package]
name = "tool-$name"
description = "VisionCraft tool: $title"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
publish = false

[dependencies]
tool-api.workspace = true

[lints]
workspace = true
TOML
  cat > "$dir/src/lib.rs" <<RUST
//! $title: replace this line with what the tool does.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Params, PortSpec, PortType, Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.$name";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "$title".to_owned(),
        category: "Math and logic".to_owned(),
        keywords: Vec::new(),
        inputs: vec![PortSpec::required("value", PortType::LReal)],
        outputs: vec![PortSpec::required("result", PortType::LReal)],
        params: Vec::new(),
        sheet: Vec::new(),
        changelog: "First version.".to_owned(),
    }
}

fn run(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let value = inputs.number("value")?;
    Ok(ToolOutput {
        values: Values::new().with("result", Value::LReal(value)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::execute;

    use super::*;

    #[test]
    fn the_result_is_the_value() -> Result<(), ToolError> {
        let inputs = Values::new().with("value", Value::LReal(2.5));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.number("result")?, 2.5);
        Ok(())
    }
}
RUST
  sed -i "s|^tool-api.workspace = true|tool-$name = { path = \"../../tools/$name\" }\ntool-api.workspace = true|" \
    "$ROOT/crates/visiontools/Cargo.toml"
  echo "Made tools/$name and added it to crates/visiontools/Cargo.toml."
  echo "Next: edit tools/$name/src/lib.rs, then run cargo test -p tool-$name."
}

main "$@"
