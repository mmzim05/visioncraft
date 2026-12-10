//! The studio without its window.
//!
//! The project a person edits (tools, wires, tags, folders), saving and opening it, the review
//! before a deploy, the package a deploy sends, the handle geometry of the image viewer and the
//! tool list. Nothing here draws anything: the `studio` crate puts a window on top of it, and
//! tests and other programs can use it alone.

pub mod deploy;
pub mod files;
pub mod geometry;
pub mod history;
pub mod local_run;
pub mod project;
pub mod review;
pub mod sheet;
pub mod tool_list;

pub use files::FileError;
pub use project::{EditError, Project, type_name_in};
