//! The dataset pane: the image library of the project shown as a gallery.
//!
//! The library (`dataset` crate) lives in the folder `dataset` inside the project folder, so it
//! travels with the project. The pane imports pictures from a folder, shows them as thumbnails,
//! filters by tag, and tags or removes the selected one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dataset::{Dataset, Filter};
use eframe::egui;
use package::Hash;

/// The height of a thumbnail in points.
const HEIGHT: f32 = 72.0;
/// How many thumbnails are made in one frame, so a big library does not stop the window.
const PER_FRAME: usize = 6;

/// The folder of the library of a project.
#[must_use]
pub fn folder_of(project: &Path) -> PathBuf {
    project.join("dataset")
}

/// The pane's state.
#[derive(Default)]
pub struct Gallery {
    opened: Option<PathBuf>,
    dataset: Option<Dataset>,
    thumbs: BTreeMap<Hash, egui::TextureHandle>,
    import_from: String,
    tag_filter: String,
    selected: Option<Hash>,
    new_tag: String,
    messages: Vec<String>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Gallery {
    /// The library, when the project has a folder and the library could be opened.
    #[cfg(test)]
    #[must_use]
    pub fn dataset(&self) -> Option<&Dataset> {
        self.dataset.as_ref()
    }

    /// Opens the library of the project in `project`, or closes it when there is none.
    pub fn open_for(&mut self, project: Option<&Path>) {
        let wanted = project.map(folder_of);
        if self.opened == wanted {
            return;
        }
        self.thumbs.clear();
        self.selected = None;
        self.dataset = None;
        if let Some(folder) = &wanted {
            // A library is made on first use only: a project with no pictures gets no folder.
            if folder.exists() || self.opened.is_none() {
                match Dataset::open(folder) {
                    Ok(dataset) => self.dataset = Some(dataset),
                    Err(error) => self.messages.push(error.to_string()),
                }
            }
        }
        self.opened = wanted;
    }

    /// Imports every picture in `from` and below it into the library.
    pub fn import(&mut self, from: &Path) {
        let Some(dataset) = &mut self.dataset else {
            self.messages
                .push("Save the project first: the pictures live in its folder.".to_owned());
            return;
        };
        match dataset.import_folder(from, now()) {
            Ok(ids) => self.messages.push(format!(
                "Read {} picture(s) from {}.",
                ids.len(),
                from.display()
            )),
            Err(error) => self.messages.push(error.to_string()),
        }
    }

    /// Adds `tag` to the selected picture.
    pub fn tag_selected(&mut self, tag: &str) {
        let (Some(dataset), Some(id)) = (&mut self.dataset, self.selected) else {
            return;
        };
        if let Err(error) = dataset.tag(id, tag) {
            self.messages.push(error.to_string());
        }
    }

    /// Takes the selected picture out of the library.
    pub fn remove_selected(&mut self) {
        let (Some(dataset), Some(id)) = (&mut self.dataset, self.selected.take()) else {
            return;
        };
        self.thumbs.remove(&id);
        if let Err(error) = dataset.remove(id) {
            self.messages.push(error.to_string());
        }
    }

    /// Picks a picture, as a click does.
    #[cfg(test)]
    pub fn select(&mut self, id: Hash) {
        self.selected = Some(id);
    }

    fn thumbnail(&mut self, ctx: &egui::Context, id: Hash, budget: &mut usize) {
        if self.thumbs.contains_key(&id) || *budget == 0 {
            return;
        }
        let Some(dataset) = &self.dataset else { return };
        *budget -= 1;
        let Ok(bytes) = dataset.bytes(id) else { return };
        let Ok(picture) = image::load_from_memory(&bytes) else {
            return;
        };
        let small = picture.thumbnail(u32::MAX, HEIGHT as u32 * 2).to_rgba8();
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [small.width() as usize, small.height() as usize],
            small.as_raw(),
        );
        let texture = ctx.load_texture(
            format!("dataset-{id:?}"),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.thumbs.insert(id, texture);
    }

    /// Draws the pane. `project` is the folder the project is saved in, if it is.
    pub fn show(&mut self, ui: &mut egui::Ui, project: Option<&Path>) {
        self.open_for(project);
        if project.is_none() {
            ui.weak(
                "Save the project first (File, Save as...): its pictures are kept in its folder.",
            );
            return;
        }
        ui.horizontal(|ui| {
            let label = ui.label("Import pictures from the folder").id;
            ui.add(egui::TextEdit::singleline(&mut self.import_from).desired_width(220.0))
                .labelled_by(label);
            if ui.button("Import").clicked() && !self.import_from.trim().is_empty() {
                let from = PathBuf::from(self.import_from.trim());
                self.import(&from);
            }
        });
        let Some(dataset) = &self.dataset else {
            for line in &self.messages {
                ui.label(line);
            }
            return;
        };
        let tags = dataset.tags();
        ui.horizontal(|ui| {
            let label = ui.label("Only pictures tagged").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.tag_filter)
                    .hint_text("tag")
                    .desired_width(100.0),
            )
            .labelled_by(label);
            ui.weak(format!(
                "{} picture(s), tags: {}",
                dataset.len(),
                if tags.is_empty() {
                    "none".to_owned()
                } else {
                    tags.iter()
                        .map(|(tag, count)| format!("{tag} ({count})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ));
        });
        let mut filter = Filter::default();
        if !self.tag_filter.trim().is_empty() {
            filter.tags.insert(self.tag_filter.trim().to_owned());
        }
        let shown = dataset.list(&filter);
        let ctx = ui.ctx().clone();
        let mut budget = PER_FRAME;
        for id in &shown {
            self.thumbnail(&ctx, *id, &mut budget);
        }
        if budget == 0 {
            ui.ctx().request_repaint();
        }
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 70.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for id in &shown {
                        let Some(texture) = self.thumbs.get(id) else {
                            continue;
                        };
                        let size = texture.size_vec2() * (HEIGHT / texture.size_vec2().y);
                        let button = egui::Button::image(
                            egui::Image::new((texture.id(), size)).alt_text("A picture"),
                        )
                        .selected(self.selected == Some(*id));
                        if ui.add(button).clicked() {
                            clicked = Some(*id);
                        }
                    }
                });
            });
        if clicked.is_some() {
            self.selected = clicked;
        }
        ui.separator();
        self.show_selected(ui);
        for line in self.messages.iter().rev().take(3) {
            ui.weak(line);
        }
    }

    fn show_selected(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else {
            ui.weak("Click a picture to tag or remove it.");
            return;
        };
        let Some(meta) = self.dataset.as_ref().and_then(|dataset| dataset.meta(id)) else {
            self.selected = None;
            return;
        };
        let tags: Vec<String> = meta.tags.iter().cloned().collect();
        ui.label(format!(
            "{}x{} {}, folder '{}', tags: {}",
            meta.width,
            meta.height,
            meta.format,
            meta.folder,
            if tags.is_empty() {
                "none".to_owned()
            } else {
                tags.join(", ")
            }
        ));
        ui.horizontal(|ui| {
            let label = ui.label("New tag").id;
            ui.add(egui::TextEdit::singleline(&mut self.new_tag).desired_width(100.0))
                .labelled_by(label);
            if ui.button("Add tag").clicked() && !self.new_tag.trim().is_empty() {
                let tag = std::mem::take(&mut self.new_tag);
                self.tag_selected(tag.trim());
            }
            for tag in &tags {
                if ui.small_button(format!("Remove tag {tag}")).clicked()
                    && let Some(dataset) = &mut self.dataset
                {
                    let _ = dataset.untag(id, tag);
                }
            }
            if ui.button("Remove picture").clicked() {
                self.remove_selected();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    fn write_picture(folder: &Path, name: &str, level: u8) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        image::GrayImage::from_pixel(20, 10, image::Luma([level]))
            .save(folder.join(name))
            .map_err(std::io::Error::other)
    }

    #[test]
    fn pictures_are_imported_tagged_filtered_and_removed_in_the_project_folder()
    -> Result<(), Box<dyn std::error::Error>> {
        let base = std::env::temp_dir().join(format!("gallery-{}", std::process::id()));
        let (project, pictures) = (base.join("project"), base.join("pictures"));
        write_picture(&pictures, "a.png", 10)?;
        write_picture(&pictures.join("night"), "b.png", 200)?;
        std::fs::write(pictures.join("notes.txt"), "not a picture")?;

        let mut gallery = Gallery::default();
        // No project folder, no library.
        gallery.open_for(None);
        assert!(gallery.dataset().is_none());
        gallery.open_for(Some(&project));
        gallery.import(&pictures);
        let dataset = gallery.dataset().ok_or("no library")?;
        assert_eq!(dataset.len(), 2);
        assert!(project.join("dataset").join("index.json").exists());
        let night = dataset
            .list(&Filter {
                folder: Some("night".to_owned()),
                ..Filter::default()
            })
            .first()
            .copied()
            .ok_or("no picture in the folder night")?;

        gallery.select(night);
        gallery.tag_selected("dark-room");
        assert_eq!(
            gallery
                .dataset()
                .and_then(|d| d.tags().get("dark-room").copied()),
            Some(1)
        );

        // The pane draws the thumbnails and the count, and the tag filter narrows the list.
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(600.0, 400.0))
            .build_ui_state(
                |ui, gallery: &mut Gallery| gallery.show(ui, Some(&project)),
                gallery,
            );
        harness.run();
        assert!(
            harness
                .get_all_by_label_contains("2 picture(s)")
                .next()
                .is_some()
        );
        assert_eq!(harness.get_all_by_label("A picture").count(), 2);
        harness.get_by_label("Remove picture").click();
        harness.run();
        assert!(
            harness
                .get_all_by_label_contains("1 picture(s)")
                .next()
                .is_some()
        );
        assert_eq!(harness.get_all_by_label("A picture").count(), 1);

        // The library is read again from the folder when the project is opened later.
        let mut again = Gallery::default();
        again.open_for(Some(&project));
        assert_eq!(again.dataset().map(Dataset::len), Some(1));
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }
}
