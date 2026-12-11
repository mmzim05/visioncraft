//! The film strip: small pictures of the test pictures of a camera, to pick the one it reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;

/// The height of a thumbnail on the strip, in points.
const HEIGHT: f32 = 64.0;

/// What the user chose on the strip.
pub(crate) enum Pick {
    /// This picture, and no other.
    One(PathBuf),
    /// All the pictures again, one after the other.
    All,
}

/// The thumbnails of one folder, made on a thread so a folder of large pictures does not stop the
/// window.
#[derive(Default)]
pub(crate) struct FilmStrip {
    folder: Option<PathBuf>,
    files: Vec<PathBuf>,
    incoming: Option<Receiver<(PathBuf, egui::ColorImage)>>,
    thumbs: BTreeMap<PathBuf, egui::TextureHandle>,
}

impl FilmStrip {
    /// Lists the pictures of `folder` and starts making their thumbnails. Does nothing when the
    /// strip already shows this folder.
    fn open(&mut self, ctx: &egui::Context, folder: Option<&Path>) {
        if self.folder.as_deref() == folder {
            return;
        }
        self.folder = folder.map(Path::to_path_buf);
        self.files = folder
            .and_then(|folder| driver_file_camera::images_in(folder).ok())
            .unwrap_or_default();
        self.thumbs.clear();
        self.incoming = None;
        if self.files.is_empty() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        let (files, ctx) = (self.files.clone(), ctx.clone());
        std::thread::spawn(move || {
            for file in files {
                let Ok(picture) = image::open(&file) else {
                    continue;
                };
                let small = picture.thumbnail(u32::MAX, HEIGHT as u32 * 2).to_rgba8();
                let size = [small.width() as usize, small.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw());
                // The window may have closed or moved to another folder by now.
                if send.send((file, color)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.incoming = Some(receive);
    }

    fn take_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(receive) = &self.incoming else {
            return;
        };
        loop {
            match receive.try_recv() {
                Ok((file, color)) => {
                    let name = format!("film-{}", file.display());
                    let texture = ctx.load_texture(name, color, egui::TextureOptions::LINEAR);
                    self.thumbs.insert(file, texture);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.incoming = None;
                    return;
                }
            }
        }
    }

    /// Draws the strip for the pictures in `folder`, with `picked` marked. Gives what the user
    /// clicked.
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        folder: Option<&Path>,
        picked: Option<&Path>,
    ) -> Option<Pick> {
        self.open(ui.ctx(), folder);
        self.take_thumbnails(ui.ctx());
        if self.files.is_empty() {
            ui.weak(
                "Pictures of the test folder show here. Select an Acquire node and choose its \
                 test pictures.",
            );
            return None;
        }
        let mut chosen = None;
        ui.horizontal(|ui| {
            if ui
                .selectable_label(picked.is_none(), "All")
                .on_hover_text("Read every picture, one after the other")
                .clicked()
            {
                chosen = Some(Pick::All);
            }
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for file in &self.files {
                        let name = file
                            .file_name()
                            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                        let selected = picked == Some(file.as_path());
                        let response = match self.thumbs.get(file) {
                            Some(texture) => {
                                let size = texture.size_vec2() * (HEIGHT / texture.size_vec2().y);
                                ui.add(
                                    egui::Button::image(
                                        egui::Image::new(texture).fit_to_exact_size(size),
                                    )
                                    .selected(selected),
                                )
                            }
                            None => ui.add_sized(
                                [HEIGHT, HEIGHT],
                                egui::Button::new("...").selected(selected),
                            ),
                        };
                        if response.on_hover_text(name).clicked() {
                            chosen = Some(Pick::One(file.clone()));
                        }
                    }
                });
            });
        });
        chosen
    }
}
