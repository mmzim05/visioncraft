//! The handles of a geometry parameter: points the user drags on the image to change it.
//!
//! Each shape has a fixed list of handles. [`handles`] says where they are and [`move_handle`]
//! changes the shape when one is dragged. A shape stays valid however the user drags: sizes never
//! go below one pixel.

use tool_api::{Circle, Ellipse, Line, OverlayShape, ParamValue, Point, Rect, Region};

/// A geometry parameter of the selected node that can be edited on the image.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The parameter's name.
    pub param: String,
    /// Its current value.
    pub value: ParamValue,
}

/// A handle dragged on the image.
#[derive(Clone, Debug, PartialEq)]
pub struct HandleEdit {
    /// The parameter that changes.
    pub param: String,
    /// Which of its handles moved.
    pub handle: usize,
    /// Where the handle is now, in image coordinates.
    pub to: Point,
}

/// The shape a geometry value stands for, to draw it over the image.
#[must_use]
pub fn shape(value: &ParamValue) -> Option<OverlayShape> {
    match value {
        ParamValue::Point(point) => Some(OverlayShape::Point(*point)),
        ParamValue::Line(line) => Some(OverlayShape::Line(*line)),
        ParamValue::Circle(circle) => Some(OverlayShape::Circle(*circle)),
        ParamValue::Region(region) => Some(OverlayShape::Region(region.clone())),
        _ => None,
    }
}

/// The smallest size a drag can give a shape, in pixels.
const MIN_SIZE: f64 = 1.0;

fn at(center: Point, along: f64, across: f64, angle_deg: f64) -> Point {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    Point::new(
        center.x + along * cos - across * sin,
        center.y + along * sin + across * cos,
    )
}

/// The position of `to` in the shape's own axes, which are turned by `angle_deg`.
fn own_axes(center: Point, to: Point, angle_deg: f64) -> (f64, f64) {
    let (sin, cos) = (-angle_deg).to_radians().sin_cos();
    let (dx, dy) = (to.x - center.x, to.y - center.y);
    (dx * cos - dy * sin, dx * sin + dy * cos)
}

/// Where the handles of a geometry value are, in image coordinates. Other values have none.
#[must_use]
pub fn handles(value: &ParamValue) -> Vec<Point> {
    match value {
        ParamValue::Point(point) => vec![*point],
        ParamValue::Line(line) => vec![line.a, line.b],
        ParamValue::Circle(circle) => vec![
            circle.center,
            Point::new(circle.center.x + circle.radius, circle.center.y),
        ],
        ParamValue::Region(Region::Rect(rect)) => vec![
            rect.center,
            at(rect.center, rect.width / 2.0, 0.0, rect.angle_deg),
            at(rect.center, 0.0, rect.height / 2.0, rect.angle_deg),
        ],
        ParamValue::Region(Region::Ellipse(ellipse)) => vec![
            ellipse.center,
            at(ellipse.center, ellipse.radius_x, 0.0, ellipse.angle_deg),
            at(ellipse.center, 0.0, ellipse.radius_y, ellipse.angle_deg),
        ],
        ParamValue::Region(Region::Ring {
            center,
            inner_radius,
            outer_radius,
        }) => vec![
            *center,
            Point::new(center.x + inner_radius, center.y),
            Point::new(center.x + outer_radius, center.y),
        ],
        ParamValue::Region(Region::Polygon(points)) => points.clone(),
        _ => Vec::new(),
    }
}

/// Drags handle `index` of a geometry value to `to`. An index the shape does not have changes
/// nothing.
pub fn move_handle(value: &mut ParamValue, index: usize, to: Point) {
    match value {
        ParamValue::Point(point) if index == 0 => *point = to,
        ParamValue::Line(Line { a, b }) => match index {
            0 => *a = to,
            1 => *b = to,
            _ => {}
        },
        ParamValue::Circle(Circle { center, radius }) => match index {
            0 => *center = to,
            1 => *radius = center.distance_to(to).max(MIN_SIZE),
            _ => {}
        },
        ParamValue::Region(Region::Rect(Rect {
            center,
            width,
            height,
            angle_deg,
        })) => match index {
            0 => *center = to,
            1 => {
                // The width handle also turns the rectangle: it points along its own x axis.
                let (dx, dy) = (to.x - center.x, to.y - center.y);
                *width = (2.0 * dx.hypot(dy)).max(MIN_SIZE);
                *angle_deg = dy.atan2(dx).to_degrees();
            }
            2 => {
                let (_, across) = own_axes(*center, to, *angle_deg);
                *height = (2.0 * across.abs()).max(MIN_SIZE);
            }
            _ => {}
        },
        ParamValue::Region(Region::Ellipse(Ellipse {
            center,
            radius_x,
            radius_y,
            angle_deg,
        })) => match index {
            0 => *center = to,
            1 => {
                let (dx, dy) = (to.x - center.x, to.y - center.y);
                *radius_x = dx.hypot(dy).max(MIN_SIZE);
                *angle_deg = dy.atan2(dx).to_degrees();
            }
            2 => {
                let (_, across) = own_axes(*center, to, *angle_deg);
                *radius_y = across.abs().max(MIN_SIZE);
            }
            _ => {}
        },
        ParamValue::Region(Region::Ring {
            center,
            inner_radius,
            outer_radius,
        }) => {
            let distance = center.distance_to(to);
            match index {
                0 => *center = to,
                // The hole stays smaller than the outside, as a ring must.
                1 => *inner_radius = distance.clamp(0.0, *outer_radius - MIN_SIZE),
                2 => *outer_radius = distance.max(*inner_radius + MIN_SIZE),
                _ => {}
            }
        }
        ParamValue::Region(Region::Polygon(points)) => {
            if let Some(point) = points.get_mut(index) {
                *point = to;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> ParamValue {
        ParamValue::Region(Region::Rect(Rect {
            center: Point::new(100.0, 50.0),
            width: 40.0,
            height: 20.0,
            angle_deg: 0.0,
        }))
    }

    #[test]
    fn a_handle_dragged_to_where_it_is_changes_nothing() {
        for original in [
            rect(),
            ParamValue::Point(Point::new(3.0, 4.0)),
            ParamValue::Line(Line {
                a: Point::new(1.0, 2.0),
                b: Point::new(30.0, 40.0),
            }),
            ParamValue::Circle(Circle {
                center: Point::new(10.0, 10.0),
                radius: 5.0,
            }),
            ParamValue::Region(Region::Ellipse(Ellipse {
                center: Point::new(10.0, 10.0),
                radius_x: 8.0,
                radius_y: 4.0,
                angle_deg: 30.0,
            })),
            ParamValue::Region(Region::Ring {
                center: Point::new(10.0, 10.0),
                inner_radius: 3.0,
                outer_radius: 9.0,
            }),
        ] {
            let places = handles(&original);
            assert!(!places.is_empty());
            for (index, place) in places.iter().enumerate() {
                let mut moved = original.clone();
                move_handle(&mut moved, index, *place);
                let after = handles(&moved);
                for (before, now) in places.iter().zip(&after) {
                    assert!(
                        before.distance_to(*now) < 1e-9,
                        "{original:?} handle {index}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_width_handle_turns_and_sizes_the_rectangle() {
        let mut value = rect();
        // Drag the width handle straight down: a rectangle 60 wide turned a quarter.
        move_handle(&mut value, 1, Point::new(100.0, 80.0));
        let ParamValue::Region(Region::Rect(rect)) = value else {
            return;
        };
        assert!((rect.width - 60.0).abs() < 1e-9);
        assert!((rect.angle_deg - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_drag_never_makes_a_shape_invalid() {
        let mut value = rect();
        move_handle(&mut value, 1, Point::new(100.0, 50.0));
        move_handle(&mut value, 2, Point::new(100.0, 50.0));
        assert!(matches!(&value, ParamValue::Region(region) if region.validate().is_ok()));
        let mut ring = ParamValue::Region(Region::Ring {
            center: Point::new(0.0, 0.0),
            inner_radius: 2.0,
            outer_radius: 5.0,
        });
        move_handle(&mut ring, 1, Point::new(50.0, 0.0));
        move_handle(&mut ring, 2, Point::new(1.0, 0.0));
        assert!(matches!(&ring, ParamValue::Region(region) if region.validate().is_ok()));
    }

    #[test]
    fn an_index_the_shape_lacks_changes_nothing() {
        let mut value = ParamValue::Point(Point::new(1.0, 1.0));
        move_handle(&mut value, 5, Point::new(9.0, 9.0));
        assert_eq!(value, ParamValue::Point(Point::new(1.0, 1.0)));
        assert!(handles(&ParamValue::Bool(true)).is_empty());
    }
}
