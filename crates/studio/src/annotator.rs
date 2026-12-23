//! The annotation editor: paint the mask of one picture with a brush, boxes or a polygon, and
//! draw labelled boxes around things or around the characters of a line.
//!
//! The drawing is [`annotate`]; this holds what the person is doing (the tool, the stroke in
//! progress, the undo steps) and draws the picture with its mask and boxes over it. The mouse methods take
//! picture pixels, so tests can drive an annotator without a window.

use dataset::LabelBox;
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
    /// Drag a box that carries a label. It does not change the mask.
    LabelBox,
}

impl Tool {
    const ALL: [Self; 5] = [
        Self::Brush,
        Self::Eraser,
        Self::Box,
        Self::Polygon,
        Self::LabelBox,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Eraser => "Eraser",
            Self::Box => "Box",
            Self::Polygon => "Polygon",
            Self::LabelBox => "Labelled box",
        }
    }
}

/// How many undo steps are kept.
const UNDO: usize = 30;

/// What an undo brings back.
enum Step {
    Mask(GrayImage),
    /// The boxes, and the label as it was typed.
    Boxes(Vec<LabelBox>, String),
}

/// One picture, its mask and its boxes being edited.
pub struct Annotator {
    /// The name the picture and its mask are paired by.
    pub name: String,
    picture: image::RgbaImage,
    mask: GrayImage,
    /// The tool in use.
    pub tool: Tool,
    /// The brush radius in picture pixels.
    pub radius: f32,
    /// The boxes drawn on the picture.
    boxes: Vec<LabelBox>,
    /// The label the next box gets.
    pub label: String,
    /// Whether the label is a line of text, of which each box takes the next character.
    pub by_character: bool,
    undo: Vec<Step>,
    anchor: Option<(f32, f32)>,
    last: Option<(f32, f32)>,
    corners: Vec<(f32, f32)>,
    view: crate::viewer::View,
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
            boxes: Vec::new(),
            label: String::new(),
            by_character: false,
            undo: Vec::new(),
            anchor: None,
            last: None,
            corners: Vec::new(),
            view: crate::viewer::View::default(),
            texture: None,
            dirty: true,
        }
    }

    /// The same with the boxes the picture already has. On a picture of a line of text, `line` is
    /// what it says: each new box then takes the next character.
    #[must_use]
    pub fn with_boxes(mut self, boxes: Vec<LabelBox>, line: Option<String>) -> Self {
        if let Some(line) = line {
            self.by_character = true;
            self.tool = Tool::LabelBox;
            if boxes.is_empty() {
                self.label = line;
            }
        }
        self.boxes = boxes;
        self
    }

    /// The boxes as they are now.
    #[must_use]
    pub fn boxes(&self) -> &[LabelBox] {
        &self.boxes
    }

    /// The mask as it is now.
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

    fn remember(&mut self, step: Step) {
        if self.undo.len() == UNDO {
            self.undo.remove(0);
        }
        self.undo.push(step);
    }

    fn remember_mask(&mut self) {
        self.remember(Step::Mask(self.mask.clone()));
    }

    fn remember_boxes(&mut self) {
        self.remember(Step::Boxes(self.boxes.clone(), self.label.clone()));
    }

    /// Adds a box between two opposite corners, with the label that is typed. A box without a
    /// label, or with no whole pixel inside the picture, is not added.
    fn add_box(&mut self, a: (f32, f32), b: (f32, f32)) {
        let (width, height) = (self.picture.width() as f32, self.picture.height() as f32);
        let span = |a: f32, b: f32, end: f32| {
            let (low, high) = (a.min(b), a.max(b));
            (
                low.clamp(0.0, end).round() as u32,
                high.clamp(0.0, end).round() as u32,
            )
        };
        let ((left, right), (top, bottom)) = (span(a.0, b.0, width), span(a.1, b.1, height));
        if left == right || top == bottom {
            return;
        }
        let (label, rest) = if self.by_character {
            let mut letters = self.label.trim_start().chars();
            let first: String = letters.next().into_iter().collect();
            (first, letters.collect())
        } else {
            (self.label.trim().to_owned(), self.label.clone())
        };
        if label.is_empty() {
            return;
        }
        self.remember_boxes();
        self.label = rest;
        self.boxes.push(LabelBox {
            label,
            left,
            top,
            right,
            bottom,
        });
    }

    /// Takes a box away.
    pub fn remove_box(&mut self, index: usize) {
        if index < self.boxes.len() {
            self.remember_boxes();
            self.boxes.remove(index);
        }
    }

    /// The button goes down at picture pixel `at`.
    pub fn press(&mut self, at: (f32, f32)) {
        match self.tool {
            Tool::Brush | Tool::Eraser => {
                self.remember_mask();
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
            Tool::Box | Tool::LabelBox => self.anchor = Some(at),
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
            if self.tool == Tool::LabelBox {
                self.add_box(from, at);
                return;
            }
            self.remember_mask();
            annotate::fill_rect(&mut self.mask, from, at, true);
            self.dirty = true;
        }
    }

    /// Fills the polygon of the clicked corners.
    pub fn finish_polygon(&mut self) {
        if self.corners.len() >= 3 {
            self.remember_mask();
            annotate::fill_polygon(&mut self.mask, &self.corners, true);
            self.dirty = true;
        }
        self.corners.clear();
    }

    /// Takes back the last stroke, box or polygon.
    pub fn undo(&mut self) {
        match self.undo.pop() {
            Some(Step::Mask(before)) => {
                self.mask = before;
                self.dirty = true;
            }
            Some(Step::Boxes(boxes, label)) => {
                self.boxes = boxes;
                self.label = label;
            }
            None => {}
        }
    }

    /// Empties the mask.
    pub fn clear(&mut self) {
        self.remember_mask();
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

    /// Draws the tools and the picture. The wheel zooms as in the image pane; the button that
    /// moves the picture there moves it here, or the middle button when that one draws. Gives
    /// `true` when the person pressed Save.
    pub fn show(&mut self, ui: &mut egui::Ui, controls: &crate::Controls) -> bool {
        let mut save = false;
        let pan = match controls.image_pan_button().as_pointer() {
            egui::PointerButton::Primary => egui::PointerButton::Middle,
            other => other,
        };
        ui.horizontal_wrapped(|ui| {
            for tool in Tool::ALL {
                if ui
                    .selectable_label(self.tool == tool, tool.name())
                    .clicked()
                {
                    self.tool = tool;
                    self.anchor = None;
                }
            }
            if matches!(self.tool, Tool::Brush | Tool::Eraser) {
                let label = ui.label("Brush size");
                ui.add(egui::Slider::new(&mut self.radius, 1.0..=60.0))
                    .labelled_by(label.id);
            }
            if ui.button("Undo").clicked() {
                self.undo();
            }
            if ui.button("Clear mask").clicked() {
                self.clear();
            }
            if self.tool == Tool::Polygon && ui.button("Finish polygon").clicked() {
                self.finish_polygon();
            }
            if ui
                .button("Fit")
                .on_hover_text("Show the whole picture again")
                .clicked()
            {
                self.view = crate::viewer::View::default();
            }
            save = ui.button("Save").clicked();
        });
        if self.tool == Tool::LabelBox {
            self.show_boxes(ui);
        }
        self.refresh(ui.ctx());
        self.show_picture(ui, controls, pan);
        save
    }

    /// The label of the next box, and the boxes there are.
    fn show_boxes(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Label").id;
            ui.add(egui::TextEdit::singleline(&mut self.label).desired_width(140.0))
                .labelled_by(label);
            ui.checkbox(&mut self.by_character, "One character per box")
                .on_hover_text("Each box takes the next character of the label");
        });
        // One row of a fixed height, so the picture does not move when a box is added.
        let mut remove = None;
        let height = ui.spacing().interact_size.y + ui.spacing().scroll.bar_width;
        ui.allocate_ui(Vec2::new(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.boxes.is_empty() {
                        ui.weak("Type a label, then drag a box around the thing.");
                    }
                    for (index, one) in self.boxes.iter().enumerate() {
                        if ui.button(format!("Remove box {}", one.label)).clicked() {
                            remove = Some(index);
                        }
                    }
                });
            });
        });
        if let Some(index) = remove {
            self.remove_box(index);
        }
    }

    fn show_picture(
        &mut self,
        ui: &mut egui::Ui,
        controls: &crate::Controls,
        pan: egui::PointerButton,
    ) {
        let Some(texture) = self.texture.as_ref().map(egui::TextureHandle::id) else {
            return;
        };
        let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.view.follow_wheel(ui, &response, controls);
        if response.dragged_by(pan) {
            self.view.pan_by(response.drag_delta());
        }
        let size = Vec2::new(self.picture.width() as f32, self.picture.height() as f32);
        let (place, scale) = self.view.place(area, size);
        let to_pixel = |at: Pos2| ((at.x - place.min.x) / scale, (at.y - place.min.y) / scale);
        let to_screen = |(x, y): (f32, f32)| place.min + Vec2::new(x, y) * scale;
        let draw = egui::PointerButton::Primary;
        let pointer = response.interact_pointer_pos();
        if let Some(at) = pointer.map(to_pixel) {
            if response.drag_started_by(draw) {
                // The drag is known a few points after the press: start where the press was.
                let origin = ui.input(|input| input.pointer.press_origin());
                self.press(origin.map_or(at, to_pixel));
            }
            if response.dragged_by(draw) {
                self.drag(at);
            }
            if response.drag_stopped_by(draw) {
                self.release(at);
            } else if response.clicked_by(draw) && !matches!(self.tool, Tool::Box | Tool::LabelBox)
            {
                self.press(at);
                self.release(at);
            }
        }
        let painter = ui.painter().with_clip_rect(area);
        painter.image(
            texture,
            place,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let line = egui::Stroke::new(1.5, Color32::YELLOW);
        let outline = |a: (f32, f32), b: (f32, f32)| {
            let rect = Rect::from_two_pos(to_screen(a), to_screen(b));
            painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Middle);
            rect
        };
        for one in &self.boxes {
            let rect = outline(
                (one.left as f32, one.top as f32),
                (one.right as f32, one.bottom as f32),
            );
            painter.text(
                rect.left_top(),
                egui::Align2::LEFT_BOTTOM,
                &one.label,
                egui::FontId::proportional(13.0),
                Color32::YELLOW,
            );
        }
        if let (Some(from), Some(at)) = (self.anchor, pointer) {
            outline(from, to_pixel(at));
        }
        for corner in &self.corners {
            painter.circle_filled(to_screen(*corner), 3.0, Color32::YELLOW);
        }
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

    #[test]
    fn labelled_boxes_take_the_label_or_the_next_character_and_undo_gives_it_back() {
        let mut a = annotator();
        a.tool = Tool::LabelBox;
        let drag = |a: &mut Annotator, from: (f32, f32), to: (f32, f32)| {
            a.press(from);
            a.drag(to);
            a.release(to);
        };
        // Without a label there is no box, and a box never touches the mask.
        drag(&mut a, (2.0, 2.0), (10.0, 10.0));
        assert!(a.boxes().is_empty());
        a.label = "nut".to_owned();
        drag(&mut a, (10.0, 10.0), (2.0, 4.0));
        drag(&mut a, (30.0, 20.0), (99.0, 99.0));
        let edges = |one: &LabelBox| [one.left, one.top, one.right, one.bottom];
        assert_eq!(a.boxes()[0].label, "nut");
        assert_eq!(edges(&a.boxes()[0]), [2, 4, 10, 10]);
        assert_eq!(edges(&a.boxes()[1]), [30, 20, 40, 30]);
        assert_eq!(annotate::area(a.mask()), 0);
        a.remove_box(0);
        assert_eq!(a.boxes().len(), 1);
        a.undo();
        assert_eq!(a.boxes().len(), 2);
        // A line of text gives its characters one by one, spaces left out.
        let mut a = annotator().with_boxes(Vec::new(), Some("A 7".to_owned()));
        for left in [1.0, 11.0, 21.0] {
            drag(&mut a, (left, 1.0), (left + 8.0, 20.0));
        }
        let labels = |a: &Annotator| -> Vec<String> {
            a.boxes().iter().map(|one| one.label.clone()).collect()
        };
        assert_eq!(labels(&a), ["A", "7"]);
        a.undo();
        assert_eq!(labels(&a), ["A"]);
        drag(&mut a, (11.0, 1.0), (19.0, 20.0));
        assert_eq!(labels(&a), ["A", "7"]);
    }

    #[test]
    fn a_box_drawn_after_zoom_and_pan_lands_on_the_pixels_under_the_mouse() {
        use eframe::egui::{Event, Modifiers, PointerButton, pos2};
        // The picture is 40 by 30; the window leaves it a wide area.
        let mut start = annotator();
        start.tool = Tool::LabelBox;
        start.label = "nut".to_owned();
        let controls = crate::Controls::default();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(500.0, 420.0))
            .build_ui_state(
                move |ui, a: &mut Annotator| {
                    a.show(ui, &controls);
                },
                start,
            );
        harness.run();
        let drag = |harness: &mut egui_kittest::Harness<'_, Annotator>, button, from, to| {
            harness.event(Event::PointerMoved(from));
            harness.run();
            for (pos, pressed) in [(from, true), (to, false)] {
                harness.event(Event::PointerMoved(pos));
                harness.run();
                harness.event(Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
                harness.run();
            }
        };
        let width = |a: &Annotator, index: usize| a.boxes()[index].right - a.boxes()[index].left;
        let (from, to) = (pos2(200.0, 200.0), pos2(300.0, 260.0));
        drag(&mut harness, PointerButton::Primary, from, to);
        let first = harness.state().boxes()[0].clone();
        // The middle button moves the picture: the same drag, moved along, gives the same box.
        let by = Vec2::new(40.0, 30.0);
        drag(&mut harness, PointerButton::Middle, from, from + by);
        assert_eq!(harness.state().boxes().len(), 1);
        drag(&mut harness, PointerButton::Primary, from + by, to + by);
        assert_eq!(harness.state().boxes()[1], first);
        // Zoomed in, the same drag covers fewer pixels.
        harness.event(Event::PointerMoved(from));
        harness.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 250.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        harness.run();
        drag(&mut harness, PointerButton::Primary, from, to);
        assert!(width(harness.state(), 2) * 2 <= width(harness.state(), 1) + 1);
    }
}
