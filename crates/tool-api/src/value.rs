use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::device::DeviceValue;
use crate::error::ToolError;
use crate::image::Image;

/// A position in image or world coordinates. Image `y` grows downward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Horizontal position.
    pub x: f64,
    /// Vertical position.
    pub y: f64,
}

impl Point {
    /// Builds a point.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Straight-line distance to another point.
    pub fn distance_to(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// A line through two points. Tools say whether they treat it as a segment or as infinite.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// First point.
    pub a: Point,
    /// Second point.
    pub b: Point,
}

impl Line {
    /// Distance between the two points.
    pub fn length(&self) -> f64 {
        self.a.distance_to(self.b)
    }

    /// Direction from `a` to `b` in degrees, positive clockwise on screen.
    pub fn angle_deg(&self) -> f64 {
        (self.b.y - self.a.y)
            .atan2(self.b.x - self.a.x)
            .to_degrees()
    }
}

/// A circle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Circle {
    /// Center point.
    pub center: Point,
    /// Radius.
    pub radius: f64,
}

/// An ellipse rotated by `angle_deg` (positive clockwise on screen).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ellipse {
    /// Center point.
    pub center: Point,
    /// Radius along the ellipse's own x axis.
    pub radius_x: f64,
    /// Radius along the ellipse's own y axis.
    pub radius_y: f64,
    /// Rotation in degrees.
    pub angle_deg: f64,
}

/// A rectangle given by its center, size and rotation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Center point.
    pub center: Point,
    /// Size along the rectangle's own x axis.
    pub width: f64,
    /// Size along the rectangle's own y axis.
    pub height: f64,
    /// Rotation in degrees, positive clockwise on screen.
    pub angle_deg: f64,
}

/// Rotates `(x, y)` by `angle_deg`: positive angles turn clockwise on screen.
fn rotate(x: f64, y: f64, angle_deg: f64) -> (f64, f64) {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

impl Rect {
    /// An unrotated rectangle from its top-left corner and size.
    pub fn axis_aligned(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            center: Point::new(x + width / 2.0, y + height / 2.0),
            width,
            height,
            angle_deg: 0.0,
        }
    }

    /// Whether a point lies inside the rectangle.
    pub fn contains(&self, point: Point) -> bool {
        let (x, y) = rotate(
            point.x - self.center.x,
            point.y - self.center.y,
            -self.angle_deg,
        );
        x.abs() <= self.width / 2.0 && y.abs() <= self.height / 2.0
    }

    /// The four corners, starting at the rectangle's own top-left, clockwise.
    pub fn corners(&self) -> [Point; 4] {
        let (half_w, half_h) = (self.width / 2.0, self.height / 2.0);
        [
            (-half_w, -half_h),
            (half_w, -half_h),
            (half_w, half_h),
            (-half_w, half_h),
        ]
        .map(|(x, y)| {
            let (rx, ry) = rotate(x, y, self.angle_deg);
            Point::new(self.center.x + rx, self.center.y + ry)
        })
    }
}

impl Ellipse {
    /// Whether a point lies inside the ellipse.
    pub fn contains(&self, point: Point) -> bool {
        if self.radius_x <= 0.0 || self.radius_y <= 0.0 {
            return false;
        }
        let (x, y) = rotate(
            point.x - self.center.x,
            point.y - self.center.y,
            -self.angle_deg,
        );
        (x / self.radius_x).powi(2) + (y / self.radius_y).powi(2) <= 1.0
    }
}

/// An area of interest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Region {
    /// A possibly rotated rectangle.
    Rect(Rect),
    /// A possibly rotated ellipse.
    Ellipse(Ellipse),
    /// The area between two concentric circles.
    Ring {
        /// Center of both circles.
        center: Point,
        /// Radius of the hole.
        inner_radius: f64,
        /// Outer radius.
        outer_radius: f64,
    },
    /// A closed polygon.
    Polygon(Vec<Point>),
}

impl Region {
    /// Checks that the region has finite numbers and a real shape: rectangles and ellipses
    /// with a positive size, rings with `0 <= inner < outer`, polygons with three corners.
    pub fn validate(&self) -> Result<(), String> {
        let finite = |values: &[f64]| values.iter().all(|value| value.is_finite());
        match self {
            Self::Rect(rect) => {
                let ok = finite(&[
                    rect.center.x,
                    rect.center.y,
                    rect.width,
                    rect.height,
                    rect.angle_deg,
                ]) && rect.width > 0.0
                    && rect.height > 0.0;
                ok.then_some(())
                    .ok_or_else(|| "a rectangle needs a positive size".to_owned())
            }
            Self::Ellipse(ellipse) => {
                let ok = finite(&[
                    ellipse.center.x,
                    ellipse.center.y,
                    ellipse.radius_x,
                    ellipse.radius_y,
                    ellipse.angle_deg,
                ]) && ellipse.radius_x > 0.0
                    && ellipse.radius_y > 0.0;
                ok.then_some(())
                    .ok_or_else(|| "an ellipse needs positive radii".to_owned())
            }
            Self::Ring {
                center,
                inner_radius,
                outer_radius,
            } => {
                let ok = finite(&[center.x, center.y, *inner_radius, *outer_radius])
                    && *inner_radius >= 0.0
                    && inner_radius < outer_radius;
                ok.then_some(())
                    .ok_or_else(|| "a ring needs 0 <= inner < outer".to_owned())
            }
            Self::Polygon(points) => {
                let ok =
                    points.len() >= 3 && points.iter().all(|point| finite(&[point.x, point.y]));
                ok.then_some(())
                    .ok_or_else(|| "a polygon needs three finite corners".to_owned())
            }
        }
    }

    /// Whether a point lies inside the region.
    pub fn contains(&self, point: Point) -> bool {
        match self {
            Self::Rect(rect) => rect.contains(point),
            Self::Ellipse(ellipse) => ellipse.contains(point),
            Self::Ring {
                center,
                inner_radius,
                outer_radius,
            } => {
                let distance = center.distance_to(point);
                distance >= *inner_radius && distance <= *outer_radius
            }
            Self::Polygon(vertices) => polygon_contains(vertices, point),
        }
    }

    /// Corners `(min, max)` of a box that surely holds the whole region.
    pub fn bounds(&self) -> (Point, Point) {
        let points: Vec<Point> = match self {
            Self::Rect(rect) => rect.corners().to_vec(),
            Self::Ellipse(ellipse) => {
                let reach = ellipse.radius_x.max(ellipse.radius_y);
                circle_extremes(ellipse.center, reach)
            }
            Self::Ring {
                center,
                outer_radius,
                ..
            } => circle_extremes(*center, *outer_radius),
            Self::Polygon(vertices) => vertices.clone(),
        };
        let mut min = Point::new(f64::MAX, f64::MAX);
        let mut max = Point::new(f64::MIN, f64::MIN);
        for point in points {
            min = Point::new(min.x.min(point.x), min.y.min(point.y));
            max = Point::new(max.x.max(point.x), max.y.max(point.y));
        }
        (min, max)
    }
}

fn circle_extremes(center: Point, radius: f64) -> Vec<Point> {
    vec![
        Point::new(center.x - radius, center.y - radius),
        Point::new(center.x + radius, center.y + radius),
    ]
}

fn polygon_contains(vertices: &[Point], point: Point) -> bool {
    let mut inside = false;
    let mut previous = match vertices.last() {
        Some(last) => *last,
        None => return false,
    };
    for &current in vertices {
        let crosses = (current.y > point.y) != (previous.y > point.y);
        if crosses {
            let x_at_y = (previous.x - current.x) * (point.y - current.y)
                / (previous.y - current.y)
                + current.x;
            if point.x < x_at_y {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

/// A 2D affine transform: `x' = a*x + b*y + tx`, `y' = c*x + d*y + ty`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Row 1, column 1.
    pub a: f64,
    /// Row 1, column 2.
    pub b: f64,
    /// Row 2, column 1.
    pub c: f64,
    /// Row 2, column 2.
    pub d: f64,
    /// Horizontal translation.
    pub tx: f64,
    /// Vertical translation.
    pub ty: f64,
}

impl Transform {
    /// The transform that changes nothing.
    pub const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// A pure shift.
    pub const fn translation(dx: f64, dy: f64) -> Self {
        Self {
            tx: dx,
            ty: dy,
            ..Self::identity()
        }
    }

    /// A rotation about `center`, positive angles clockwise on screen.
    pub fn rotation_about(center: Point, angle_deg: f64) -> Self {
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        Self {
            a: cos,
            b: -sin,
            c: sin,
            d: cos,
            tx: center.x - cos * center.x + sin * center.y,
            ty: center.y - sin * center.x - cos * center.y,
        }
    }

    /// Moves a point.
    pub fn apply(&self, point: Point) -> Point {
        Point::new(
            self.a * point.x + self.b * point.y + self.tx,
            self.c * point.x + self.d * point.y + self.ty,
        )
    }

    /// The transform that applies `self` first and `next` second.
    pub fn then(&self, next: &Self) -> Self {
        Self {
            a: next.a * self.a + next.b * self.c,
            b: next.a * self.b + next.b * self.d,
            c: next.c * self.a + next.d * self.c,
            d: next.c * self.b + next.d * self.d,
            tx: next.a * self.tx + next.b * self.ty + next.tx,
            ty: next.c * self.tx + next.d * self.ty + next.ty,
        }
    }

    /// The transform that undoes this one, or `None` when it is singular.
    pub fn inverse(&self) -> Option<Self> {
        let determinant = self.a * self.d - self.b * self.c;
        if determinant.abs() < 1e-12 {
            return None;
        }
        let a = self.d / determinant;
        let b = -self.b / determinant;
        let c = -self.c / determinant;
        let d = self.a / determinant;
        Some(Self {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + b * self.ty),
            ty: -(c * self.tx + d * self.ty),
        })
    }

    /// Length scale of the transform: the square root of its area scale.
    pub fn scale_factor(&self) -> f64 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// Rotation of the x axis in degrees.
    pub fn angle_deg(&self) -> f64 {
        self.c.atan2(self.a).to_degrees()
    }

    /// Moves a region. Rotated shapes stay exact only for rigid transforms.
    pub fn apply_region(&self, region: &Region) -> Region {
        let angle = self.angle_deg();
        let scale = self.scale_factor();
        match region {
            Region::Rect(rect) => Region::Rect(Rect {
                center: self.apply(rect.center),
                width: rect.width * scale,
                height: rect.height * scale,
                angle_deg: rect.angle_deg + angle,
            }),
            Region::Ellipse(ellipse) => Region::Ellipse(Ellipse {
                center: self.apply(ellipse.center),
                radius_x: ellipse.radius_x * scale,
                radius_y: ellipse.radius_y * scale,
                angle_deg: ellipse.angle_deg + angle,
            }),
            Region::Ring {
                center,
                inner_radius,
                outer_radius,
            } => Region::Ring {
                center: self.apply(*center),
                inner_radius: inner_radius * scale,
                outer_radius: outer_radius * scale,
            },
            Region::Polygon(vertices) => {
                Region::Polygon(vertices.iter().map(|point| self.apply(*point)).collect())
            }
        }
    }
}

/// A connected group of pixels with its measured properties.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Blob {
    /// Area in pixels.
    pub area: f64,
    /// Center of mass.
    pub center: Point,
    /// Axis-aligned box around the blob.
    pub bounding_box: Rect,
    /// Length of the outline in pixels.
    pub perimeter: f64,
}

/// A brightness step found along a scan line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    /// Sub-pixel position of the step.
    pub position: Point,
    /// Size of the brightness step.
    pub strength: f64,
    /// `true` when brightness rises along the scan direction.
    pub rising: bool,
}

/// An IEC 61131-3 integer type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntKind {
    /// Signed 8-bit.
    SInt,
    /// Signed 16-bit.
    Int,
    /// Signed 32-bit.
    DInt,
    /// Signed 64-bit.
    LInt,
    /// Unsigned 8-bit.
    USInt,
    /// Unsigned 16-bit.
    UInt,
    /// Unsigned 32-bit.
    UDInt,
    /// Unsigned 64-bit.
    ULInt,
}

impl IntKind {
    /// The smallest and largest value of the type.
    pub const fn range(self) -> (i128, i128) {
        match self {
            Self::SInt => (i8::MIN as i128, i8::MAX as i128),
            Self::Int => (i16::MIN as i128, i16::MAX as i128),
            Self::DInt => (i32::MIN as i128, i32::MAX as i128),
            Self::LInt => (i64::MIN as i128, i64::MAX as i128),
            Self::USInt => (0, u8::MAX as i128),
            Self::UInt => (0, u16::MAX as i128),
            Self::UDInt => (0, u32::MAX as i128),
            Self::ULInt => (0, u64::MAX as i128),
        }
    }

    /// The IEC name of the type.
    pub const fn name(self) -> &'static str {
        match self {
            Self::SInt => "SINT",
            Self::Int => "INT",
            Self::DInt => "DINT",
            Self::LInt => "LINT",
            Self::USInt => "USINT",
            Self::UInt => "UINT",
            Self::UDInt => "UDINT",
            Self::ULInt => "ULINT",
        }
    }
}

/// An integer together with its IEC type. The value always fits the type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integer {
    kind: IntKind,
    value: i128,
}

impl Integer {
    /// Builds an integer, failing when the value does not fit the type.
    pub fn new(kind: IntKind, value: i128) -> Result<Self, ToolError> {
        let (min, max) = kind.range();
        if (min..=max).contains(&value) {
            Ok(Self { kind, value })
        } else {
            Err(ToolError::Failed(format!(
                "{value} does not fit {}",
                kind.name()
            )))
        }
    }

    /// The IEC type.
    pub const fn kind(self) -> IntKind {
        self.kind
    }

    /// The value.
    pub const fn value(self) -> i128 {
        self.value
    }
}

/// The type of data a port carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortType {
    /// An [`Image`].
    Image,
    /// An IEC integer type.
    Integer(IntKind),
    /// A 32-bit float (REAL).
    Real,
    /// A 64-bit float (LREAL).
    LReal,
    /// A true or false flag.
    Bool,
    /// A piece of text (STRING).
    Text,
    /// A [`Point`].
    Point,
    /// A [`Line`].
    Line,
    /// A [`Circle`].
    Circle,
    /// An [`Ellipse`].
    Ellipse,
    /// A [`Region`].
    Region,
    /// A [`Transform`].
    Transform,
    /// A [`Blob`].
    Blob,
    /// An [`Edge`].
    Edge,
    /// A list whose items all have the given type.
    List(Box<PortType>),
    /// A record: named members, as in a user-defined data type.
    Record(BTreeMap<String, PortType>),
}

impl fmt::Display for PortType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::List(item) => write!(formatter, "list<{item}>"),
            Self::Record(members) => {
                formatter.write_str("record{")?;
                for (index, (name, member)) in members.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(", ")?;
                    }
                    write!(formatter, "{name}: {member}")?;
                }
                formatter.write_str("}")
            }
            Self::Image => formatter.write_str("image"),
            Self::Integer(kind) => formatter.write_str(kind.name()),
            Self::Real => formatter.write_str("REAL"),
            Self::LReal => formatter.write_str("LREAL"),
            Self::Bool => formatter.write_str("BOOL"),
            Self::Text => formatter.write_str("STRING"),
            Self::Point => formatter.write_str("point"),
            Self::Line => formatter.write_str("line"),
            Self::Circle => formatter.write_str("circle"),
            Self::Ellipse => formatter.write_str("ellipse"),
            Self::Region => formatter.write_str("region"),
            Self::Transform => formatter.write_str("transform"),
            Self::Blob => formatter.write_str("blob"),
            Self::Edge => formatter.write_str("edge"),
        }
    }
}

/// A piece of data that travels along a connection between tools.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    /// An image. Images are not written to job files.
    #[serde(skip)]
    Image(Image),
    /// An image on an accelerator (a GPU). It has the type of an image, and a tool that does
    /// not use the accelerator gets a host copy through [`Values::image`](crate::Values::image).
    /// Not written to job files.
    #[serde(skip)]
    Device(DeviceValue),
    /// An integer of an IEC type.
    Integer(Integer),
    /// A 32-bit float.
    Real(f32),
    /// A 64-bit float.
    LReal(f64),
    /// A flag.
    Bool(bool),
    /// Text.
    Text(String),
    /// A point.
    Point(Point),
    /// A line.
    Line(Line),
    /// A circle.
    Circle(Circle),
    /// An ellipse.
    Ellipse(Ellipse),
    /// A region.
    Region(Region),
    /// A transform.
    Transform(Transform),
    /// A blob.
    Blob(Blob),
    /// An edge.
    Edge(Edge),
    /// A record of named members.
    Record(BTreeMap<String, Value>),
    /// A list of values that all share one type.
    List {
        /// Type of every item.
        item_type: PortType,
        /// The items.
        items: Vec<Value>,
    },
}

impl Value {
    /// The value as one short line of text, for a table or a cell. A list shows how many items it
    /// holds, and a value without a short form shows its type.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::Integer(integer) => integer.value().to_string(),
            Self::Real(number) => format!("{number:.4}"),
            Self::LReal(number) => format!("{number:.6}"),
            Self::Bool(flag) => flag.to_string().to_uppercase(),
            Self::Text(text) => format!("'{text}'"),
            Self::Point(point) => format!("({:.2}, {:.2})", point.x, point.y),
            Self::Circle(circle) => format!(
                "centre ({:.1}, {:.1}) radius {:.1}",
                circle.center.x, circle.center.y, circle.radius
            ),
            Self::List { items, .. } => format!("{} item(s)", items.len()),
            other => other.port_type().to_string(),
        }
    }

    /// Adds the accelerator images inside this value to `found`, as (id, bytes) pairs. Looks
    /// inside lists and records.
    pub fn device_images(&self, found: &mut Vec<(usize, u64)>) {
        match self {
            Self::Device(device) => found.push((device.id(), device.handle().device_bytes())),
            Self::List { items, .. } => items.iter().for_each(|item| item.device_images(found)),
            Self::Record(members) => members
                .values()
                .for_each(|member| member.device_images(found)),
            _ => {}
        }
    }

    /// The type of this value.
    pub fn port_type(&self) -> PortType {
        match self {
            Self::Image(_) | Self::Device(_) => PortType::Image,
            Self::Integer(integer) => PortType::Integer(integer.kind()),
            Self::Real(_) => PortType::Real,
            Self::LReal(_) => PortType::LReal,
            Self::Bool(_) => PortType::Bool,
            Self::Text(_) => PortType::Text,
            Self::Point(_) => PortType::Point,
            Self::Line(_) => PortType::Line,
            Self::Circle(_) => PortType::Circle,
            Self::Ellipse(_) => PortType::Ellipse,
            Self::Region(_) => PortType::Region,
            Self::Transform(_) => PortType::Transform,
            Self::Blob(_) => PortType::Blob,
            Self::Edge(_) => PortType::Edge,
            Self::List { item_type, .. } => PortType::List(Box::new(item_type.clone())),
            Self::Record(members) => PortType::Record(
                members
                    .iter()
                    .map(|(name, value)| (name.clone(), value.port_type()))
                    .collect(),
            ),
        }
    }

    /// Builds an integer value, failing when it does not fit the type.
    pub fn integer(kind: IntKind, value: i128) -> Result<Self, ToolError> {
        Ok(Self::Integer(Integer::new(kind, value)?))
    }

    /// Builds a list value.
    pub fn list(item_type: PortType, items: Vec<Self>) -> Self {
        Self::List { item_type, items }
    }

    /// Builds a list of points.
    pub fn points(points: &[Point]) -> Self {
        Self::list(
            PortType::Point,
            points.iter().map(|point| Self::Point(*point)).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_rect_contains_follows_rotation() {
        let rect = Rect {
            center: Point::new(0.0, 0.0),
            width: 10.0,
            height: 2.0,
            angle_deg: 90.0,
        };
        assert!(rect.contains(Point::new(0.0, 4.0)));
        assert!(!rect.contains(Point::new(4.0, 0.0)));
    }

    #[test]
    fn polygon_contains_uses_even_odd_rule() {
        let square = Region::Polygon(vec![
            Point::new(0.0, 0.0),
            Point::new(4.0, 0.0),
            Point::new(4.0, 4.0),
            Point::new(0.0, 4.0),
        ]);
        assert!(square.contains(Point::new(2.0, 2.0)));
        assert!(!square.contains(Point::new(5.0, 2.0)));
    }

    #[test]
    fn ring_excludes_its_hole() {
        let ring = Region::Ring {
            center: Point::new(0.0, 0.0),
            inner_radius: 2.0,
            outer_radius: 4.0,
        };
        assert!(ring.contains(Point::new(3.0, 0.0)));
        assert!(!ring.contains(Point::new(1.0, 0.0)));
    }

    #[test]
    fn rotation_about_center_keeps_center_fixed() {
        let center = Point::new(5.0, 7.0);
        let transform = Transform::rotation_about(center, 30.0);
        let moved = transform.apply(center);
        assert!(moved.distance_to(center) < 1e-9);
        let corner = transform.apply(Point::new(6.0, 7.0));
        assert!((corner.distance_to(center) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn inverse_undoes_transform() {
        let transform = Transform::rotation_about(Point::new(1.0, 2.0), 40.0)
            .then(&Transform::translation(3.0, -1.0));
        let point = Point::new(9.0, 4.0);
        let restored = transform
            .inverse()
            .map(|inverse| inverse.apply(transform.apply(point)));
        assert!(restored.is_some_and(|restored| restored.distance_to(point) < 1e-9));
    }

    #[test]
    fn list_reports_its_item_type() {
        let list = Value::points(&[Point::new(1.0, 2.0)]);
        assert_eq!(list.port_type(), PortType::List(Box::new(PortType::Point)));
        assert_eq!(list.port_type().to_string(), "list<point>");
    }

    #[test]
    fn integers_must_fit_their_type() -> Result<(), ToolError> {
        assert!(Integer::new(IntKind::SInt, 127).is_ok());
        assert!(Integer::new(IntKind::SInt, 128).is_err());
        assert!(Integer::new(IntKind::UDInt, -1).is_err());
        assert!(Integer::new(IntKind::ULInt, i128::from(u64::MAX)).is_ok());
        let value = Value::integer(IntKind::DInt, -5)?;
        assert_eq!(value.port_type(), PortType::Integer(IntKind::DInt));
        assert_eq!(value.port_type().to_string(), "DINT");
        Ok(())
    }

    #[test]
    fn real_and_lreal_are_different_types() {
        assert_eq!(Value::Real(1.0).port_type(), PortType::Real);
        assert_eq!(Value::LReal(1.0).port_type(), PortType::LReal);
    }

    #[test]
    fn records_have_a_structural_type() {
        let record = Value::Record(BTreeMap::from([
            ("count".to_owned(), Value::Bool(true)),
            ("label".to_owned(), Value::Text("a".to_owned())),
        ]));
        assert_eq!(
            record.port_type().to_string(),
            "record{count: BOOL, label: STRING}"
        );
        let same = Value::Record(BTreeMap::from([
            ("label".to_owned(), Value::Text("b".to_owned())),
            ("count".to_owned(), Value::Bool(false)),
        ]));
        assert_eq!(record.port_type(), same.port_type());
    }
}
