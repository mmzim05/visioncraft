use thiserror::Error;

/// Everything that can go wrong when describing, registering or running a tool.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ToolError {
    /// A required input port received no value.
    #[error("missing input '{0}'")]
    MissingInput(String),
    /// An input name does not exist on the tool.
    #[error("unknown input '{0}'")]
    UnknownInput(String),
    /// A value has a different type than its port declares.
    #[error("'{name}' has the wrong type: expected {expected}, got {got}")]
    WrongType {
        /// Port name.
        name: String,
        /// Type the port declares.
        expected: String,
        /// Type that was supplied.
        got: String,
    },
    /// A parameter is unknown, out of range or of the wrong kind.
    #[error("invalid parameter '{name}': {reason}")]
    InvalidParam {
        /// Parameter name.
        name: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The tool cannot work with this pixel format.
    #[error("unsupported pixel format: {0}")]
    UnsupportedFormat(String),
    /// The tool ran but could not produce a result.
    #[error("{0}")]
    Failed(String),
    /// The tool broke the contract its own descriptor declares.
    #[error("contract violation: {0}")]
    Contract(String),
    /// The tool panicked while running. A panic that crosses a library boundary would
    /// abort the whole process, so `execute` catches it.
    #[error("tool '{0}' panicked")]
    Panicked(String),
    /// No tool is registered under this id.
    #[error("unknown tool '{0}'")]
    UnknownTool(String),
    /// A tool id was registered twice.
    #[error("tool '{0}' is registered twice")]
    DuplicateTool(String),
    /// Saved parameters come from a version the tool cannot migrate.
    #[error("tool '{tool}' cannot migrate parameters from version {version}")]
    UnknownVersion {
        /// Tool id.
        tool: String,
        /// Version found in the saved job.
        version: u32,
    },
}
