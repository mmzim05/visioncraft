//! The annotation editor: paint the mask of one picture with a brush, boxes or a polygon.
//!
//! The drawing is [`annotate`]; this holds what the person is doing (the tool, the stroke in
//! progress, the undo steps) and draws the picture with its mask over it. The mouse methods take
//! picture pixels, so tests can drive an annotator without a window.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use image::{GrayImage, Luma};

/// What the mouse does on the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Paints the thing.
    Brush,
    /// Paints the background.
    Eraser,
    /// Drag a box over the thing.
    Box,
    /// Click the corners, then finish.
    Polygon,
}

impl Tool {
    const ALL: [Self; 4] = [Self::Brush, Self::Eraser, Self::Box, Self::Polygon];

    const fn name(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Eraser => "Eraser",
            Self::Box => "Box",
            Self::Polygon => "Polygon",
        }
    }
}

/// How many undo steps are kept.
const UNDO: usize = 30;

/// One picture and its mask being edited.
pub struct Annotator {
    /// The name the picture and its mask are paired by.
    pub name: String,
    picture: image::RgbaImage,
    mask: GrayImage,
    /// The tool in use.
    pub tool: Tool,
    /// The brush radius in picture pixels.
    pub radius: f32,
    undo: Vec<GrayImage>,
    anchor: Option<(f32, f32)>,
    last: Option<(f32, f32)>,
    corners: Vec<(f32, f32)>,
    texture: Option<egui::TextureHandle>,
    dirty: bool,
}

impl Annotator {
    /// Edits `mask` (or an empty one) over `picture`.
    #[must_use]
    pub fn new(name: String, picture: image::RgbaImage, mask: Option<GrayImage>) -> Self {
        let mask = mask
            .filter(|mask| mask.dimensions() == picture.dimensions())
            .unwrap_or_else(|| GrayImage::from_pixel(picture.width(), picture.height(), Luma([0])));
        Self {
            name,
            picture,
            mask,
            tool: Tool::Brush,
            radius: 6.0,
            undo: Vec::new(),
            anchor: None,
            last: None,
            corners: Vec::new(),
            texture: None,
            dirty: true,
        }
    }

    /// The mask as it is now.
    #[cfg(test)]
    #[must_use]
    pub const fn mask(&self) -> &GrayImage {
        &self.mask
    }

    /// The corners of the polygon being clicked.
    #[cfg(test)]
    #[must_use]
    pub fn corners(&self) -> &[(f32, f32)] {
        &self.corners
    }

    fn remember(&mut self) {
        if self.undo.len() == UNDO {
            self.undo.remove(0);
        }
        self.undo.push(self.mask.clone());
    }

    /// The button goes down at picture pixel `at`.
    pub fn press(&mut self, at: (f32, f32)) {
        match self.tool {
            Tool::Brush | Tool::Eraser => {
                self.remember();
                annotate::stroke(
                    &mut self.mask,
                    at,
                    at,
                    self.radius,
                    self.tool == Tool::Brush,
                );
                self.last = Some(at);
                self.dirty = true;
            }
            Tool::Box => self.anchor = Some(at),
            Tool::Polygon => self.corners.push(at),
        }
    }

    /// The mouse moves with the button down.
    pub fn drag(&mut self, at: (f32, f32)) {
        if matches!(self.tool, Tool::Brush | Tool::Eraser)
            && let Some(from) = self.last
        {
            annotate::stroke(
                &mut self.mask,
                from,
                at,
                self.radius,
                self.tool == Tool::Brush,
            );
            self.last = Some(at);
            self.dirty = true;
        }
    }

    /// The button comes up.
    pub fn release(&mut self, at: (f32, f32)) {
        self.last = None;
        if let Some(from) = self.anchor.take() {
            self.remember();
            annotate::fill_rect(&mut self.mask, from, at, true);
            self.dirty = true;
        }
    }

    /// Fills the polygon of the clicked corners.
    pub fn finish_polygon(&mut self) {
        if self.corners.len() >= 3 {
            self.remember();
            annotate::fill_polygon(&mut self.mask, &self.corners, true);
            self.dirty = true;
        }
        self.corners.clear();
    }

    /// Takes back the last stroke, box or polygon.
    pub fn undo(&mut self) {
        if let Some(before) = self.undo.pop() {
            self.mask = before;
            self.dirty = true;
        }
    }

    /// Empties the mask.
    pub fn clear(&mut self) {
        self.remember();
        self.mask = GrayImage::from_pixel(self.mask.width(), self.mask.height(), Luma([0]));
        self.dirty = true;
    }

    /// The mask as a PNG file.
    ///
    /// # Errors
    ///
    /// The picture cannot be encoded.
    pub fn mask_png(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut bytes),
            self.mask.as_raw(),
            self.mask.width(),
            self.mask.height(),
            image::ExtendedColorType::L8,
        )
        .map_err(|error| error.to_string())?;
        Ok(bytes)
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if !self.dirty && self.texture.is_some() {
            return;
        }
        // The picture with the mask in red over it.
        let mut shown = self.picture.clone();
        for (pixel, mask) in shown.pixels_mut().zip(self.mask.pixels()) {
            if mask.0[0] > 127 {
                for (channel, red) in pixel.0.iter_mut().take(3).zip([255u16, 0, 0]) {
                    *channel = ((u16::from(*channel) + red) / 2) as u8;
                }
            }
        }
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [shown.width() as usize, shown.height() as usize],
            shown.as_raw(),
        );
        match &mut self.texture {
            Some(texture) => texture.set(color, egui::TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("annotator", color, egui::TextureOptions::NEAREST));
            }
        }
        self.dirty = false;
    }

    /// Draws the tools and the picture. Gives `true` when the person pressed Save.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            for tool in Tool::ALL {
                ui.selectable_value(&mut self.tool, tool, tool.name());
            }
            let label = ui.label("Brush size");
            ui.add(egui::Slider::new(&mut self.radius, 1.0..=60.0))
                .labelled_by(label.id);
            if ui.button("Undo").clicked() {
                self.undo();
            }
            if ui.button("Clear mask").clicked() {
                self.clear();
            }
            if self.tool == Tool::Polygon && ui.button("Finish polygon").clicked() {
                self.finish_polygon();
            }
            save = ui.button("Save mask").clicked();
        });
        self.refresh(ui.ctx());
        let Some(texture) = &self.texture else {
            return save;
        };
        let (width, height) = (self.picture.width() as f32, self.picture.height() as f32);
        let available = ui.available_size();
        let fit = (available.x / width).min(available.y / height).max(0.01);
        let (area, response) = ui.allocate_exact_size(
            Vec2::new(width * fit, height * fit),
            Sense::click_and_drag(),
        );
        ui.painter().image(
            texture.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let to_pixel = |at: Pos2| ((at.x - area.min.x) / fit, (at.y - area.min.y) / fit);
        if let Some(at) = response.interact_pointer_pos().map(to_pixel) {
            if response.drag_started() || (response.clicked() && !response.dragged()) {
                self.press(at);
            } else if response.dragged() {
                self.drag(at);
            }
            if response.drag_stopped() {
                self.release(at);
            } else if response.clicked() && self.tool == Tool::Box {
                self.anchor = None;
            }
        }
        for corner in &self.corners {
            let at = Pos2::new(area.min.x + corner.0 * fit, area.min.y + corner.1 * fit);
            ui.painter().circle_filled(at, 3.0, Color32::YELLOW);
        }
        save
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn annotator() -> Annotator {
        Annotator::new(
            "part.png".to_owned(),
            image::RgbaImage::from_pixel(40, 30, image::Rgba([90, 90, 90, 255])),
            None,
        )
    }

    #[test]
    fn a_stroke_a_box_and_a_polygon_each_change_the_mask_and_undo_takes_them_back() {
        let mut a = annotator();
        a.radius = 2.0;
        a.press((5.0, 5.0));
        a.drag((15.0, 5.0));
        a.release((15.0, 5.0));
        let after_stroke = annotate::area(a.mask());
        assert!(after_stroke > 40, "{after_stroke}");
        a.tool = Tool::Box;
        a.press((20.0, 10.0));
        a.release((30.0, 20.0));
        assert_eq!(annotate::area(a.mask()), after_stroke + 100);
        a.tool = Tool::Polygon;
        for corner in [(2.0, 20.0), (12.0, 20.0), (2.0, 28.0)] {
            a.press(corner);
        }
        assert_eq!(a.corners().len(), 3);
        a.finish_polygon();
        assert!(a.corners().is_empty());
        let all = annotate::area(a.mask());
        assert!(all > after_stroke + 100 + 20, "{all}");
        a.undo();
        assert_eq!(annotate::area(a.mask()), after_stroke + 100);
        a.undo();
        a.undo();
        assert_eq!(annotate::area(a.mask()), 0);
        // Nothing left to take back is not an error.
        a.undo();
    }

    #[test]
    fn the_eraser_paints_the_background_and_the_mask_is_written_as_a_png_of_the_same_size()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut a = annotator();
        a.tool = Tool::Box;
        a.press((0.0, 0.0));
        a.release((40.0, 30.0));
        assert_eq!(annotate::area(a.mask()), 1200);
        a.tool = Tool::Eraser;
        a.radius = 3.0;
        a.press((20.0, 15.0));
        assert!(annotate::area(a.mask()) < 1200);
        let png = a.mask_png()?;
        let back = image::load_from_memory(&png)?.to_luma8();
        assert_eq!(&back, a.mask());
        a.clear();
        assert_eq!(annotate::area(a.mask()), 0);
        Ok(())
    }

    #[test]
    fn a_mask_of_another_size_is_not_used() {
        let a = Annotator::new(
            "x".to_owned(),
            image::RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 0, 255])),
            Some(GrayImage::from_pixel(5, 5, Luma([255]))),
        );
        assert_eq!(annotate::area(a.mask()), 0);
    }
}
