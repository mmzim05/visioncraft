//! Saving and opening a project folder.
//!
//! The folder holds plain text so git can version it: `job.json` (the program, with its tags) and
//! `job.layout.json` (where the node editor draws each node, kept apart from the program).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::Pos2;
use visioncore::{Job, JobError, NodeId, NodeLayout, NodePosition};

use crate::project::Project;

const JOB_FILE: &str = "job.json";
const LAYOUT_FILE: &str = "job.layout.json";
const SHEET_FILE: &str = "job.sheet.json";

/// Why a project could not be saved or opened.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// A file or folder could not be read or written.
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    /// The program file is not valid.
    #[error("{0}: {1}")]
    Job(PathBuf, JobError),
}

/// Writes a file so a crash in the middle never leaves half a file: the text goes to a
/// temporary file next to it, which then replaces it.
fn write_atomic(path: &Path, text: &str) -> Result<(), FileError> {
    let io = |error| FileError::Io(path.to_owned(), error);
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text).map_err(io)?;
    std::fs::rename(&temporary, path).map_err(io)
}

impl Project {
    /// Saves the program and the node positions into `folder`, which is made when it is missing.
    ///
    /// # Errors
    ///
    /// A file could not be written.
    pub fn save(&self, folder: &Path, positions: &BTreeMap<NodeId, Pos2>) -> Result<(), FileError> {
        std::fs::create_dir_all(folder).map_err(|error| FileError::Io(folder.to_owned(), error))?;
        let job_path = folder.join(JOB_FILE);
        let text = self
            .job
            .to_json()
            .map_err(|error| FileError::Job(job_path.clone(), error))?;
        write_atomic(&job_path, &text)?;
        let mut layout = NodeLayout::default();
        for (id, position) in positions {
            layout.nodes.insert(
                *id,
                NodePosition {
                    x: position.x,
                    y: position.y,
                },
            );
        }
        layout.prune(&self.job);
        let layout_path = folder.join(LAYOUT_FILE);
        let text = layout
            .to_json()
            .map_err(|error| FileError::Job(layout_path.clone(), error))?;
        write_atomic(&layout_path, &text)?;
        let mut sheet = self.sheet.clone();
        sheet.prune(&self.job);
        let sheet_path = folder.join(SHEET_FILE);
        let text = sheet
            .to_json()
            .map_err(|error| FileError::Job(sheet_path.clone(), error))?;
        write_atomic(&sheet_path, &text)
    }

    /// Opens the project in `folder`: the program and where its nodes were drawn. A missing layout
    /// file is not an error: the nodes are put in a row.
    ///
    /// # Errors
    ///
    /// The program file is missing or not valid.
    pub fn open(folder: &Path) -> Result<(Self, BTreeMap<NodeId, Pos2>), FileError> {
        let job_path = folder.join(JOB_FILE);
        let text = std::fs::read_to_string(&job_path)
            .map_err(|error| FileError::Io(job_path.clone(), error))?;
        let job = Job::from_json(&text).map_err(|error| FileError::Job(job_path, error))?;
        let layout_path = folder.join(LAYOUT_FILE);
        let positions = std::fs::read_to_string(&layout_path)
            .ok()
            .and_then(|text| NodeLayout::from_json(&text).ok())
            .map(|layout| {
                layout
                    .nodes
                    .into_iter()
                    .map(|(id, position)| (id, Pos2::new(position.x, position.y)))
                    .collect()
            })
            .unwrap_or_default();
        let mut project = Self::new();
        project.job = job;
        // A missing or broken sheet is not an error: the cells are placed again.
        project.sheet = std::fs::read_to_string(folder.join(SHEET_FILE))
            .ok()
            .and_then(|text| visioncore::Sheet::from_json(&text).ok())
            .unwrap_or_default();
        project.sheet.prune(&project.job);
        Ok((project, positions))
    }
}
