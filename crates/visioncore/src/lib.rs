//! The VisionCraft graph model, job format and validation.
//!
//! The graph is the single source of truth. Editors are views of it, and their layout
//! data lives in separate sidecar files, never in the job.

mod graph;
mod id;
mod job;

pub use graph::{
    Binding, BlockNode, FailurePolicy, FolderNode, FunctionBlock, Graph, InputBinding, Job, Node,
    NodeKind, ParamBinding, Pin, Subgraph, ToolNode,
};
pub use id::{
    BlockId, BlockMark, DataTypeId, DataTypeMark, Id, IdError, NodeId, NodeMark, ScreenId,
    ScreenMark, TagId, TagMark,
};
pub use job::{JobError, SCHEMA_VERSION};
