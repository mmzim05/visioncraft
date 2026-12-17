//! Render overlay: burns an overlay into an image, so the drawing can be saved, sent or measured.
//!
//! Pixel centers are at half-integers (pixel edges are whole numbers), like everywhere in
//! VisionCraft. Lines, circles and outlines are anti-aliased: a pixel is covered by how far its
//! center is from the shape's line, compared with half the line width, over a one-pixel edge.
//! Text is the 8 x 8 pixel font of the `font8x8` crate (ASCII only) scaled by whole numbers.
//!
//! This is the one pixel tool that works on the host: it needs the image on the CPU, and it is
//! made to run at the end of a program.

use std::sync::Arc;

use tool_api::{
    Descriptor, DrawnItem, FnTool, Image, Layout, OverlayShape, Params, Point, PortSpec, PortType,
    Region, Tool, ToolError, ToolOutput, Value, Values,
};
use vision_toolkit::to_rgb8;

/// The tool id.
pub const ID: &str = "vision.render-overlay";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Render overlay".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["burn", "draw", "annotate", "flatten", "stamp", "merge"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::required("overlay", PortType::Overlay),
        ],
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: Vec::new(),
        sheet: Vec::new(),
        changelog: "First version. Draws every shape of the overlay into a copy of the image, \
                    in order, with its color, opacity and width. The result is 8-bit RGB (a gray \
                    image becomes RGB). Lines, circles and outlines are anti-aliased; a point \
                    is a cross; text is an 8 by 8 pixel ASCII font scaled to the nearest whole \
                    number of the text height, anchored at its top left corner."
            .to_owned(),
    }
}

/// The color channels of an image in memory, row by row.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Canvas {
    /// Mixes `color` into the pixel at (`x`, `y`) by `amount`, 0 to 1.
    fn mix(&mut self, x: usize, y: usize, color: [u8; 3], amount: f64) {
        if amount <= 0.0 || x >= self.width || y >= self.height {
            return;
        }
        let at = (y * self.width + x) * 3;
        for (channel, target) in self.pixels[at..at + 3].iter_mut().zip(color) {
            let mixed = f64::from(*channel) * (1.0 - amount) + f64::from(target) * amount;
            *channel = mixed.round().clamp(0.0, 255.0) as u8;
        }
    }

    /// Draws everything of `shape` whose coverage is above zero, inside `bounds`
    /// (`left, top, right, bottom` in pixel edges).
    fn paint(
        &mut self,
        item: &DrawnItem,
        bounds: (f64, f64, f64, f64),
        coverage: impl Fn(f64, f64) -> f64,
    ) {
        let clamp = |value: f64, limit: usize| value.clamp(0.0, limit as f64) as usize;
        let (left, top) = (
            clamp(bounds.0.floor(), self.width),
            clamp(bounds.1.floor(), self.height),
        );
        let (right, bottom) = (
            clamp(bounds.2.ceil(), self.width),
            clamp(bounds.3.ceil(), self.height),
        );
        let opacity = item.opacity.clamp(0.0, 1.0);
        for y in top..bottom {
            for x in left..right {
                let amount = coverage(x as f64 + 0.5, y as f64 + 0.5) * opacity;
                self.mix(x, y, item.color, amount);
            }
        }
    }
}

/// How much a pixel is covered by a line of `width` whose distance from the pixel's center is
/// `distance`: full inside half the width, falling to nothing over one pixel.
fn edge(distance: f64, width: f64) -> f64 {
    (width / 2.0 + 0.5 - distance).clamp(0.0, 1.0)
}

fn distance_to_segment(p: (f64, f64), a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_squared = dx * dx + dy * dy;
    let along = if length_squared == 0.0 {
        0.0
    } else {
        (((p.0 - a.x) * dx + (p.1 - a.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    (p.0 - (a.x + along * dx)).hypot(p.1 - (a.y + along * dy))
}

/// The bounds of something up to `reach` around `(left, top, right, bottom)`.
fn grown(bounds: (f64, f64, f64, f64), reach: f64) -> (f64, f64, f64, f64) {
    (
        bounds.0 - reach,
        bounds.1 - reach,
        bounds.2 + reach,
        bounds.3 + reach,
    )
}

fn segments(canvas: &mut Canvas, item: &DrawnItem, lines: &[(Point, Point)]) {
    let width = item.width.max(0.0);
    let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (a, b) in lines {
        left = left.min(a.x.min(b.x));
        top = top.min(a.y.min(b.y));
        right = right.max(a.x.max(b.x));
        bottom = bottom.max(a.y.max(b.y));
    }
    canvas.paint(
        item,
        grown((left, top, right, bottom), width / 2.0 + 1.0),
        |x, y| {
            lines
                .iter()
                .map(|(a, b)| edge(distance_to_segment((x, y), *a, *b), width))
                .fold(0.0, f64::max)
        },
    );
}

fn circle(canvas: &mut Canvas, item: &DrawnItem, center: Point, radius: f64) {
    let width = item.width.max(0.0);
    let reach = radius + width / 2.0 + 1.0;
    let bounds = (
        center.x - reach,
        center.y - reach,
        center.x + reach,
        center.y + reach,
    );
    canvas.paint(item, bounds, |x, y| {
        edge(((x - center.x).hypot(y - center.y) - radius).abs(), width)
    });
}

/// Outline of an ellipse turned by `angle_deg` (clockwise on screen). The distance to the
/// outline is the first-order estimate `(f - 1) / |grad f|` of the ellipse's implicit function.
fn ellipse(
    canvas: &mut Canvas,
    item: &DrawnItem,
    center: Point,
    radii: (f64, f64),
    angle_deg: f64,
) {
    let width = item.width.max(0.0);
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let reach = radii.0.max(radii.1) + width / 2.0 + 1.0;
    let bounds = (
        center.x - reach,
        center.y - reach,
        center.x + reach,
        center.y + reach,
    );
    canvas.paint(item, bounds, |x, y| {
        let (dx, dy) = (x - center.x, y - center.y);
        let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        let f = ((u / radii.0).powi(2) + (v / radii.1).powi(2)).sqrt();
        if f == 0.0 {
            return edge(radii.0.min(radii.1), width);
        }
        let gradient =
            ((u / (radii.0 * radii.0)).powi(2) + (v / (radii.1 * radii.1)).powi(2)).sqrt() / f;
        edge(((f - 1.0) / gradient).abs(), width)
    });
}

fn corners(rect: &tool_api::Rect) -> [Point; 4] {
    let (sin, cos) = rect.angle_deg.to_radians().sin_cos();
    let (hw, hh) = (rect.width / 2.0, rect.height / 2.0);
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(dx, dy)| {
        Point::new(
            rect.center.x + dx * cos - dy * sin,
            rect.center.y + dx * sin + dy * cos,
        )
    })
}

fn glyph(character: char) -> [u8; 8] {
    let code = if character.is_ascii() {
        character as usize
    } else {
        '?' as usize
    };
    font8x8::legacy::BASIC_LEGACY[code]
}

/// Text anchored at its top left corner, one block of `scale` pixels for each pixel of the font.
fn text(canvas: &mut Canvas, item: &DrawnItem, at: Point, text: &str) {
    let scale = (item.width / 8.0).round().max(1.0) as usize;
    let opacity = item.opacity.clamp(0.0, 1.0);
    let (mut column, mut row) = (0_usize, 0_usize);
    for character in text.chars() {
        if character == '\n' {
            column = 0;
            row += 1;
            continue;
        }
        let rows = glyph(character);
        for (glyph_row, bits) in rows.iter().enumerate() {
            for glyph_column in 0..8 {
                if bits >> glyph_column & 1 == 0 {
                    continue;
                }
                let left = at.x + ((column * 8 + glyph_column) * scale) as f64;
                let top = at.y + ((row * 8 + glyph_row) * scale) as f64;
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (x, y) = ((left + dx as f64).round(), (top + dy as f64).round());
                        if x >= 0.0 && y >= 0.0 {
                            canvas.mix(x as usize, y as usize, item.color, opacity);
                        }
                    }
                }
            }
        }
        column += 1;
    }
}

fn draw(canvas: &mut Canvas, item: &DrawnItem) {
    match &item.shape {
        OverlayShape::Point(point) => {
            let arm = 3.0 + 2.0 * item.width.max(0.0);
            segments(
                canvas,
                item,
                &[
                    (
                        Point::new(point.x - arm, point.y),
                        Point::new(point.x + arm, point.y),
                    ),
                    (
                        Point::new(point.x, point.y - arm),
                        Point::new(point.x, point.y + arm),
                    ),
                ],
            );
        }
        OverlayShape::Line(line) => segments(canvas, item, &[(line.a, line.b)]),
        OverlayShape::Circle(found) => circle(canvas, item, found.center, found.radius),
        OverlayShape::Region(Region::Rect(rect)) => {
            let [a, b, c, d] = corners(rect);
            segments(canvas, item, &[(a, b), (b, c), (c, d), (d, a)]);
        }
        OverlayShape::Region(Region::Ellipse(found)) => ellipse(
            canvas,
            item,
            found.center,
            (found.radius_x, found.radius_y),
            found.angle_deg,
        ),
        OverlayShape::Region(Region::Ring {
            center,
            inner_radius,
            outer_radius,
        }) => {
            circle(canvas, item, *center, *inner_radius);
            circle(canvas, item, *center, *outer_radius);
        }
        OverlayShape::Text { at, text: words } => text(canvas, item, *at, words),
    }
}

fn run(inputs: &Values, _: &Params) -> Result<ToolOutput, ToolError> {
    let rgb = to_rgb8(inputs.image("image")?)?;
    let mut canvas = Canvas {
        width: rgb.width() as usize,
        height: rgb.height() as usize,
        pixels: rgb.into_raw(),
    };
    for item in inputs.overlay("overlay")? {
        draw(&mut canvas, item);
    }
    let image = Image::from_u8(
        canvas.width as u32,
        canvas.height as u32,
        Layout::Rgb,
        canvas.pixels,
    )?;
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(image)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Circle, Line, Rect, execute};

    use super::*;

    const SIZE: usize = 40;

    /// Renders `items` over a black RGB picture of 40 x 40 pixels; the result's pixel reader.
    fn render(items: Vec<DrawnItem>) -> Result<impl Fn(usize, usize) -> [u8; 3], ToolError> {
        let black = Image::from_u8(
            SIZE as u32,
            SIZE as u32,
            Layout::Rgb,
            vec![0; SIZE * SIZE * 3],
        )?;
        let inputs = Values::new()
            .with("image", Value::Image(black))
            .with("overlay", Value::Overlay(items));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        let data = output
            .values
            .image("image")?
            .data_u8()
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        Ok(move |x: usize, y: usize| {
            let at = (y * SIZE + x) * 3;
            [data[at], data[at + 1], data[at + 2]]
        })
    }

    fn item(shape: OverlayShape, color: [u8; 3], opacity: f64, width: f64) -> DrawnItem {
        DrawnItem {
            shape,
            color,
            opacity,
            width,
        }
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_horizontal_line_of_width_one_colors_exactly_its_row() -> Result<(), ToolError> {
        // The line runs along y = 5.5, the centers of row 5.
        let line = Line {
            a: Point::new(2.0, 5.5),
            b: Point::new(8.0, 5.5),
        };
        let at = render(vec![item(OverlayShape::Line(line), [255, 0, 0], 1.0, 1.0)])?;
        for x in 2..8 {
            assert_eq!(at(x, 5), [255, 0, 0], "x {x}");
            assert_eq!(at(x, 4), [0, 0, 0]);
            assert_eq!(at(x, 6), [0, 0, 0]);
        }
        assert_eq!(at(12, 5), [0, 0, 0], "beyond the end");
        Ok(())
    }

    #[test]
    fn opacity_mixes_the_color_with_what_is_below() -> Result<(), ToolError> {
        let line = Line {
            a: Point::new(2.0, 5.5),
            b: Point::new(8.0, 5.5),
        };
        let at = render(vec![item(
            OverlayShape::Line(line),
            [255, 100, 0],
            0.5,
            1.0,
        )])?;
        // Over black: half of 255 is 127.5, which rounds to 128; half of 100 is 50.
        assert_eq!(at(4, 5), [128, 50, 0]);
        // A second layer on top of the first mixes again: 128 * 0.5 + 255 * 0.5 = 191.5 -> 192.
        let twice = render(vec![
            item(OverlayShape::Line(line), [255, 100, 0], 0.5, 1.0),
            item(OverlayShape::Line(line), [255, 100, 0], 0.5, 1.0),
        ])?;
        assert_eq!(twice(4, 5)[0], 192);
        Ok(())
    }

    #[test]
    fn a_circle_colors_a_ring_and_leaves_the_middle_and_outside() -> Result<(), ToolError> {
        let found = Circle {
            center: Point::new(20.0, 20.0),
            radius: 10.0,
        };
        let at = render(vec![item(
            OverlayShape::Circle(found),
            [0, 255, 0],
            1.0,
            2.0,
        )])?;
        // Pixels whose centers are 10 away: left and right of the center, above and below.
        for (x, y) in [(29, 19), (10, 19), (19, 29), (19, 10)] {
            assert!(at(x, y)[1] > 200, "({x}, {y}) is {:?}", at(x, y));
        }
        assert_eq!(at(19, 19), [0, 0, 0], "the middle");
        assert_eq!(at(1, 1), [0, 0, 0], "outside");
        Ok(())
    }

    #[test]
    fn a_rectangle_region_is_drawn_as_an_outline() -> Result<(), ToolError> {
        let rect = Region::Rect(Rect::axis_aligned(10.0, 10.0, 20.0, 10.0));
        // Width 2 around the edge y = 10 covers rows 9 and 10 fully.
        let at = render(vec![item(
            OverlayShape::Region(rect),
            [0, 0, 255],
            1.0,
            2.0,
        )])?;
        assert_eq!(at(20, 9), [0, 0, 255]);
        assert_eq!(at(20, 10), [0, 0, 255]);
        assert_eq!(at(20, 15), [0, 0, 0], "the inside is not filled");
        assert_eq!(at(9, 15), [0, 0, 255], "the left edge at x = 10");
        Ok(())
    }

    #[test]
    fn text_is_drawn_from_the_font_at_the_scale_of_its_height() -> Result<(), ToolError> {
        // The font's L has rows 0x0F (pixels 0 to 3) at the top and 0x7F (0 to 6) in row 6, with
        // the least significant bit on the left.
        let at_8 = render(vec![item(
            OverlayShape::Text {
                at: Point::new(0.0, 0.0),
                text: "L".to_owned(),
            },
            [255, 255, 255],
            1.0,
            8.0,
        )])?;
        assert_eq!(at_8(0, 0), [255, 255, 255]);
        assert_eq!(at_8(3, 0), [255, 255, 255]);
        assert_eq!(at_8(4, 0), [0, 0, 0]);
        assert_eq!(at_8(6, 6), [255, 255, 255]);
        assert_eq!(at_8(7, 6), [0, 0, 0]);
        // At a height of 16 every pixel is 2 x 2.
        let at_16 = render(vec![item(
            OverlayShape::Text {
                at: Point::new(0.0, 0.0),
                text: "L".to_owned(),
            },
            [255, 255, 255],
            1.0,
            16.0,
        )])?;
        assert_eq!(
            at_16(7, 1),
            [255, 255, 255],
            "font pixel 3 of row 0, doubled"
        );
        assert_eq!(at_16(8, 1), [0, 0, 0]);
        assert_eq!(
            at_16(12, 13),
            [255, 255, 255],
            "font pixel 6 of row 6, doubled"
        );
        Ok(())
    }

    #[test]
    fn a_gray_image_becomes_rgb_and_shapes_outside_the_picture_do_nothing() -> Result<(), ToolError>
    {
        let gray = Image::from_u8(2, 1, Layout::Mono, vec![10, 200])?;
        let far = item(
            OverlayShape::Circle(Circle {
                center: Point::new(500.0, 500.0),
                radius: 5.0,
            }),
            [255, 0, 0],
            1.0,
            2.0,
        );
        let inputs = Values::new()
            .with("image", Value::Image(gray))
            .with("overlay", Value::Overlay(vec![far]));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        let image = output.values.image("image")?;
        assert_eq!(image.channels(), 3);
        assert_eq!(
            image.data_u8().map(<[u8]>::to_vec),
            Some(vec![10, 10, 10, 200, 200, 200])
        );
        Ok(())
    }
}
