//! The image pane: the last image of a run, with the overlays the tools asked for.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui, Vec2};
use tool_api::{Image, OverlayItem, OverlayRole, OverlayShape, Point, Region};

use crate::theme::Palette;

/// The picture and overlays being shown.
#[derive(Default)]
pub struct ImageViewer {
    texture: Option<egui::TextureHandle>,
    size: (u32, u32),
    overlay: Vec<OverlayItem>,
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
            Some(texture) => texture.set(color, egui::TextureOptions::LINEAR),
            None => {
                self.texture =
                    Some(ctx.load_texture("run-image", color, egui::TextureOptions::LINEAR));
            }
        }
        self.size = (width, height);
        self.overlay = overlay;
        self.scan = scan;
        Ok(())
    }

    /// Draws the picture, fitted to the pane, and the overlays over it.
    pub fn show(&self, ui: &mut Ui, palette: &Palette) {
        let Some(texture) = &self.texture else {
            ui.colored_label(palette.muted, "Run the program to see its image here.");
            return;
        };
        let available = ui.available_size();
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let scale = (available.x / width).min(available.y / height).max(0.01);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width * scale, height * scale),
            egui::Sense::hover(),
        );
        ui.painter().image(
            texture.id(),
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
        let painter = ui.painter().with_clip_rect(rect);
        for item in &self.overlay {
            draw(&painter, item, &to_screen);
        }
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
