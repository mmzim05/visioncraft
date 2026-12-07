//! Crop: cuts out the part of an image that a region covers.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, Image, ParamKind, ParamSpec, ParamValue, Params, Point, PortSpec, PortType,
    Rect, Region, Samples, SheetCell, Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.crop";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Crop".to_owned(),
        category: "Image preparation".to_owned(),
        keywords: ["cut", "roi", "region of interest", "window"]
            .map(str::to_owned)
            .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::required("offset", PortType::Point),
        ],
        params: vec![ParamSpec {
            name: "region".to_owned(),
            label: "Region".to_owned(),
            kind: ParamKind::Region,
            default: ParamValue::Region(Region::Rect(Rect::axis_aligned(0.0, 0.0, 64.0, 64.0))),
        }],
        sheet: vec![SheetCell {
            output: "offset".to_owned(),
            label: "Offset".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog:
            "First version. Crops to the box around the region, cut to the image. The offset \
                    is where the crop starts in the input image."
                .to_owned(),
    }
}

/// Copies a window out of a buffer of `channels` samples per pixel.
fn window<T: Copy>(
    data: &[T],
    width: usize,
    channels: usize,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
) -> Vec<T> {
    let mut out = Vec::with_capacity(w * h * channels);
    for row in y..y + h {
        let start = (row * width + x) * channels;
        out.extend_from_slice(&data[start..start + w * channels]);
    }
    out
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let image = inputs.image("image")?;
    let (low, high) = params.region("region")?.bounds();
    let clamp = |value: f64, max: u32| value.floor().clamp(0.0, f64::from(max)) as usize;
    let (x0, y0) = (clamp(low.x, image.width()), clamp(low.y, image.height()));
    let x1 = (high.x.ceil().clamp(0.0, f64::from(image.width())) as usize).max(x0);
    let y1 = (high.y.ceil().clamp(0.0, f64::from(image.height())) as usize).max(y0);
    let (w, h) = (x1 - x0, y1 - y0);
    if w == 0 || h == 0 {
        return Err(ToolError::Failed(
            "the region does not overlap the image".to_owned(),
        ));
    }
    let (width, channels) = (image.width() as usize, image.channels());
    let (out_w, out_h) = (
        u32::try_from(w).unwrap_or(u32::MAX),
        u32::try_from(h).unwrap_or(u32::MAX),
    );
    let samples = match image.samples() {
        Samples::U8(data) => Samples::U8(window(data, width, channels, x0, y0, w, h).into()),
        Samples::U16(data) => Samples::U16(window(data, width, channels, x0, y0, w, h).into()),
        Samples::F32(data) => Samples::F32(window(data, width, channels, x0, y0, w, h).into()),
    };
    let cropped = Image::new(out_w, out_h, image.format(), samples)?;
    Ok(ToolOutput {
        values: Values::new()
            .with("image", Value::Image(cropped))
            .with("offset", Value::Point(Point::new(x0 as f64, y0 as f64))),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Layout, execute};

    use super::*;

    fn numbered(width: u32, height: u32) -> Result<Image, ToolError> {
        Image::from_u8(
            width,
            height,
            Layout::Mono,
            (0..width * height).map(|i| i as u8).collect(),
        )
    }

    fn crop(image: Image, region: Region) -> Result<ToolOutput, ToolError> {
        let inputs = Values::new().with("image", Value::Image(image));
        execute(
            tool().as_ref(),
            &inputs,
            &Params::new().with("region", ParamValue::Region(region)),
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn crop_copies_the_window_and_reports_the_offset() -> Result<(), ToolError> {
        let output = crop(
            numbered(6, 6)?,
            Region::Rect(Rect::axis_aligned(2.0, 1.0, 3.0, 2.0)),
        )?;
        let image = output.values.image("image")?;
        assert_eq!((image.width(), image.height()), (3, 2));
        assert_eq!(image.data_u8(), Some(&[8u8, 9, 10, 14, 15, 16][..]));
        assert_eq!(output.values.point("offset")?, Point::new(2.0, 1.0));
        Ok(())
    }

    #[test]
    fn crop_is_cut_to_the_image_and_rejects_a_region_outside() -> Result<(), ToolError> {
        let output = crop(
            numbered(4, 4)?,
            Region::Rect(Rect::axis_aligned(2.0, 2.0, 10.0, 10.0)),
        )?;
        assert_eq!(output.values.image("image")?.width(), 2);
        let outside = crop(
            numbered(4, 4)?,
            Region::Rect(Rect::axis_aligned(20.0, 20.0, 5.0, 5.0)),
        );
        assert!(outside.is_err());
        Ok(())
    }

    #[test]
    fn crop_keeps_color_and_sixteen_bit_formats() -> Result<(), ToolError> {
        let rgb = Image::from_u8(2, 2, Layout::Rgb, (0..12).collect())?;
        let output = crop(rgb, Region::Rect(Rect::axis_aligned(1.0, 0.0, 1.0, 2.0)))?;
        assert_eq!(
            output.values.image("image")?.data_u8(),
            Some(&[3u8, 4, 5, 9, 10, 11][..])
        );
        let deep = Image::from_u16(2, 1, Layout::Mono, 12, vec![100, 4000])?;
        let output = crop(deep, Region::Rect(Rect::axis_aligned(1.0, 0.0, 1.0, 1.0)))?;
        let result = output.values.image("image")?;
        assert_eq!(result.data_u16(), Some(&[4000u16][..]));
        assert_eq!(result.format().bit_depth(), 12);
        Ok(())
    }

    #[test]
    fn golden_crop_a_window_of_the_scene() -> Result<(), ToolError> {
        let region = Region::Rect(Rect::axis_aligned(10.0, 8.0, 30.0, 24.0));
        let inputs = Values::new().with("image", Value::Image(testkit::scene()));
        let output = execute(
            tool().as_ref(),
            &inputs,
            &Params::new().with("region", ParamValue::Region(region)),
        )?;
        testkit::assert_golden!(output.values.image("image")?, "crop_a_window_of_the_scene");
        Ok(())
    }
}
