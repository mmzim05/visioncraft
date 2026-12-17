//! Pattern match (edge-based): finds a template by the direction of its edges, so the part
//! may be turned, scaled, partly hidden or lit differently.

use std::sync::Arc;

use image::GrayImage;
use tool_api::{
    Descriptor, Environment, FnTool, ParamSpec, Params, SheetCell, Tool, ToolError, ToolOutput,
    Values,
};
#[cfg(test)]
use tool_api::{Point, Rect, Region, Value};
use vision_gpu::Gpu;
#[cfg(test)]
#[cfg(test)]
use vision_toolkit::match_shape;
use vision_toolkit::{
    Area, Sense, ShapeMatch, ShapeSearch, locate_head_params, locate_inputs, locate_output,
    locate_outputs, locate_pose_params, range, relative_scene_limit, search_area, to_gray8,
};

/// The tool id.
pub const ID: &str = "vision.pattern-match-edge";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Pattern match (edge-based)".to_owned(),
        category: "Locate".to_owned(),
        keywords: [
            "template",
            "find part",
            "locate",
            "shape",
            "edge",
            "rotation",
            "scale",
            "patmax",
            "model",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: locate_inputs(),
        outputs: locate_outputs(),
        params: [
            locate_head_params(0.7),
            vec![
                ParamSpec::number(
                    "contrast",
                    "Smallest edge contrast (gray levels)",
                    1.0,
                    255.0,
                    12.0,
                ),
                ParamSpec::number(
                    "scene_contrast",
                    "Smallest edge contrast in the picture (0 = automatic)",
                    0.0,
                    255.0,
                    0.0,
                ),
            ],
            locate_pose_params((-15.0, 15.0)),
            vec![ParamSpec::choice(
                "polarity",
                "Edge direction",
                &["same", "either"],
                "same",
            )],
        ]
        .concat(),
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
        changelog: "First version. Matches the direction of the template's edges, so it ignores \
                    brightness and contrast as long as the picture's edges stay above the \
                    smallest edge contrast; for a much dimmer picture than the template, set \
                    the picture's own lower limit. A part that is partly hidden only loses the \
                    edges that are missing. Searches the angle range, and the scale range when \
                    it is wider than a single value, on shrunken copies first. Positions are the \
                    center of the template to a fraction of a pixel. The angle is in degrees, \
                    positive clockwise on screen. With edge direction set to either, a part that \
                    is dark on light matches a template that is light on dark. Matches closer \
                    than half the template size to a better one are dropped. Finding nothing is \
                    a result (found is false), not a failure."
            .to_owned(),
    }
}

#[cfg(test)]
fn find_on_cpu(
    inputs: &Values,
    area: Area,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<ShapeMatch>, ToolError> {
    let image = to_gray8(inputs.image("image")?)?;
    let (left, top, width, height) = area;
    let part = image::imageops::crop_imm(&image, left, top, width, height).to_image();
    match_shape(&part, template, search)
}

fn find_on_gpu(
    gpu: &Gpu,
    inputs: &Values,
    area: Area,
    template: &GrayImage,
    search: &ShapeSearch,
) -> Result<Vec<ShapeMatch>, ToolError> {
    let part = gpu.input_area(inputs, "image", area)?;
    Ok(vision_gpu::match_shape(gpu, &part, template, search)?)
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let template = to_gray8(inputs.image("template")?)?;
    let area = search_area(
        inputs.image_size("image")?,
        inputs.opt_region("region")?,
        template.dimensions(),
    )?;
    let mut search = ShapeSearch {
        min_score: params.number("min_score")?,
        max_matches: usize::try_from(params.integer("max_matches")?).unwrap_or(1),
        gap: f64::from(template.width().min(template.height())) / 2.0,
        contrast: params.number("contrast")?,
        scene_contrast: params.number("scene_contrast")?,
        angle_range: range(params, "angle_min", "angle_max")?,
        scale_range: range(params, "scale_min", "scale_max")?,
        sense: match params.text("polarity")? {
            "either" => Sense::Either,
            _ => Sense::Same,
        },
    };
    if search.scene_contrast <= 0.0 {
        // Automatic: a dimmer or flatter picture gets a lower limit, as its edges are weaker.
        let (left, top, width, height) = area;
        let scene = to_gray8(inputs.image("image")?)?;
        let scene = image::imageops::crop_imm(&scene, left, top, width, height).to_image();
        search.scene_contrast = relative_scene_limit(&scene, &template, search.contrast);
    }
    let found = match Gpu::from_environment(environment) {
        Some(gpu) => find_on_gpu(gpu, inputs, area, &template, &search)?,
        // Only a test has no GPU: it runs the CPU version the GPU result is compared with.
        #[cfg(test)]
        None => find_on_cpu(inputs, area, &template, &search)?,
        #[cfg(not(test))]
        None => return Err(vision_gpu::no_gpu()),
    };
    locate_output(
        found.into_iter().map(Into::into).collect(),
        area,
        template.dimensions(),
    )
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_accelerator(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use testkit::{PART_SIZE, part, paste_posed};
    use tool_api::ParamValue;
    use tool_api::{Image, Layout, execute};

    use super::*;

    const WIDTH: usize = 160;
    const HEIGHT: usize = 120;

    fn template() -> Result<Image, ToolError> {
        Image::from_u8(PART_SIZE.0 as u32, PART_SIZE.1 as u32, Layout::Mono, part())
    }

    fn scene(poses: &[((f64, f64), f64, f64)]) -> Result<Image, ToolError> {
        let mut pixels = vec![100_u8; WIDTH * HEIGHT];
        for (center, angle, scale) in poses {
            paste_posed(
                &mut pixels,
                WIDTH,
                &part(),
                PART_SIZE.0,
                *center,
                *angle,
                *scale,
            );
        }
        Image::from_u8(WIDTH as u32, HEIGHT as u32, Layout::Mono, pixels)
    }

    fn find(image: Image, extra: Params, region: Option<Region>) -> Result<ToolOutput, ToolError> {
        let mut inputs = Values::new()
            .with("image", Value::Image(image))
            .with("template", Value::Image(template()?));
        if let Some(region) = region {
            inputs.insert("region", Value::Region(region));
        }
        execute(tool().as_ref(), &inputs, &extra)
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_turned_part_is_found_with_its_pose_and_an_overlay() -> Result<(), ToolError> {
        let output = find(scene(&[((90.0, 60.0), 20.0, 1.0)])?, Params::new(), None)?;
        assert_eq!(output.values.flag("found"), Ok(true));
        let position = output.values.point("position")?;
        assert!(
            position.distance_to(Point::new(90.0, 60.0)) < 1.5,
            "{position:?}"
        );
        assert!((output.values.number("angle")? - 20.0).abs() < 3.0);
        assert!((output.values.number("scale")? - 1.0).abs() < 1e-9);
        assert!(output.values.number("score")? > 0.85);
        assert_eq!(output.overlay.len(), 1);
        Ok(())
    }

    #[test]
    fn a_region_limits_the_search_and_positions_stay_in_image_coordinates() -> Result<(), ToolError>
    {
        let image = scene(&[((45.0, 40.0), 0.0, 1.0), ((115.0, 80.0), 0.0, 1.0)])?;
        let extra = Params::new().with("max_matches", ParamValue::Integer(5));
        let all = find(image.clone(), extra.clone(), None)?;
        assert_eq!(all.values.integer("count")?, 2);
        let right = Region::Rect(Rect::axis_aligned(80.0, 0.0, 80.0, 120.0));
        let limited = find(image, extra, Some(right))?;
        assert_eq!(limited.values.integer("count")?, 1);
        assert!(
            limited
                .values
                .point("position")?
                .distance_to(Point::new(115.0, 80.0))
                < 1.5
        );
        Ok(())
    }

    #[test]
    fn nothing_found_is_a_result_and_bad_settings_are_errors() -> Result<(), ToolError> {
        let blank = find(scene(&[])?, Params::new(), None)?;
        assert_eq!(blank.values.flag("found"), Ok(false));
        assert_eq!(blank.values.integer("count")?, 0);
        let backwards = Params::new()
            .with("angle_min", ParamValue::Number(10.0))
            .with("angle_max", ParamValue::Number(-10.0));
        assert!(matches!(
            find(scene(&[])?, backwards, None),
            Err(ToolError::InvalidParam { .. })
        ));
        let small = Image::from_u8(5, 5, Layout::Mono, vec![0; 25])?;
        assert!(find(small, Params::new(), None).is_err());
        Ok(())
    }

    #[test]
    fn either_polarity_finds_the_inverted_part() -> Result<(), ToolError> {
        let normal = scene(&[((90.0, 60.0), 0.0, 1.0)])?;
        let inverted = Image::from_u8(
            WIDTH as u32,
            HEIGHT as u32,
            Layout::Mono,
            to_gray8(&normal)?
                .into_raw()
                .iter()
                .map(|v| 255 - v)
                .collect(),
        )?;
        let same = find(inverted.clone(), Params::new(), None)?;
        assert_eq!(same.values.flag("found"), Ok(false));
        let either = find(
            inverted,
            Params::new().with("polarity", ParamValue::Choice("either".to_owned())),
            None,
        )?;
        assert_eq!(either.values.flag("found"), Ok(true));
        Ok(())
    }

    #[test]
    fn the_gpu_and_the_cpu_find_the_same_part() -> Result<(), Box<dyn std::error::Error>> {
        let image = scene(&[((90.0, 60.0), 20.0, 1.2)])?;
        let ranges = Params::new()
            .with("angle_min", ParamValue::Number(-30.0))
            .with("angle_max", ParamValue::Number(30.0))
            .with("scale_min", ParamValue::Number(0.9))
            .with("scale_max", ParamValue::Number(1.4));
        let gpu = vision_gpu::GpuOnly::software()?;
        let on_cpu = Values::new()
            .with("image", Value::Image(image.clone()))
            .with("template", Value::Image(template()?));
        // The same image, already on the GPU as the output of another tool.
        let on_gpu = Values::new()
            .with("image", Gpu::value(gpu.gpu().upload(&image)?))
            .with("template", Value::Image(template()?));
        let cpu = tool_api::execute(tool().as_ref(), &on_cpu, &ranges)?;
        let first = tool_api::execute_in(tool().as_ref(), &on_cpu, &ranges, &gpu)?;
        let second = tool_api::execute_in(tool().as_ref(), &on_gpu, &ranges, &gpu)?;
        for run in [&first, &second] {
            assert_eq!(run.values.flag("found"), Ok(true));
            let (a, b) = (run.values.point("position")?, cpu.values.point("position")?);
            assert!(a.distance_to(b) < 1.0, "{a:?} {b:?}");
            assert!((run.values.number("angle")? - cpu.values.number("angle")?).abs() < 3.0);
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
                < 2.0
        );
        vision_gpu::testing::assert_gpu_was_clean(gpu.gpu())?;
        Ok(())
    }
}
