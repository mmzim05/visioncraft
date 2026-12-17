use serde::{Deserialize, Serialize};

use crate::value::{Circle, Line, Point, Region};

/// What an overlay item means. The studio maps each role to a color, so tools never
/// pick colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayRole {
    /// An area or shape the tool searched in.
    Search,
    /// Something the tool found or measured.
    Found,
    /// A result that passed.
    Pass,
    /// A result that failed.
    Fail,
    /// A label or a helper mark.
    Info,
}

/// The geometry of one overlay item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OverlayShape {
    /// A single point.
    Point(Point),
    /// A line segment.
    Line(Line),
    /// A circle outline.
    Circle(Circle),
    /// A region outline.
    Region(Region),
    /// A text label.
    Text {
        /// Where the label is anchored.
        at: Point,
        /// The text.
        text: String,
    },
}

/// One thing a tool asks the viewer to draw on top of the image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverlayItem {
    /// What the item means.
    pub role: OverlayRole,
    /// What to draw.
    pub shape: OverlayShape,
}

impl OverlayItem {
    /// Builds an item.
    pub const fn new(role: OverlayRole, shape: OverlayShape) -> Self {
        Self { role, shape }
    }
}

/// One shape drawn on purpose, with its own look: what a draw node puts on an overlay wire,
/// and what a render-overlay node burns into an image. Unlike an [`OverlayItem`] it has explicit
/// colors, not a role for the viewer's theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawnItem {
    /// What to draw.
    pub shape: OverlayShape,
    /// Red, green and blue, 0 to 255.
    pub color: [u8; 3],
    /// How much of the color shows, 0 (nothing) to 1 (fully).
    pub opacity: f64,
    /// Line width in pixels. For text, the height of a capital letter in pixels.
    pub width: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_item_round_trips_through_json() -> Result<(), serde_json::Error> {
        let item = OverlayItem::new(
            OverlayRole::Found,
            OverlayShape::Point(Point::new(1.0, 2.0)),
        );
        let json = serde_json::to_string(&item)?;
        assert_eq!(serde_json::from_str::<OverlayItem>(&json)?, item);
        Ok(())
    }

    #[test]
    fn drawn_item_round_trips_through_json() -> Result<(), serde_json::Error> {
        let item = DrawnItem {
            shape: OverlayShape::Text {
                at: Point::new(3.0, 4.0),
                text: "OK".to_owned(),
            },
            color: [0, 255, 0],
            opacity: 0.5,
            width: 16.0,
        };
        let json = serde_json::to_string(&item)?;
        assert_eq!(serde_json::from_str::<DrawnItem>(&json)?, item);
        Ok(())
    }
}
