//! The studio without its window.
//!
//! The project a person edits (tools, wires, tags, folders), saving and opening it, the review
//! before a deploy, the package a deploy sends, the handle geometry of the image viewer and the
//! tool list. Nothing here draws anything: the `studio` crate puts a window on top of it, and
//! tests and other programs can use it alone.

pub mod files;
pub mod geometry;
pub mod history;
pub mod project;
pub mod review;
pub mod sheet;
pub mod sheet_cells;
pub mod sheet_formulas;
pub mod tool_list;

pub use files::FileError;
pub use project::{EditError, Project, ToolSocket, type_name_in};
pub use sheet_cells::{CopiedCell, SheetValues, content_text, display, parse_typed, sheet_value};
