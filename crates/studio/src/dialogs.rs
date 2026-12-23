//! The Open and Save as window, and exporting and importing function blocks.

use super::*;

impl Studio {
    /// Types a path into the open dialog, for tests that cannot select the text field's content.
    #[doc(hidden)]
    pub fn set_dialog_path(&mut self, path: &str) {
        if let Some(dialog) = &mut self.chrome.dialog {
            dialog.path = path.to_owned();
        }
    }

    pub(crate) fn dialog_for(&self, kind: DialogKind) -> Dialog {
        let path = self.behavior.folder.as_ref().map_or_else(
            || default_projects_dir().join("example").display().to_string(),
            |folder| folder.display().to_string(),
        );
        let path = match kind {
            DialogKind::ExportBlock(block) => {
                let name = self
                    .behavior
                    .project
                    .job
                    .blocks
                    .get(&block)
                    .map_or("block", |found| found.name.as_str())
                    .replace(['/', '\\'], "_");
                format!("{path}/{name}.block.json")
            }
            DialogKind::ImportBlock => format!("{path}/block.block.json"),
            _ => path,
        };
        Dialog { kind, path }
    }

    /// Logs the failure of a file operation.
    pub(crate) fn report(&mut self, result: Result<(), FileError>) {
        if let Err(error) = result {
            self.behavior.log.push(format!("Failed: {error}"));
        }
    }

    /// The Open and Save as window.
    pub(crate) fn show_dialog(&mut self, ui: &mut egui::Ui) {
        let Some(mut dialog) = self.chrome.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut confirmed = false;
        let mut browse = false;
        if let Some(folder) = self.chrome.dialog_picker.take() {
            dialog.path = folder.display().to_string();
        }
        let title = match dialog.kind {
            DialogKind::Open => "Open project",
            DialogKind::SaveAs => "Save project as",
            DialogKind::SaveWorkspace => "Save the layout as a workspace",
            DialogKind::ExportBlock(_) => "Export the function block",
            DialogKind::ImportBlock => "Import a function block",
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let (heading, field) = match dialog.kind {
                    DialogKind::SaveWorkspace => ("Name of the workspace", "Workspace name"),
                    DialogKind::ExportBlock(_) | DialogKind::ImportBlock => {
                        ("Function block file", "File path")
                    }
                    DialogKind::Open | DialogKind::SaveAs => ("Project folder", "Folder path"),
                };
                ui.label(heading);
                let label = ui.label(field).id;
                ui.add(egui::TextEdit::singleline(&mut dialog.path).desired_width(420.0))
                    .labelled_by(label);
                let is_folder = matches!(dialog.kind, DialogKind::Open | DialogKind::SaveAs);
                ui.horizontal(|ui| {
                    if is_folder
                        && ui
                            .add_enabled(
                                !self.chrome.dialog_picker.busy(),
                                egui::Button::new("Browse..."),
                            )
                            .clicked()
                    {
                        browse = true;
                    }
                    let action = match dialog.kind {
                        DialogKind::Open => "Open",
                        DialogKind::ImportBlock => "Import",
                        DialogKind::ExportBlock(_) => "Export",
                        DialogKind::SaveAs | DialogKind::SaveWorkspace => "Save",
                    };
                    confirmed = ui.button(action).clicked();
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            });
        if browse {
            let start = std::path::PathBuf::from(dialog.path.trim());
            self.chrome.dialog_picker.open(ui.ctx(), title, &start);
        }
        if confirmed {
            let folder = std::path::PathBuf::from(dialog.path.trim());
            let result = match dialog.kind {
                DialogKind::Open => self.open_project(&folder),
                DialogKind::SaveAs => self.save_project_as(&folder),
                DialogKind::SaveWorkspace => self.save_workspace(dialog.path.trim()),
                DialogKind::ExportBlock(block) => self.export_block(block, &folder),
                DialogKind::ImportBlock => self.import_block(&folder),
            };
            match result {
                Ok(()) => keep = false,
                Err(error) => self.behavior.log.push(format!("Failed: {error}")),
            }
        }
        if keep {
            self.chrome.dialog = Some(dialog);
        }
    }

    /// Writes a function block of the program to a file, to use in other programs.
    ///
    /// # Errors
    ///
    /// The block is not there, or the file cannot be written.
    pub fn export_block(
        &mut self,
        block: visioncore::BlockId,
        file: &std::path::Path,
    ) -> Result<(), FileError> {
        let io = |error| FileError::Io(file.to_owned(), error);
        let text = self
            .behavior
            .project
            .export_block(block)
            .map_err(|error| io(std::io::Error::other(error.to_string())))?;
        if let Some(folder) = file
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder).map_err(io)?;
        }
        std::fs::write(file, text).map_err(io)?;
        self.behavior.log.push(format!(
            "Exported the function block to {}.",
            file.display()
        ));
        Ok(())
    }

    /// Adds the function block in a file to the program.
    ///
    /// # Errors
    ///
    /// The file cannot be read, is not a function block, or needs tools the studio lacks.
    pub fn import_block(&mut self, file: &std::path::Path) -> Result<(), FileError> {
        let io = |error| FileError::Io(file.to_owned(), error);
        let text = std::fs::read_to_string(file).map_err(io)?;
        let id = self
            .behavior
            .project
            .import_block(&text)
            .map_err(|error| io(std::io::Error::other(error.to_string())))?;
        let name = self
            .behavior
            .project
            .job
            .blocks
            .get(&id)
            .map_or_else(String::new, |block| block.name.clone());
        self.behavior.log.push(format!(
            "Imported the function block {name} from {}.",
            file.display()
        ));
        Ok(())
    }

    /// Saves the current layout under a name.
    pub(crate) fn save_workspace(&mut self, name: &str) -> Result<(), FileError> {
        let Some(workspaces) = &self.workspaces else {
            return Err(FileError::Io(
                std::path::PathBuf::new(),
                std::io::Error::other("this studio has nowhere to keep workspaces"),
            ));
        };
        workspaces
            .save(name, &self.current_layout())
            .map_err(|error| FileError::Io(std::path::PathBuf::from(name), error))?;
        self.behavior
            .log
            .push(format!("Saved the layout as '{name}'."));
        Ok(())
    }
}
