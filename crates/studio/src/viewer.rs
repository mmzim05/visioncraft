//! The image pane: the last image of a run, with the overlays the tools asked for.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui, Vec2};
use tool_api::{Image, OverlayItem, OverlayRole, OverlayShape, Point, Region};

use crate::theme::Palette;

/// How far the picture is zoomed and moved: zoom 1 fits the picture to the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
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
}

/// The picture and overlays being shown.
#[derive(Default)]
pub struct ImageViewer {
    texture: Option<egui::TextureHandle>,
    size: (u32, u32),
    overlay: Vec<OverlayItem>,
    view: View,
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
        let rgba = vision_ops::to_rgb8(image)?;
        let (width, height) = rgba.dimensions();
        let color = egui::ColorImage::from_rgb([width as usize, height as usize], rgba.as_raw());
        match &mut self.texture {
            Some(texture) => texture.set(
                color,
                egui::TextureOptions {
                    magnification: egui::TextureFilter::Nearest,
                    minification: egui::TextureFilter::Linear,
                    ..egui::TextureOptions::LINEAR
                },
            ),
            None => {
                self.texture = Some(ctx.load_texture(
                    "run-image",
                    color,
                    egui::TextureOptions {
                        magnification: egui::TextureFilter::Nearest,
                        minification: egui::TextureFilter::Linear,
                        ..egui::TextureOptions::LINEAR
                    },
                ));
            }
        }
        self.size = (width, height);
        self.overlay = overlay;
        self.scan = scan;
        Ok(())
    }

    /// Draws the picture and the overlays over it. The wheel zooms around the cursor, dragging
    /// moves the picture and a double click fits it to the pane again.
    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) {
        let Some(texture) = &self.texture else {
            ui.colored_label(palette.muted, "Run the program to see its image here.");
            return;
        };
        let texture_id = texture.id();
        let (area, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let fit = (area.width() / width).min(area.height() / height).max(0.01);
        if response.hovered() {
            let wheel = ui.input(|input| input.smooth_scroll_delta.y);
            if wheel != 0.0
                && let Some(cursor) = response.hover_pos()
            {
                self.view
                    .zoom_about(cursor - area.center(), (wheel * 0.004).exp());
            }
        }
        if response.dragged() {
            self.view.pan += response.drag_delta();
        }
        if response.double_clicked() {
            self.view = View::default();
        }
        let scale = fit * self.view.zoom;
        let rect = Rect::from_center_size(
            area.center() + self.view.pan,
            Vec2::new(width * scale, height * scale),
        );
        let painter = ui.painter().with_clip_rect(area);
        painter.image(
            texture_id,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let to_screen = |point: Point| {
            Pos2::new(
                rect.min.x + point.x as f32 * scale,
                rect.min.y + point.y as f32 * scale,
            )
        };
        for item in &self.overlay {
            draw(&painter, item, &to_screen);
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
    }

    /// The zoom, 1 being the picture fitted to the pane.
    #[must_use]
    pub const fn zoom(&self) -> f32 {
        self.view.zoom
    }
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
        Region::Polygon(points) => closed(points.iter().map(|p| to_screen(*p)).collect()),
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
}
