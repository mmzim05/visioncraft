//! ID: reads barcodes and 2D codes (QR, Data Matrix, Code 128 and more) with `rxing`.

use std::sync::Arc;

use rxing::helpers::{detect_in_luma_with_hints, detect_multiple_in_luma_with_hints};
use rxing::{BarcodeFormat, DecodeHints, RXingResult};
use tool_api::{
    Descriptor, FnTool, IntKind, OverlayItem, OverlayRole, OverlayShape, ParamKind, ParamSpec,
    ParamValue, Params, Point, PortSpec, PortType, SheetCell, Tool, ToolError, ToolOutput, Value,
    Values,
};
use vision_ops::to_gray8;

/// The tool id.
pub const ID: &str = "vision.id";

const FORMATS: [(&str, Option<BarcodeFormat>); 12] = [
    ("any", None),
    ("qr", Some(BarcodeFormat::QR_CODE)),
    ("data matrix", Some(BarcodeFormat::DATA_MATRIX)),
    ("code 128", Some(BarcodeFormat::CODE_128)),
    ("code 39", Some(BarcodeFormat::CODE_39)),
    ("ean 13", Some(BarcodeFormat::EAN_13)),
    ("ean 8", Some(BarcodeFormat::EAN_8)),
    ("upc a", Some(BarcodeFormat::UPC_A)),
    ("itf", Some(BarcodeFormat::ITF)),
    ("pdf417", Some(BarcodeFormat::PDF_417)),
    ("aztec", Some(BarcodeFormat::AZTEC)),
    ("codabar", Some(BarcodeFormat::CODABAR)),
];

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "ID (barcodes and 2D codes)".to_owned(),
        category: "Locate".to_owned(),
        keywords: [
            "barcode",
            "qr",
            "data matrix",
            "datamatrix",
            "code 128",
            "read code",
            "scan",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("found", PortType::Bool),
            PortSpec::optional("text", PortType::Text),
            PortSpec::optional("format", PortType::Text),
            PortSpec::optional("position", PortType::Point),
            PortSpec::required("texts", PortType::List(Box::new(PortType::Text))),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
        ],
        params: vec![
            ParamSpec {
                name: "format".to_owned(),
                label: "Code type".to_owned(),
                kind: ParamKind::Choice {
                    options: FORMATS.iter().map(|(name, _)| (*name).to_owned()).collect(),
                },
                default: ParamValue::Choice("any".to_owned()),
            },
            ParamSpec {
                name: "multiple".to_owned(),
                label: "Read every code in the image".to_owned(),
                kind: ParamKind::Bool,
                default: ParamValue::Bool(false),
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
                output: "text".to_owned(),
                label: "Text".to_owned(),
                dx: 1,
                dy: 1,
            },
        ],
        changelog: "First version, built on rxing. text, format and position describe the first \
                    code; texts lists all of them when 'read every code' is on. Finding no code is \
                    a result (found is false), not a failure."
            .to_owned(),
    }
}

fn center_of(result: &RXingResult) -> Option<Point> {
    let points = result.getRXingResultPoints();
    if points.is_empty() {
        return None;
    }
    let count = points.len() as f64;
    let x = points.iter().map(|p| f64::from(p.x)).sum::<f64>() / count;
    let y = points.iter().map(|p| f64::from(p.y)).sum::<f64>() / count;
    Some(Point::new(x, y))
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let (width, height) = gray.dimensions();
    let wanted = FORMATS
        .iter()
        .find(|(name, _)| *name == params.text("format").unwrap_or("any"))
        .and_then(|(_, format)| *format);
    let mut hints = DecodeHints::default();
    if let Some(format) = wanted {
        hints.PossibleFormats = Some([format].into_iter().collect());
    }
    let luma = gray.into_raw();
    // rxing reports "nothing found" as an error: treat every decode error as no result.
    let results: Vec<RXingResult> = if params.flag("multiple")? {
        detect_multiple_in_luma_with_hints(luma, width, height, &mut hints).unwrap_or_default()
    } else {
        detect_in_luma_with_hints(luma, width, height, None, &mut hints)
            .into_iter()
            .collect()
    };
    let texts: Vec<Value> = results
        .iter()
        .map(|r| Value::Text(r.getText().to_owned()))
        .collect();
    let mut values = Values::new()
        .with("found", Value::Bool(!results.is_empty()))
        .with(
            "count",
            Value::integer(IntKind::DInt, i128::try_from(results.len()).unwrap_or(0))?,
        )
        .with("texts", Value::list(PortType::Text, texts));
    let mut overlay = Vec::new();
    for result in &results {
        if let Some(center) = center_of(result) {
            overlay.push(OverlayItem::new(
                OverlayRole::Found,
                OverlayShape::Point(center),
            ));
        }
    }
    if let Some(first) = results.first() {
        values.insert("text", Value::Text(first.getText().to_owned()));
        values.insert("format", Value::Text(first.getBarcodeFormat().to_string()));
        if let Some(center) = center_of(first) {
            values.insert("position", Value::Point(center));
        }
    }
    Ok(ToolOutput { values, overlay })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use rxing::{MultiFormatWriter, Writer};
    use tool_api::{Image, Layout, execute};

    use super::*;

    /// Draws a code on a white page with a margin, as a gray image.
    fn render(text: &str, format: BarcodeFormat, size: u32) -> Result<Image, ToolError> {
        let matrix = MultiFormatWriter
            .encode(
                text,
                &format,
                i32::try_from(size).unwrap_or(0),
                i32::try_from(size).unwrap_or(0),
            )
            .map_err(|error| ToolError::Failed(error.to_string()))?;
        let page = size + 40;
        let mut pixels = vec![255u8; (page * page) as usize];
        for y in 0..matrix.getHeight().min(size) {
            for x in 0..matrix.getWidth().min(size) {
                if matrix.get(x, y) {
                    pixels[((y + 20) * page + x + 20) as usize] = 0;
                }
            }
        }
        Image::from_u8(page, page, Layout::Mono, pixels)
    }

    fn read(image: Image, params: &Params) -> Result<ToolOutput, ToolError> {
        execute(
            tool().as_ref(),
            &Values::new().with("image", Value::Image(image)),
            params,
        )
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_qr_code_is_read() -> Result<(), ToolError> {
        let output = read(
            render("VisionCraft 123", BarcodeFormat::QR_CODE, 200)?,
            &Params::new(),
        )?;
        assert_eq!(output.values.flag("found"), Ok(true));
        assert_eq!(output.values.text("text")?, "VisionCraft 123");
        assert_eq!(output.values.integer("count")?, 1);
        let position = output.values.point("position")?;
        assert!(
            position.distance_to(Point::new(120.0, 120.0)) < 40.0,
            "{position:?}"
        );
        Ok(())
    }

    #[test]
    fn a_code_128_barcode_is_read_when_asked_for() -> Result<(), ToolError> {
        let image = render("LOT-4711", BarcodeFormat::CODE_128, 300)?;
        let params = Params::new().with("format", ParamValue::Choice("code 128".to_owned()));
        let output = read(image, &params)?;
        assert_eq!(output.values.text("text")?, "LOT-4711");
        let wrong = Params::new().with("format", ParamValue::Choice("qr".to_owned()));
        assert_eq!(
            read(render("LOT-4711", BarcodeFormat::CODE_128, 300)?, &wrong)?
                .values
                .flag("found"),
            Ok(false)
        );
        Ok(())
    }

    #[test]
    fn no_code_is_not_a_failure() -> Result<(), ToolError> {
        let blank = Image::from_u8(100, 100, Layout::Mono, vec![200; 10_000])?;
        let output = read(blank, &Params::new())?;
        assert_eq!(output.values.flag("found"), Ok(false));
        assert_eq!(output.values.integer("count")?, 0);
        assert!(output.values.get("text").is_none());
        Ok(())
    }
}
