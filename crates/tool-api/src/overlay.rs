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
}
