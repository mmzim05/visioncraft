//! Pattern match (correlation): finds where a template image appears in an image.

use std::sync::Arc;

use image::GrayImage;
use tool_api::{
    Descriptor, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec,
    ParamValue, Params, Point, PortSpec, PortType, Rect, Region, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_ops::{match_zncc, to_gray8};

/// The tool id.
pub const ID: &str = "vision.pattern-match";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Pattern match (correlation)".to_owned(),
        category: "Locate".to_owned(),
        keywords: [
            "template",
            "find part",
            "locate",
            "normalized cross correlation",
            "ncc",
            "model",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::required("template", PortType::Image),
            PortSpec::optional("region", PortType::Region),
        ],
        outputs: vec![
            PortSpec::required("found", PortType::Bool),
            PortSpec::optional("position", PortType::Point),
            PortSpec::optional("score", PortType::LReal),
            PortSpec::required("positions", PortType::List(Box::new(PortType::Point))),
            PortSpec::required("scores", PortType::List(Box::new(PortType::LReal))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
        ],
        params: vec![
            ParamSpec {
                name: "min_score".to_owned(),
                label: "Smallest score (0 to 1)".to_owned(),
                kind: ParamKind::Number { min: 0.0, max: 1.0 },
                default: ParamValue::Number(0.8),
            },
            ParamSpec {
                name: "max_matches".to_owned(),
                label: "Most matches".to_owned(),
                kind: ParamKind::Integer { min: 1, max: 1000 },
                default: ParamValue::Integer(1),
            },
        ],
        sheet: vec![
            SheetCell {
                output: "found".to_owned(),
                label: "Found".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "score".to_owned(),
                label: "Score".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog: "First version. Zero-mean normalized cross-correlation on gray values, so \
                    it ignores overall brightness and contrast changes, searched on shrunken \
                    copies first. It finds a shift only: no rotation \
                    or scale. Positions are the center of the template. Matches closer than half \
                    the template size to a better one are dropped. Finding nothing is a result \
                    (found is false), not a failure."
            .to_owned(),
    }
}

/// The part of the image to search, as a pixel box (left, top, right, bottom).
fn search_box(image: &GrayImage, region: Option<&Region>) -> (u32, u32, u32, u32) {
    let Some(region) = region else {
        return (0, 0, image.width(), image.height());
    };
    let (low, high) = region.bounds();
    let clamp = |value: f64, max: u32| value.clamp(0.0, f64::from(max)) as u32;
    (
        clamp(low.x.floor(), image.width()),
        clamp(low.y.floor(), image.height()),
        clamp(high.x.ceil(), image.width()),
        clamp(high.y.ceil(), image.height()),
    )
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let image = to_gray8(inputs.image("image")?)?;
    let template = to_gray8(inputs.image("template")?)?;
    let (left, top, right, bottom) = search_box(&image, inputs.opt_region("region")?);
    let (tw, th) = template.dimensions();
    if right.saturating_sub(left) < tw || bottom.saturating_sub(top) < th {
        return Err(ToolError::Failed(
            "the search area is smaller than the template".to_owned(),
        ));
    }
    let area = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let limit = usize::try_from(params.integer("max_matches")?).unwrap_or(1);
    let gap = f64::from(tw.min(th)) / 2.0;
    let found = match_zncc(&area, &template, params.number("min_score")?, limit, gap);
    let matches: Vec<(f64, Point)> = found
        .iter()
        .map(|hit| {
            let center = Point::new(
                f64::from(left + hit.x) + f64::from(tw) / 2.0,
                f64::from(top + hit.y) + f64::from(th) / 2.0,
            );
            (hit.score, center)
        })
        .collect();
    let positions: Vec<Point> = matches.iter().map(|(_, p)| *p).collect();
    let scores: Vec<Value> = matches.iter().map(|(s, _)| Value::LReal(*s)).collect();
    let mut overlay = Vec::new();
    for position in &positions {
        let rect = Rect::axis_aligned(
            position.x - f64::from(tw) / 2.0,
            position.y - f64::from(th) / 2.0,
            f64::from(tw),
            f64::from(th),
        );
        overlay.push(OverlayItem::new(
            OverlayRole::Found,
            OverlayShape::Region(Region::Rect(rect)),
        ));
    }
    let mut values = Values::new()
        .with("found", Value::Bool(!matches.is_empty()))
        .with("positions", Value::points(&positions))
        .with("scores", Value::list(PortType::LReal, scores))
        .with(
            "count",
            Value::integer(IntKind::DInt, i128::try_from(matches.len()).unwrap_or(0))?,
        );
    if let Some((score, position)) = matches.first() {
        values.insert("position", Value::Point(*position));
        values.insert("score", Value::LReal(*score));
    }
    Ok(ToolOutput { values, overlay })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, execute};

    use super::*;

    /// Deterministic noise, so the template is distinctive.
    fn noise(width: u32, height: u32, seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..width * height)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect()
    }

    /// A 80 x 50 scene with the 12 x 10 pattern pasted at (30, 15) and again at (55, 30).
    fn scene() -> Result<(Image, Image), ToolError> {
        let pattern = noise(12, 10, 7);
        let mut pixels = noise(80, 50, 99);
        for (at_x, at_y) in [(30usize, 15usize), (55, 30)] {
            for y in 0..10 {
                for x in 0..12 {
                    pixels[(at_y + y) * 80 + at_x + x] = pattern[y * 12 + x];
                }
            }
        }
        Ok((
            Image::from_u8(80, 50, Layout::Mono, pixels)?,
            Image::from_u8(12, 10, Layout::Mono, pattern)?,
        ))
    }

    fn find(extra: Params) -> Result<ToolOutput, ToolError> {
        let (image, template) = scene()?;
        let inputs = Values::new()
            .with("image", Value::Image(image))
            .with("template", Value::Image(template));
        execute(tool().as_ref(), &inputs, &extra)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_pasted_pattern_is_found_at_its_center() -> Result<(), ToolError> {
        let output = find(Params::new().with("max_matches", ParamValue::Integer(1)))?;
        assert_eq!(output.values.flag("found"), Ok(true));
        let position = output.values.point("position")?;
        let hits = [Point::new(36.0, 20.0), Point::new(61.0, 35.0)];
        assert!(
            hits.iter().any(|hit| hit.distance_to(position) < 0.01),
            "{position:?}"
        );
        assert!(output.values.number("score")? > 0.99);
        Ok(())
    }

    #[test]
    fn both_copies_are_found_and_a_region_limits_the_search() -> Result<(), ToolError> {
        let output = find(Params::new().with("max_matches", ParamValue::Integer(5)))?;
        assert_eq!(output.values.integer("count")?, 2);
        let (image, template) = scene()?;
        let region = Region::Rect(Rect::axis_aligned(40.0, 20.0, 40.0, 30.0));
        let inputs = Values::new()
            .with("image", Value::Image(image))
            .with("template", Value::Image(template))
            .with("region", Value::Region(region));
        let limited = execute(
            tool().as_ref(),
            &inputs,
            &Params::new().with("max_matches", ParamValue::Integer(5)),
        )?;
        assert_eq!(limited.values.integer("count")?, 1);
        assert!(
            limited
                .values
                .point("position")?
                .distance_to(Point::new(61.0, 35.0))
                < 0.01
        );
        Ok(())
    }

    #[test]
    fn a_missing_pattern_is_not_found_and_a_tiny_search_area_fails() -> Result<(), ToolError> {
        let (_, template) = scene()?;
        let blank = Image::from_u8(80, 50, Layout::Mono, noise(80, 50, 5))?;
        let inputs = Values::new()
            .with("image", Value::Image(blank))
            .with("template", Value::Image(template.clone()));
        let output = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(output.values.flag("found"), Ok(false));
        let small = Image::from_u8(5, 5, Layout::Mono, vec![0; 25])?;
        let inputs = Values::new()
            .with("image", Value::Image(small))
            .with("template", Value::Image(template));
        assert!(execute(tool().as_ref(), &inputs, &Params::new()).is_err());
        Ok(())
    }
}
