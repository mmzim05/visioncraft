//! The image pane: the last image of a run, with the overlays the tools asked for.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui, Vec2};
use tool_api::{Image, OverlayItem, OverlayRole, OverlayShape, Point, Region};

use crate::theme::Palette;
use studio_core::geometry::{self, HandleEdit, Target};

/// How far the picture is zoomed and moved: zoom 1 fits the picture to the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    zoom: f32,
    /// Where the picture's center is, from the center of the pane, in screen points.
    pan: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

/// The smallest and largest zoom.
const ZOOM_RANGE: (f32, f32) = (0.2, 64.0);

impl View {
    /// Zooms by `factor` so the point under the cursor stays where it is. `cursor` is measured
    /// from the center of the pane.
    fn zoom_about(&mut self, cursor: Vec2, factor: f32) {
        let zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let applied = zoom / self.zoom;
        self.pan = cursor - (cursor - self.pan) * applied;
        self.zoom = zoom;
    }

    /// Zooms around the cursor when the wheel turns over `response`, the way the user set it.
    pub(crate) fn follow_wheel(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        controls: &crate::Controls,
    ) {
        let Some(cursor) = response.hover_pos().filter(|_| response.hovered()) else {
            return;
        };
        // Ctrl and the wheel is a zoom for egui, which takes it out of the scroll.
        let factor = if controls.image_zoom_needs_ctrl() {
            ui.input(|input| input.zoom_delta())
        } else {
            (ui.input(|input| input.smooth_scroll_delta.y) * 0.004).exp()
        };
        if (factor - 1.0).abs() > f32::EPSILON {
            self.zoom_about(cursor - response.rect.center(), factor);
        }
    }

    /// Moves the picture by `delta` screen points.
    pub(crate) fn pan_by(&mut self, delta: Vec2) {
        self.pan += delta;
    }

    /// Where a picture of `size` pixels is in `area`, and how many points a pixel takes.
    pub(crate) fn place(&self, area: Rect, size: Vec2) -> (Rect, f32) {
        let fit = (area.width() / size.x)
            .min(area.height() / size.y)
            .max(0.01);
        let scale = fit * self.zoom;
        (
            Rect::from_center_size(area.center() + self.pan, size * scale),
            scale,
        )
    }
}

/// How much of the overlay the viewer draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Detail {
    /// No overlay, only the picture.
    Off,
    /// What the tools found or measured, and the pass or fail of each result.
    Result,
    /// Everything, including the areas the tools searched in and their helper marks.
    #[default]
    Debug,
}

impl Detail {
    /// Every level, in the order of the selector.
    pub const ALL: [Self; 3] = [Self::Off, Self::Result, Self::Debug];

    /// The name the selector shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Result => "Result",
            Self::Debug => "Debug",
        }
    }

    /// Whether an item of this role is drawn at this level.
    #[must_use]
    pub const fn shows(self, role: OverlayRole) -> bool {
        match self {
            Self::Off => false,
            Self::Result => matches!(
                role,
                OverlayRole::Found | OverlayRole::Pass | OverlayRole::Fail
            ),
            Self::Debug => true,
        }
    }
}

/// The picture and overlays being shown.
#[derive(Default)]
pub struct ImageViewer {
    /// How much of the overlay is drawn.
    pub detail: Detail,
    /// The level chosen for the node on show, which wins over `detail`.
    pub node_detail: Option<Detail>,
    texture: Option<egui::TextureHandle>,
    size: (u32, u32),
    overlay: Vec<OverlayItem>,
    view: View,
    /// The handle being dragged: which target, which handle.
    grab: Option<(usize, usize)>,
    /// The scan the picture comes from.
    pub scan: u64,
}

/// The color of an overlay role. Tools never pick colors; the studio does.
#[must_use]
pub fn role_color(role: OverlayRole) -> Color32 {
    match role {
        OverlayRole::Search => Color32::from_rgb(0xe0, 0xc0, 0x60),
        OverlayRole::Found => Color32::from_rgb(0x6e, 0xe0, 0x9a),
        OverlayRole::Pass => Color32::from_rgb(0x4c, 0xd9, 0x64),
        OverlayRole::Fail => Color32::from_rgb(0xff, 0x5a, 0x5a),
        OverlayRole::Info => Color32::from_rgb(0xb0, 0xc8, 0xff),
    }
}

impl ImageViewer {
    /// Whether there is a picture to show.
    #[must_use]
    pub const fn has_image(&self) -> bool {
        self.texture.is_some()
    }

    /// The level in force: the node's own when it has one, else the global one.
    #[must_use]
    pub fn level(&self) -> Detail {
        self.node_detail.unwrap_or(self.detail)
    }

    /// The overlay items on show.
    #[must_use]
    pub fn overlay(&self) -> &[OverlayItem] {
        &self.overlay
    }

    /// Shows a new picture with its overlays.
    ///
    /// # Errors
    ///
    /// The picture could not be turned into colors (an unsupported format).
    pub fn set(
        &mut self,
        ctx: &egui::Context,
        image: &Image,
        overlay: Vec<OverlayItem>,
        scan: u64,
    ) -> Result<(), tool_api::ToolError> {
        let rgb = vision_toolkit::to_rgb8(image)?;
        let (width, height) = rgb.dimensions();
        self.set_rgb(
            ctx,
            [width as usize, height as usize],
            rgb.as_raw(),
            overlay,
            scan,
        );
        Ok(())
    }

    /// Shows a picture that is already 8-bit RGB (`size` is width and height), such as one a
    /// remote runtime sent.
    pub fn set_rgb(
        &mut self,
        ctx: &egui::Context,
        size: [usize; 2],
        rgb: &[u8],
        overlay: Vec<OverlayItem>,
        scan: u64,
    ) {
        let color = egui::ColorImage::from_rgb(size, rgb);
        let options = egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Linear,
            ..egui::TextureOptions::LINEAR
        };
        match &mut self.texture {
            Some(texture) => texture.set(color, options),
            None => self.texture = Some(ctx.load_texture("run-image", color, options)),
        }
        self.size = (size[0] as u32, size[1] as u32);
        self.overlay = overlay;
        self.scan = scan;
    }

    /// Draws the picture and the overlays over it. The wheel zooms around the cursor, dragging
    /// moves the picture and a double click fits it to the pane again. The `targets` are the
    /// geometry parameters of the selected node: they are drawn with handles, and dragging a handle
    /// returns the edit instead of moving the picture.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        targets: &[Target],
        controls: &crate::Controls,
    ) -> Option<HandleEdit> {
        let Some(texture) = &self.texture else {
            ui.colored_label(palette.muted, "Run the program to see its image here.");
            return None;
        };
        let texture_id = texture.id();
        let (area, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        self.view.follow_wheel(ui, &response, controls);
        let (rect, scale) = self.view.place(area, Vec2::new(width, height));
        let to_screen = |point: Point| {
            Pos2::new(
                rect.min.x + point.x as f32 * scale,
                rect.min.y + point.y as f32 * scale,
            )
        };
        let to_image = |pos: Pos2| {
            Point::new(
                f64::from((pos.x - rect.min.x) / scale),
                f64::from((pos.y - rect.min.y) / scale),
            )
        };
        let mut edit = None;
        // A drag starts a few points after the press: look for the handle where the press was.
        if response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
        {
            self.grab = nearest_handle(targets, pos, &to_screen);
        }
        if response.dragged() {
            match (self.grab, response.interact_pointer_pos()) {
                (Some((target, handle)), Some(pos)) if target < targets.len() => {
                    edit = Some(HandleEdit {
                        param: targets[target].param.clone(),
                        handle,
                        to: to_image(pos),
                    });
                }
                (Some(_), _) => {}
                (None, _) => {}
            }
        }
        if response.dragged_by(controls.image_pan_button().as_pointer()) && self.grab.is_none() {
            self.view.pan_by(response.drag_delta());
        }
        if response.drag_stopped() {
            self.grab = None;
        }
        if response.double_clicked() {
            self.view = View::default();
        }
        let painter = ui.painter().with_clip_rect(area);
        painter.image(
            texture_id,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        for item in self
            .overlay
            .iter()
            .filter(|item| self.level().shows(item.role))
        {
            draw(&painter, item, &to_screen);
        }
        for (index, target) in targets.iter().enumerate() {
            if let Some(shape) = geometry::shape(&target.value) {
                let item = OverlayItem {
                    role: OverlayRole::Search,
                    shape,
                };
                draw(&painter, &item, &to_screen);
            }
            for (handle, point) in geometry::handles(&target.value).into_iter().enumerate() {
                let held = self.grab == Some((index, handle));
                let size = if held { 11.0 } else { 8.0 };
                let square = Rect::from_center_size(to_screen(point), Vec2::splat(size));
                painter.rect_filled(square, 1.0, role_color(OverlayRole::Search));
                painter.rect_stroke(
                    square,
                    1.0,
                    Stroke::new(1.0, Color32::BLACK),
                    egui::StrokeKind::Outside,
                );
            }
        }
        // The pixel under the cursor, for reading positions off the picture.
        if let Some(cursor) = response.hover_pos() {
            let (x, y) = (
                (cursor.x - rect.min.x) / scale,
                (cursor.y - rect.min.y) / scale,
            );
            if x >= 0.0 && y >= 0.0 && x < width && y < height {
                painter.text(
                    area.left_bottom() + Vec2::new(6.0, -6.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("x {} y {}   zoom {:.0}%", x as u32, y as u32, scale * 100.0),
                    egui::FontId::monospace(12.0),
                    palette.muted,
                );
            }
        }
        edit
    }

    /// The zoom, 1 being the picture fitted to the pane.
    #[must_use]
    pub const fn zoom(&self) -> f32 {
        self.view.zoom
    }
}

/// The handle within reach of a click, the nearest one.
fn nearest_handle(
    targets: &[Target],
    pos: Pos2,
    to_screen: &impl Fn(Point) -> Pos2,
) -> Option<(usize, usize)> {
    const REACH: f32 = 10.0;
    let mut best: Option<(f32, (usize, usize))> = None;
    for (target, found) in targets.iter().enumerate() {
        for (handle, point) in geometry::handles(&found.value).into_iter().enumerate() {
            let distance = to_screen(point).distance(pos);
            if distance <= REACH && best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, (target, handle)));
            }
        }
    }
    best.map(|(_, which)| which)
}

fn draw(painter: &egui::Painter, item: &OverlayItem, to_screen: &impl Fn(Point) -> Pos2) {
    let color = role_color(item.role);
    let stroke = Stroke::new(1.5, color);
    match &item.shape {
        OverlayShape::Point(point) => {
            painter.circle_stroke(to_screen(*point), 4.0, stroke);
        }
        OverlayShape::Line(line) => {
            painter.line_segment([to_screen(line.a), to_screen(line.b)], stroke);
        }
        OverlayShape::Circle(circle) => {
            let center = to_screen(circle.center);
            let edge = to_screen(Point::new(circle.center.x + circle.radius, circle.center.y));
            painter.circle_stroke(center, (edge.x - center.x).abs(), stroke);
        }
        OverlayShape::Region(region) => draw_region(painter, region, stroke, to_screen),
        OverlayShape::Text { at, text } => {
            painter.text(
                to_screen(*at),
                egui::Align2::LEFT_BOTTOM,
                text,
                egui::FontId::proportional(13.0),
                color,
            );
        }
    }
}

fn draw_region(
    painter: &egui::Painter,
    region: &Region,
    stroke: Stroke,
    to_screen: &impl Fn(Point) -> Pos2,
) {
    let closed = |points: Vec<Pos2>| {
        painter.add(egui::Shape::closed_line(points, stroke));
    };
    match region {
        Region::Rect(rect) => closed(rect.corners().iter().map(|p| to_screen(*p)).collect()),
        Region::Ellipse(ellipse) => {
            let (sin, cos) = ellipse.angle_deg.to_radians().sin_cos();
            let points = (0..48)
                .map(|step| {
                    let angle = std::f64::consts::TAU * f64::from(step) / 48.0;
                    let (x, y) = (
                        ellipse.radius_x * angle.cos(),
                        ellipse.radius_y * angle.sin(),
                    );
                    to_screen(Point::new(
                        ellipse.center.x + x * cos - y * sin,
                        ellipse.center.y + x * sin + y * cos,
                    ))
                })
                .collect();
            closed(points);
        }
        Region::Ring {
            center,
            inner_radius,
            outer_radius,
        } => {
            let middle = to_screen(*center);
            for radius in [inner_radius, outer_radius] {
                let edge = to_screen(Point::new(center.x + radius, center.y));
                painter.circle_stroke(middle, (edge.x - middle.x).abs(), stroke);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_point_under_the_cursor_where_it_is() {
        let mut view = View::default();
        let cursor = Vec2::new(40.0, -10.0);
        // The picture point under the cursor, in picture units at zoom 1.
        let before = (cursor - view.pan) / view.zoom;
        view.zoom_about(cursor, 2.0);
        view.zoom_about(cursor, 1.5);
        let after = (cursor - view.pan) / view.zoom;
        assert!((before - after).length() < 1e-4, "{before:?} {after:?}");
        assert!((view.zoom - 3.0).abs() < 1e-5);
    }

    #[test]
    fn the_zoom_stops_at_its_limits() {
        let mut view = View::default();
        view.zoom_about(Vec2::ZERO, 1e9);
        assert_eq!(view.zoom, ZOOM_RANGE.1);
        view.zoom_about(Vec2::ZERO, 1e-9);
        assert_eq!(view.zoom, ZOOM_RANGE.0);
    }

    #[test]
    fn the_detail_level_decides_which_overlay_roles_are_drawn() {
        let roles = [
            OverlayRole::Search,
            OverlayRole::Found,
            OverlayRole::Pass,
            OverlayRole::Fail,
            OverlayRole::Info,
        ];
        let shown = |level: Detail| roles.map(|role| level.shows(role));
        assert_eq!(shown(Detail::Off), [false; 5]);
        assert_eq!(shown(Detail::Result), [false, true, true, true, false]);
        assert_eq!(shown(Detail::Debug), [true; 5]);
    }

    #[test]
    fn a_level_chosen_for_the_node_wins_over_the_global_one() {
        let mut viewer = ImageViewer::default();
        assert_eq!(viewer.level(), Detail::Debug);
        viewer.detail = Detail::Result;
        assert_eq!(viewer.level(), Detail::Result);
        viewer.node_detail = Some(Detail::Off);
        assert_eq!(viewer.level(), Detail::Off);
    }
}
