//! The VisionCraft graph model, job format and validation.
//!
//! The graph is the single source of truth. Editors are views of it, and their layout
//! data lives in separate sidecar files, never in the job.

mod bends;
mod executor;
pub mod formula;
mod graph;
mod id;
mod job;
mod layout;
mod script;
mod sheet;
mod tags;
mod types;
mod validate;

pub use bends::{BENDS_SCHEMA_VERSION, PINS_IN, PINS_OUT, WireBends, WireKey};
pub use executor::{
    DEFAULT_DEVICE_BUDGET, Event, Executor, Memory, NodePath, NodeReport, NodeStatus, ScanOptions,
    ScanSummary, TagSnapshot,
};
pub use graph::{
    Binding, BlockNode, FailurePolicy, FolderNode, FunctionBlock, Graph, InputBinding, Job, Node,
    NodeKind, ParamBinding, Pin, ScriptLanguage, ScriptNode, Subgraph, ToolNode, Trigger,
};
pub use id::{
    BlockId, BlockMark, DataTypeId, DataTypeMark, FolderId, FolderMark, Id, IdError, NodeId,
    NodeMark, ScreenId, ScreenMark, TagId, TagMark,
};
pub use job::{JobError, SCHEMA_VERSION};
pub use layout::{LAYOUT_SCHEMA_VERSION, NodeLayout, NodePosition};
pub use script::{
    SCRIPT_STATE_MAX_BYTES, SCRIPT_STATE_NAME, SCRIPT_TIME_LIMIT_MAX_MS, ScriptEngine,
    ScriptRequest, script_pin_problems, script_pin_type_ok,
};
pub use sheet::{
    Align, CellPos, CellStyle, Content, NumberFormat, Page, PageKey, Readout, SHEET_SCHEMA_VERSION,
    Sheet, column_name,
};
pub use tags::{StoreError, Tag, TagFolder, TagStore, TagTable, carry_over, system};
pub use types::{DataType, Member, TypeError, UserDataType, UserTypes};
pub use validate::{Problem, validate};
