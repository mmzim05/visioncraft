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
        self.new_project_from_example(0);
    }

    /// Starts again from the example program with this number (see `Project::example_names`).
    pub fn new_project_from_example(&mut self, number: usize) {
        let (project, placed) = Project::example_number(builtin_tools(), number);
        self.behavior
            .graph
            .rebuild(&project, &placed.into_iter().collect());
        self.behavior.graph.reset_view();
        self.history.reset(&crate::Step::of(&project), false);
        self.run.following = false;
        self.behavior.timings.clear();
        self.behavior.training = crate::training::Training::default();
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
        self.save_test_pictures(folder)?;
        self.behavior.folder = Some(folder.to_owned());
        self.history
            .mark_saved(&crate::Step::of(&self.behavior.project));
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
        self.behavior.graph.reset_view();
        self.behavior.graph.selected = None;
        self.history.reset(&crate::Step::of(&project), true);
        self.run.following = false;
        self.behavior.timings.clear();
        self.behavior.training = crate::training::Training::default();
        self.behavior.project = project;
        self.behavior.tag_values.clear();
        self.behavior.test_pictures = read_test_pictures(folder);
        self.behavior.folder = Some(folder.to_owned());
        self.behavior
            .log
            .push(format!("Opened the project in {}.", folder.display()));
        Ok(())
    }

    /// Takes back the last edit.
    pub fn undo(&mut self) {
        if let Some(step) = self.history.undo(&crate::Step::of(&self.behavior.project)) {
            self.show_step(step);
        }
    }

    /// Does the last undone edit again.
    pub fn redo(&mut self) {
        if let Some(step) = self.history.redo(&crate::Step::of(&self.behavior.project)) {
            self.show_step(step);
        }
    }

    /// Whether the program differs from what was last saved.
    #[must_use]
    pub fn unsaved(&self) -> bool {
        self.history
            .unsaved(&crate::Step::of(&self.behavior.project))
    }

    /// Where each node sits in the node view.
    #[must_use]
    pub fn node_positions(
        &self,
    ) -> std::collections::BTreeMap<visioncore::NodeId, visioncore::NodePosition> {
        self.behavior.graph.positions()
    }

    /// Puts a step from the history in place and redraws the node editor, keeping the positions.
    pub(crate) fn show_step(&mut self, step: crate::Step) {
        let positions = self.behavior.graph.positions();
        self.behavior.project.job = step.job;
        self.behavior.project.sheet = step.sheet;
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

    /// The program being edited, for a change that does not come from the window.
    pub const fn project_mut(&mut self) -> &mut Project {
        &mut self.behavior.project
    }

    /// The tag values the last run left, by tag.
    #[must_use]
    pub const fn tag_values(
        &self,
    ) -> &std::collections::BTreeMap<visioncore::TagId, tool_api::Value> {
        &self.behavior.tag_values
    }
}

/// The file in a project folder that says which pictures each camera reads while the program runs
/// on the studio's PC. It belongs to the studio, not to the program: it is never deployed.
const TEST_PICTURES_FILE: &str = "test-pictures.json";

fn read_test_pictures(folder: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read_to_string(folder.join(TEST_PICTURES_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl Studio {
    fn save_test_pictures(&self, folder: &std::path::Path) -> Result<(), FileError> {
        let path = folder.join(TEST_PICTURES_FILE);
        let pictures: std::collections::BTreeMap<_, _> = self
            .behavior
            .test_pictures
            .iter()
            .filter(|(_, folder)| !folder.trim().is_empty())
            .collect();
        let written = if pictures.is_empty() {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            serde_json::to_string_pretty(&pictures)
                .map_err(std::io::Error::other)
                .and_then(|text| std::fs::write(&path, text))
        };
        written.map_err(|error| FileError::Io(path, error))
    }
}
