//! What the two pattern match tools share: the ports, the parameters of the search, the search
//! area and the result.

use tool_api::{
    IntKind, OverlayItem, OverlayRole, OverlayShape, ParamSpec, Params, Point, PortSpec, PortType,
    Rect, Region, ToolError, ToolOutput, Value, Values,
};

use crate::{PoseMatch, ShapeMatch};

/// The search area of an image: its left and top edge, then its width and height.
pub type Area = (u32, u32, u32, u32);

impl From<ShapeMatch> for PoseMatch {
    fn from(hit: ShapeMatch) -> Self {
        Self {
            x: hit.x,
            y: hit.y,
            angle_deg: hit.angle_deg,
            scale: hit.scale,
            score: hit.score,
        }
    }
}

/// The input ports: the picture, the template and an optional region that limits the search.
#[must_use]
pub fn locate_inputs() -> Vec<PortSpec> {
    vec![
        PortSpec::required("image", PortType::Image),
        PortSpec::required("template", PortType::Image),
        PortSpec::optional("region", PortType::Region),
    ]
}

/// The output ports: the best match, and the lists of every match.
#[must_use]
pub fn locate_outputs() -> Vec<PortSpec> {
    vec![
        PortSpec::required("found", PortType::Bool),
        PortSpec::optional("position", PortType::Point),
        PortSpec::optional("angle", PortType::LReal),
        PortSpec::optional("scale", PortType::LReal),
        PortSpec::optional("score", PortType::LReal),
        PortSpec::required("positions", PortType::List(Box::new(PortType::Point))),
        PortSpec::required("angles", PortType::List(Box::new(PortType::LReal))),
        PortSpec::required("scores", PortType::List(Box::new(PortType::LReal))),
        PortSpec::required("count", PortType::Integer(IntKind::DInt)),
    ]
}

/// The first parameters: how good a match must be and how many to report.
#[must_use]
pub fn locate_head_params(min_score: f64) -> Vec<ParamSpec> {
    vec![
        ParamSpec::number("min_score", "Smallest score (0 to 1)", 0.0, 1.0, min_score),
        ParamSpec::integer("max_matches", "Most matches", 1, 1000, 1),
    ]
}

/// The ranges of angle and scale to search. A range of one value turns that search off.
#[must_use]
pub fn locate_pose_params(angle: (f64, f64)) -> Vec<ParamSpec> {
    vec![
        ParamSpec::number(
            "angle_min",
            "Smallest angle (degrees)",
            -180.0,
            180.0,
            angle.0,
        ),
        ParamSpec::number(
            "angle_max",
            "Largest angle (degrees)",
            -180.0,
            180.0,
            angle.1,
        ),
        ParamSpec::number("scale_min", "Smallest scale", 0.25, 4.0, 1.0),
        ParamSpec::number("scale_max", "Largest scale", 0.25, 4.0, 1.0),
    ]
}

/// The range between two parameters, which must not be reversed.
///
/// # Errors
///
/// A parameter is missing, or `low` is larger than `high`.
pub fn range(params: &Params, low: &str, high: &str) -> Result<(f64, f64), ToolError> {
    let (first, second) = (params.number(low)?, params.number(high)?);
    if first > second {
        return Err(ToolError::InvalidParam {
            name: low.to_owned(),
            reason: format!("must not be larger than {high}"),
        });
    }
    Ok((first, second))
}

/// The part of an image of `size` to search: the box of `region`, or all of it. It must be at
/// least as big as the template.
///
/// # Errors
///
/// The area is smaller than the template.
pub fn search_area(
    (width, height): (u32, u32),
    region: Option<&Region>,
    (template_width, template_height): (u32, u32),
) -> Result<Area, ToolError> {
    let (left, top, right, bottom) = match region {
        None => (0, 0, width, height),
        Some(region) => {
            let (low, high) = region.bounds();
            let clamp = |value: f64, max: u32| value.clamp(0.0, f64::from(max)) as u32;
            (
                clamp(low.x.floor(), width),
                clamp(low.y.floor(), height),
                clamp(high.x.ceil(), width),
                clamp(high.y.ceil(), height),
            )
        }
    };
    if right.saturating_sub(left) < template_width || bottom.saturating_sub(top) < template_height {
        return Err(ToolError::Failed(
            "the search area is smaller than the template".to_owned(),
        ));
    }
    Ok((left, top, right - left, bottom - top))
}

/// The tool's output for the matches found in `area` (their positions are relative to it), best
/// first. Finding nothing is a result, not a failure.
///
/// # Errors
///
/// A count that does not fit the output type.
pub fn locate_output(
    found: Vec<PoseMatch>,
    area: Area,
    (template_width, template_height): (u32, u32),
) -> Result<ToolOutput, ToolError> {
    let matches: Vec<PoseMatch> = found
        .into_iter()
        .map(|hit| PoseMatch {
            x: hit.x + f64::from(area.0),
            y: hit.y + f64::from(area.1),
            ..hit
        })
        .collect();
    let positions: Vec<Point> = matches.iter().map(|hit| Point::new(hit.x, hit.y)).collect();
    let numbers = |pick: fn(&PoseMatch) -> f64| -> Value {
        Value::list(
            PortType::LReal,
            matches.iter().map(|hit| Value::LReal(pick(hit))).collect(),
        )
    };
    let overlay = matches
        .iter()
        .map(|hit| {
            OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Region(Region::Rect(Rect {
                    center: Point::new(hit.x, hit.y),
                    width: f64::from(template_width) * hit.scale,
                    height: f64::from(template_height) * hit.scale,
                    angle_deg: hit.angle_deg,
                })),
            )
        })
        .collect();
    let mut values = Values::new()
        .with("found", Value::Bool(!matches.is_empty()))
        .with("positions", Value::points(&positions))
        .with("angles", numbers(|hit| hit.angle_deg))
        .with("scores", numbers(|hit| hit.score))
        .with(
            "count",
            Value::integer(IntKind::DInt, i128::try_from(matches.len()).unwrap_or(0))?,
        );
    if let Some(best) = matches.first() {
        values.insert("position", Value::Point(Point::new(best.x, best.y)));
        values.insert("angle", Value::LReal(best.angle_deg));
        values.insert("scale", Value::LReal(best.scale));
        values.insert("score", Value::LReal(best.score));
    }
    Ok(ToolOutput { values, overlay })
}
