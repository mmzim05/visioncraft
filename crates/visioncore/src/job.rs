use thiserror::Error;

use crate::graph::{FailurePolicy, Graph, Job};

/// The version of the job file format this build writes and reads.
pub const SCHEMA_VERSION: u32 = 1;

/// Why a job file could not be read or written.
#[derive(Debug, Error)]
pub enum JobError {
    /// The text is not a valid job.
    #[error("invalid job file: {0}")]
    Invalid(#[from] serde_json::Error),
    /// The file was written by a newer version of VisionCraft.
    #[error("the job file has format version {found}, this build reads up to {supported}")]
    TooNew {
        /// Version in the file.
        found: u64,
        /// Newest version this build reads.
        supported: u32,
    },
}

impl Job {
    /// An empty job.
    pub fn new(name: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            on_failure: FailurePolicy::default(),
            blocks: Default::default(),
            graph: Graph::new(),
        }
    }

    /// Writes the job as JSON.
    ///
    /// The output is deterministic: fields come in declaration order and maps in id
    /// order, so the same job always gives the same text and diffs stay small.
    pub fn to_json(&self) -> Result<String, JobError> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }

    /// Reads a job from JSON. Fails on a file from a newer format version.
    pub fn from_json(text: &str) -> Result<Self, JobError> {
        let raw: serde_json::Value = serde_json::from_str(text)?;
        if let Some(found) = raw
            .get("schema_version")
            .and_then(serde_json::Value::as_u64)
            && found > u64::from(SCHEMA_VERSION)
        {
            return Err(JobError::TooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        Ok(serde_json::from_value(raw)?)
    }
}

#[cfg(test)]
mod tests {
    use tool_api::{ParamValue, Value};

    use super::*;
    use crate::graph::{Binding, Node, NodeKind, ToolNode};

    fn sample() -> Job {
        let mut job = Job::new("sample");
        let source = Node::new("Source", NodeKind::Tool(ToolNode::default()));
        let source_id = job.graph.add(source);
        let mut sink = ToolNode {
            tool: "math.scale".to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        sink.inputs.insert(
            "value".to_owned(),
            Binding::Wire {
                node: source_id,
                output: "result".to_owned(),
            },
        );
        sink.inputs
            .insert("offset".to_owned(), Binding::Literal(Value::LReal(1.5)));
        sink.params.insert(
            "factor".to_owned(),
            Binding::Literal(ParamValue::Number(2.0)),
        );
        job.graph.add(Node::new("Sink", NodeKind::Tool(sink)));
        job
    }

    #[test]
    fn json_round_trips_and_is_deterministic() -> Result<(), JobError> {
        let job = sample();
        let text = job.to_json()?;
        let again = Job::from_json(&text)?;
        assert_eq!(again, job);
        assert_eq!(again.to_json()?, text);
        Ok(())
    }

    #[test]
    fn a_newer_format_version_is_refused() {
        let text = r#"{"schema_version": 99, "name": "x"}"#;
        assert!(matches!(
            Job::from_json(text),
            Err(JobError::TooNew { found: 99, .. })
        ));
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(matches!(Job::from_json("{"), Err(JobError::Invalid(_))));
    }
}
