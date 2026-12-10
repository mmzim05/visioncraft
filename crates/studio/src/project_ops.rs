//! Saving, opening and changing the project, and undo.

use super::*;

impl Studio {
    /// The folder the project is saved in, once it has one.
    #[must_use]
    pub fn project_folder(&self) -> Option<&std::path::Path> {
        self.behavior.folder.as_deref()
    }

    /// Starts a new example project that has no folder yet.
    pub fn new_project(&mut self) {
        let (project, placed) = Project::example(builtin_tools());
        self.behavior
            .graph
            .rebuild(&project, &placed.into_iter().collect());
        self.history.reset(&project.job, false);
        self.behavior.timings.clear();
        self.behavior.project = project;
        self.behavior.tag_values.clear();
        self.behavior.folder = None;
        self.behavior.log.push("New project.".to_owned());
    }

    /// Saves the project into its folder.
    ///
    /// # Errors
    ///
    /// The project has no folder yet, or a file could not be written.
    pub fn save_project(&mut self) -> Result<(), FileError> {
        let Some(folder) = self.behavior.folder.clone() else {
            return Err(FileError::Io(
                std::path::PathBuf::new(),
                std::io::Error::other("the project has no folder yet: use Save as"),
            ));
        };
        self.save_project_as(&folder)
    }

    /// Saves the project into `folder` and keeps working there.
    ///
    /// # Errors
    ///
    /// A file could not be written.
    pub fn save_project_as(&mut self, folder: &std::path::Path) -> Result<(), FileError> {
        self.behavior
            .project
            .save(folder, &self.behavior.graph.positions())?;
        self.behavior.folder = Some(folder.to_owned());
        self.history.mark_saved(&self.behavior.project.job);
        self.behavior
            .log
            .push(format!("Saved the project to {}.", folder.display()));
        Ok(())
    }

    /// Opens the project in `folder`.
    ///
    /// # Errors
    ///
    /// The program file is missing or not valid. The open project stays as it was.
    pub fn open_project(&mut self, folder: &std::path::Path) -> Result<(), FileError> {
        let (project, positions) = Project::open(folder, builtin_tools())?;
        self.behavior.graph.rebuild(&project, &positions);
        self.behavior.graph.selected = None;
        self.history.reset(&project.job, true);
        self.behavior.timings.clear();
        self.behavior.project = project;
        self.behavior.tag_values.clear();
        self.behavior.folder = Some(folder.to_owned());
        self.behavior
            .log
            .push(format!("Opened the project in {}.", folder.display()));
        Ok(())
    }

    /// Takes back the last edit.
    pub fn undo(&mut self) {
        if let Some(job) = self.history.undo(&self.behavior.project.job) {
            self.show_job(job);
        }
    }

    /// Does the last undone edit again.
    pub fn redo(&mut self) {
        if let Some(job) = self.history.redo(&self.behavior.project.job) {
            self.show_job(job);
        }
    }

    /// Whether the program differs from what was last saved.
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.history.unsaved(&self.behavior.project.job)
    }

    /// Puts a job from the history in place and redraws the node editor, keeping the positions.
    pub(crate) fn show_job(&mut self, job: visioncore::Job) {
        let positions = self.behavior.graph.positions();
        self.behavior.project.job = job;
        self.behavior
            .graph
            .rebuild(&self.behavior.project, &positions);
        if self
            .behavior
            .graph
            .selected
            .is_some_and(|id| !self.behavior.project.graph().nodes.contains_key(&id))
        {
            self.behavior.graph.selected = None;
        }
    }

    /// The program being edited.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.behavior.project
    }

    /// The tag values the last run left, by tag.
    #[must_use]
    pub const fn tag_values(
        &self,
    ) -> &std::collections::BTreeMap<visioncore::TagId, tool_api::Value> {
        &self.behavior.tag_values
    }
}
