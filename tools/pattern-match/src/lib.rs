//! Pattern match (correlation): finds where a template image appears in an image.

use std::sync::Arc;

use image::GrayImage;
use tool_api::{
    Descriptor, Environment, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind,
    ParamSpec, ParamValue, Params, Point, PortSpec, PortType, Rect, Region, SheetCell, Tool,
    ToolError, ToolOutput, Value, Values,
};
use vision_gpu::Gpu;
use vision_ops::{PoseMatch, PoseSearch, match_zncc_pose, to_gray8};

/// The tool id.
pub const ID: &str = "vision.pattern-match";

fn number(name: &str, label: &str, min: f64, max: f64, default: f64) -> ParamSpec {
    ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Number { min, max },
        default: ParamValue::Number(default),
    }
}

fn range(params: &Params, low: &str, high: &str) -> Result<(f64, f64), ToolError> {
    let (first, second) = (params.number(low)?, params.number(high)?);
    if first > second {
        return Err(ToolError::InvalidParam {
            name: low.to_owned(),
            reason: format!("must not be larger than {high}"),
        });
    }
    Ok((first, second))
}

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
            PortSpec::optional("angle", PortType::LReal),
            PortSpec::optional("scale", PortType::LReal),
            PortSpec::optional("score", PortType::LReal),
            PortSpec::required("positions", PortType::List(Box::new(PortType::Point))),
            PortSpec::required("angles", PortType::List(Box::new(PortType::LReal))),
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
            number("angle_min", "Smallest angle (degrees)", -180.0, 180.0, 0.0),
            number("angle_max", "Largest angle (degrees)", -180.0, 180.0, 0.0),
            number("scale_min", "Smallest scale", 0.25, 4.0, 1.0),
            number("scale_max", "Largest scale", 0.25, 4.0, 1.0),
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
            SheetCell {
                output: "angle".to_owned(),
                label: "Angle".to_owned(),
                dx: 1,
                dy: 2,
            },
        ],
        changelog: "First version. Zero-mean normalized cross-correlation on gray values, so \
                    it ignores overall brightness and contrast changes, searched on shrunken \
                    copies first. It also finds turned and resized parts: set the angle range \
                    (degrees, positive clockwise on screen) and the scale range. A range of one \
                    value turns that search off, and the defaults (angle 0, scale 1) find a \
                    shift only, which is fastest. Pixels of a turned template's box that lie \
                    outside the template do not count. Positions are the center of the \
                    template to a fraction of a pixel. Matches closer than half the template \
                    size to a better one are dropped. Finding nothing is a result (found is \
                    false), not a failure."
            .to_owned(),
    }
}

/// The part of the image to search, as a pixel box (left, top, right, bottom).
fn search_box((width, height): (u32, u32), region: Option<&Region>) -> (u32, u32, u32, u32) {
    let Some(region) = region else {
        return (0, 0, width, height);
    };
    let (low, high) = region.bounds();
    let clamp = |value: f64, max: u32| value.clamp(0.0, f64::from(max)) as u32;
    (
        clamp(low.x.floor(), width),
        clamp(low.y.floor(), height),
        clamp(high.x.ceil(), width),
        clamp(high.y.ceil(), height),
    )
}

/// The search area of the image: its left and top edge and its size.
type Area = (u32, u32, u32, u32);

fn find_on_cpu(
    inputs: &Values,
    area: Area,
    template: &GrayImage,
    search: &PoseSearch,
) -> Result<Vec<PoseMatch>, ToolError> {
    let image = to_gray8(inputs.image("image")?)?;
    let (left, top, width, height) = area;
    let part = image::imageops::crop_imm(&image, left, top, width, height).to_image();
    Ok(match_zncc_pose(&part, template, search))
}

fn find_on_gpu(
    gpu: &Gpu,
    inputs: &Values,
    area: Area,
    template: &GrayImage,
    search: &PoseSearch,
) -> Result<Vec<PoseMatch>, ToolError> {
    let image = gpu.input(inputs, "image")?;
    let (left, top, width, height) = area;
    let part = if (left, top, width, height) == (0, 0, image.width(), image.height()) {
        image
    } else {
        gpu.crop(&image, left, top, width, height)?
    };
    Ok(vision_gpu::match_zncc_pose(gpu, &part, template, search)?)
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let template = to_gray8(inputs.image("template")?)?;
    let (left, top, right, bottom) =
        search_box(inputs.image_size("image")?, inputs.opt_region("region")?);
    let (tw, th) = template.dimensions();
    if right.saturating_sub(left) < tw || bottom.saturating_sub(top) < th {
        return Err(ToolError::Failed(
            "the search area is smaller than the template".to_owned(),
        ));
    }
    let area = (left, top, right - left, bottom - top);
    let search = PoseSearch {
        min_score: params.number("min_score")?,
        max_matches: usize::try_from(params.integer("max_matches")?).unwrap_or(1),
        gap: f64::from(tw.min(th)) / 2.0,
        angle_range: range(params, "angle_min", "angle_max")?,
        scale_range: range(params, "scale_min", "scale_max")?,
    };
    // The GPU first. A GPU that fails (a lost device, an image too big for it) falls back to
    // the CPU, which gives the same answer.
    let found = match Gpu::from_environment(environment) {
        Some(gpu) => find_on_gpu(gpu, inputs, area, &template, &search)
            .or_else(|_| find_on_cpu(inputs, area, &template, &search))?,
        None => find_on_cpu(inputs, area, &template, &search)?,
    };
    let matches: Vec<PoseMatch> = found
        .into_iter()
        .map(|hit| PoseMatch {
            x: hit.x + f64::from(left),
            y: hit.y + f64::from(top),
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
                    width: f64::from(tw) * hit.scale,
                    height: f64::from(th) * hit.scale,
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

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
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
            hits.iter().any(|hit| hit.distance_to(position) < 0.1),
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
                < 0.1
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

    #[test]
    fn a_turned_and_resized_part_is_found_when_the_ranges_allow_it() -> Result<(), ToolError> {
        let part = testkit::part();
        let mut pixels = vec![100_u8; 160 * 120];
        testkit::paste_posed(
            &mut pixels,
            160,
            &part,
            testkit::PART_SIZE.0,
            (90.0, 60.0),
            20.0,
            1.2,
        );
        let image = Image::from_u8(160, 120, Layout::Mono, pixels)?;
        let template = Image::from_u8(
            testkit::PART_SIZE.0 as u32,
            testkit::PART_SIZE.1 as u32,
            Layout::Mono,
            part,
        )?;
        let inputs = Values::new()
            .with("image", Value::Image(image))
            .with("template", Value::Image(template));
        let shift_only = execute(tool().as_ref(), &inputs, &Params::new())?;
        assert_eq!(shift_only.values.flag("found"), Ok(false));
        let ranges = Params::new()
            .with("min_score", ParamValue::Number(0.8))
            .with("angle_min", ParamValue::Number(-30.0))
            .with("angle_max", ParamValue::Number(30.0))
            .with("scale_min", ParamValue::Number(0.9))
            .with("scale_max", ParamValue::Number(1.4));
        let output = execute(tool().as_ref(), &inputs, &ranges)?;
        assert_eq!(output.values.flag("found"), Ok(true));
        assert!(
            output
                .values
                .point("position")?
                .distance_to(Point::new(90.0, 60.0))
                < 2.0
        );
        assert!((output.values.number("angle")? - 20.0).abs() < 3.0);
        assert!((output.values.number("scale")? - 1.2).abs() < 0.07);
        let backwards = Params::new()
            .with("scale_min", ParamValue::Number(1.5))
            .with("scale_max", ParamValue::Number(1.0));
        assert!(matches!(
            execute(tool().as_ref(), &inputs, &backwards),
            Err(ToolError::InvalidParam { .. })
        ));
        Ok(())
    }

    /// An environment that offers the software GPU to the tool.
    struct OnGpu(Gpu);

    impl Environment for OnGpu {
        fn grab(&self, device: &str, _: &Params) -> Result<Image, ToolError> {
            Err(ToolError::Failed(format!("no device '{device}'")))
        }

        fn accelerator(&self) -> Option<&(dyn std::any::Any + Send + Sync)> {
            Some(&self.0)
        }
    }

    #[test]
    fn the_gpu_and_the_cpu_find_the_same_part() -> Result<(), Box<dyn std::error::Error>> {
        let part = testkit::part();
        let mut pixels = vec![100_u8; 160 * 120];
        testkit::paste_posed(
            &mut pixels,
            160,
            &part,
            testkit::PART_SIZE.0,
            (90.0, 60.0),
            20.0,
            1.2,
        );
        let image = Image::from_u8(160, 120, Layout::Mono, pixels)?;
        let template = Image::from_u8(
            testkit::PART_SIZE.0 as u32,
            testkit::PART_SIZE.1 as u32,
            Layout::Mono,
            part,
        )?;
        let ranges = Params::new()
            .with("min_score", ParamValue::Number(0.8))
            .with("angle_min", ParamValue::Number(-30.0))
            .with("angle_max", ParamValue::Number(30.0))
            .with("scale_min", ParamValue::Number(0.9))
            .with("scale_max", ParamValue::Number(1.4));
        let gpu = OnGpu(Gpu::new(vision_gpu::Preference::Software)?);
        let on_cpu = Values::new()
            .with("image", Value::Image(image.clone()))
            .with("template", Value::Image(template.clone()));
        // The same image, already on the GPU as the output of another tool.
        let on_gpu = Values::new()
            .with("image", Gpu::value(gpu.0.upload(&image)?))
            .with("template", Value::Image(template));
        let cpu = tool_api::execute(tool().as_ref(), &on_cpu, &ranges)?;
        let first = tool_api::execute_in(tool().as_ref(), &on_cpu, &ranges, &gpu)?;
        let second = tool_api::execute_in(tool().as_ref(), &on_gpu, &ranges, &gpu)?;
        for run in [&first, &second] {
            assert_eq!(run.values.flag("found"), Ok(true));
            let (a, b) = (run.values.point("position")?, cpu.values.point("position")?);
            assert!(a.distance_to(b) < 0.7, "{a:?} {b:?}");
            assert!((run.values.number("angle")? - cpu.values.number("angle")?).abs() < 2.0);
            assert!((run.values.number("score")? - cpu.values.number("score")?).abs() < 0.03);
        }
        // A search area cuts the image on the GPU too.
        let region = Region::Rect(Rect::axis_aligned(60.0, 20.0, 80.0, 80.0));
        let inside = on_gpu.clone().with("region", Value::Region(region));
        let limited = tool_api::execute_in(tool().as_ref(), &inside, &ranges, &gpu)?;
        assert!(
            limited
                .values
                .point("position")?
                .distance_to(Point::new(90.0, 60.0))
                < 1.5
        );
        Ok(())
    }
}
