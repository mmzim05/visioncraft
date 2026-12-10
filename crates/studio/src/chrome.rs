//! The windows the studio opens over its panes, and the signs that it is closing.

use crate::picker;

/// A question the window asks: which folder to open or save to.
pub(crate) struct Dialog {
    pub(crate) kind: DialogKind,
    pub(crate) path: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogKind {
    Open,
    SaveAs,
    SaveWorkspace,
    /// Write the function block to a file.
    ExportBlock(visioncore::BlockId),
    /// Read a function block from a file.
    ImportBlock,
}

/// What the window has open besides the panes.
#[derive(Default)]
pub(crate) struct Chrome {
    pub(crate) dialog: Option<Dialog>,
    /// The folder dialog of the Open and Save as window.
    pub(crate) dialog_picker: picker::FolderPicker,
    pub(crate) about_open: bool,
    /// Set when the user chose Quit.
    pub(crate) quit: bool,
    /// Whether the window has been asked to close.
    pub(crate) quit_sent: bool,
    /// The problem report just written, while its window is open.
    pub(crate) report: Option<std::path::PathBuf>,
    /// The window title last sent.
    pub(crate) title: String,
}
