//! Classic OCR and OCV: reads a line of printed capital letters and digits by comparing each
//! character with a built-in 5 by 7 font, and verifies it against the text the program expects.
//!
//! No learning is involved. The picture is cut into foreground and background at a threshold, the
//! ink is cut into characters at empty columns, each character is sampled on a 5 by 7 grid whose
//! cell is one seventh of the line's height, and it takes the font character that agrees with the
//! most of the 35 cells. This reads text drawn in the proportions of that font at a size of about
//! two pixels per cell or more, dark on light or light on dark, one line, characters that do not
//! touch. A font trained from the user's own pictures is the next step and is not built.

use std::sync::Arc;

use tool_api::{
    Descriptor, FnTool, IntKind, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool, ToolError,
    ToolOutput, Value, Values,
};
use vision_toolkit::to_gray8;

/// The tool id.
pub const ID: &str = "vision.ocr-classic";

/// The characters of the font and their rows, top to bottom, five bits each (the left cell is the
/// highest bit).
pub const FONT: [(char, [u8; 7]); 36] = [
    (
        '0',
        [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
    ),
    (
        '1',
        [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        '2',
        [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
    ),
    (
        '3',
        [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
    ),
    (
        '4',
        [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
    ),
    (
        '5',
        [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
    ),
    (
        '6',
        [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        '7',
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
    ),
    (
        '8',
        [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        '9',
        [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
    ),
    (
        'A',
        [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'B',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
    ),
    (
        'C',
        [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
    ),
    (
        'D',
        [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
    ),
    (
        'E',
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        'F',
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
    ),
    (
        'G',
        [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
    ),
    (
        'H',
        [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'I',
        [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
    ),
    (
        'J',
        [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
    ),
    (
        'K',
        [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
    ),
    (
        'L',
        [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
    ),
    (
        'M',
        [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
    ),
    (
        'N',
        [
            0b10001, 0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001,
        ],
    ),
    (
        'O',
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        'P',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
    ),
    (
        'Q',
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
    ),
    (
        'R',
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
    ),
    (
        'S',
        [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
    ),
    (
        'T',
        [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ),
    (
        'U',
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ),
    (
        'V',
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
    ),
    (
        'W',
        [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
    ),
    (
        'X',
        [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
    ),
    (
        'Y',
        [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
    ),
    (
        'Z',
        [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
    ),
];

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Classic OCR and OCV".to_owned(),
        category: "Identification".to_owned(),
        keywords: [
            "ocr",
            "ocv",
            "read text",
            "verify text",
            "characters",
            "lot number",
            "date code",
            "serial number",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![PortSpec::required("image", PortType::Image)],
        outputs: vec![
            PortSpec::required("text", PortType::Text),
            PortSpec::required("count", PortType::Integer(IntKind::DInt)),
            PortSpec::required("score", PortType::LReal),
            PortSpec::required("found", PortType::Bool),
            PortSpec::required("match", PortType::Bool),
        ],
        params: vec![
            ParamSpec::choice("polarity", "Text is", &["dark", "bright"], "dark"),
            ParamSpec::integer("threshold", "Threshold (0 to 255)", 0, 255, 128),
            ParamSpec::text("expected", "Expected text (verify when not empty)", ""),
            ParamSpec::number(
                "min_score",
                "Lowest score of a character (0 to 1)",
                0.0,
                1.0,
                0.7,
            ),
        ],
        sheet: vec![
            SheetCell {
                output: "text".to_owned(),
                label: "Text".to_owned(),
                dx: 1,
                dy: 0,
            },
            SheetCell {
                output: "match".to_owned(),
                label: "Text matches".to_owned(),
                dx: 1,
                dy: 1,
            },
            SheetCell {
                output: "score".to_owned(),
                label: "Read score".to_owned(),
                dx: 1,
                dy: 2,
            },
        ],
        changelog: "First version. One line of capital letters and digits in the proportions of a \
                    5 by 7 font, read by comparing each character with the font. With an expected \
                    text it verifies the line: match is true when the text is the same and every \
                    character scores at least the lowest score."
            .to_owned(),
    }
}

/// The columns that hold ink and the first and last row that does.
struct Ink {
    columns: Vec<bool>,
    top: usize,
    bottom: usize,
}

fn ink(foreground: &[Vec<bool>]) -> Option<Ink> {
    let width = foreground.first()?.len();
    let columns: Vec<bool> = (0..width)
        .map(|x| foreground.iter().any(|row| row[x]))
        .collect();
    let rows: Vec<usize> = (0..foreground.len())
        .filter(|&y| foreground[y].iter().any(|&on| on))
        .collect();
    Some(Ink {
        columns,
        top: *rows.first()?,
        bottom: *rows.last()?,
    })
}

/// How many of the 35 cells of a sampled character agree with a font character.
fn agreement(cells: &[[bool; 5]; 7], rows: &[u8; 7]) -> usize {
    cells
        .iter()
        .zip(rows)
        .map(|(line, bits)| {
            line.iter()
                .enumerate()
                .filter(|(column, on)| **on == (bits >> (4 - column) & 1 == 1))
                .count()
        })
        .sum()
}

/// The text of one picture, the score of each character (0 to 1), and the characters read.
fn read(foreground: &[Vec<bool>]) -> (String, Vec<f64>) {
    let Some(ink) = ink(foreground) else {
        return (String::new(), Vec::new());
    };
    let cell = (ink.bottom - ink.top + 1) as f64 / 7.0;
    let mut text = String::new();
    let mut scores = Vec::new();
    let mut x = 0;
    let mut previous_end: Option<usize> = None;
    while x < ink.columns.len() {
        if !ink.columns[x] {
            x += 1;
            continue;
        }
        let start = x;
        while x < ink.columns.len() && ink.columns[x] {
            x += 1;
        }
        let end = x;
        if let Some(before) = previous_end
            && (start - before) as f64 > 5.0 * cell
        {
            text.push(' ');
        }
        previous_end = Some(end);
        // The grid is centred on the ink of the character, one cell is a seventh of the height.
        let left = (start + end) as f64 / 2.0 - 2.5 * cell;
        let mut sampled = [[false; 5]; 7];
        for (row, line) in sampled.iter_mut().enumerate() {
            for (column, on) in line.iter_mut().enumerate() {
                let (x0, y0) = (
                    left + column as f64 * cell,
                    ink.top as f64 + row as f64 * cell,
                );
                let (mut hit, mut all) = (0u32, 0u32);
                let (xs, ys) = (x0.floor().max(0.0) as usize, y0.floor().max(0.0) as usize);
                let (xe, ye) = ((x0 + cell).ceil() as usize, (y0 + cell).ceil() as usize);
                for line in foreground.iter().take(ye).skip(ys) {
                    for &pixel in line.iter().take(xe).skip(xs) {
                        all += 1;
                        hit += u32::from(pixel);
                    }
                }
                *on = all > 0 && f64::from(hit) * 2.0 >= f64::from(all);
            }
        }
        let (best, same) = FONT
            .iter()
            .map(|(character, rows)| (*character, agreement(&sampled, rows)))
            .fold(
                ('?', 0),
                |best, next| if next.1 > best.1 { next } else { best },
            );
        text.push(best);
        scores.push(same as f64 / 35.0);
    }
    (text, scores)
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let level = u8::try_from(params.integer("threshold")?)
        .map_err(|_| ToolError::Failed("threshold out of range".to_owned()))?;
    let bright = params.text("polarity")? == "bright";
    let (width, height) = gray.dimensions();
    let foreground: Vec<Vec<bool>> = (0..height)
        .map(|y| {
            (0..width)
                .map(|x| {
                    let value = gray.get_pixel(x, y).0[0];
                    if bright {
                        value > level
                    } else {
                        value <= level
                    }
                })
                .collect()
        })
        .collect();
    let (text, scores) = read(&foreground);
    let score = if scores.is_empty() {
        0.0
    } else {
        scores.iter().sum::<f64>() / scores.len() as f64
    };
    let lowest = scores.iter().copied().fold(1.0_f64, f64::min);
    let expected = params.text("expected")?;
    let clear = lowest >= params.number("min_score")?;
    let found = !text.is_empty();
    let matches = if expected.is_empty() {
        found && clear
    } else {
        text == expected && clear
    };
    let count = i128::try_from(scores.len()).unwrap_or(i128::MAX);
    Ok(ToolOutput {
        values: Values::new()
            .with("text", Value::Text(text))
            .with("count", Value::integer(IntKind::DInt, count)?)
            .with("score", Value::LReal(score))
            .with("found", Value::Bool(found))
            .with("match", Value::Bool(matches)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::new(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use tool_api::{Image, Layout, ParamValue, execute};

    use super::*;

    /// Draws `text` in the font, `scale` pixels per cell, one cell between characters, dark on white
    /// with a margin of `scale * 2`, or the opposite when `invert`.
    pub(crate) fn draw(text: &str, scale: usize, invert: bool) -> Result<Image, ToolError> {
        let margin = scale * 2;
        let glyphs: Vec<&[u8; 7]> = text
            .chars()
            .map(|wanted| {
                FONT.iter()
                    .find(|(character, _)| *character == wanted)
                    .map(|(_, rows)| rows)
                    .unwrap_or(&[0; 7])
            })
            .collect();
        let width = margin * 2 + glyphs.len() * 6 * scale;
        let height = margin * 2 + 7 * scale;
        let (paper, ink) = if invert { (0u8, 255u8) } else { (255u8, 0u8) };
        let mut pixels = vec![paper; width * height];
        for (index, rows) in glyphs.iter().enumerate() {
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..5 {
                    if bits >> (4 - column) & 1 == 1 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let x = margin + (index * 6 + column) * scale + dx;
                                let y = margin + row * scale + dy;
                                pixels[y * width + x] = ink;
                            }
                        }
                    }
                }
            }
        }
        Image::from_u8(width as u32, height as u32, Layout::Mono, pixels)
    }

    fn read_text(image: Image, params: &Params) -> Result<ToolOutput, ToolError> {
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
    fn every_character_of_the_font_is_read_back_at_three_sizes() -> Result<(), ToolError> {
        let all: String = FONT.iter().map(|(character, _)| *character).collect();
        for scale in [2, 3, 5] {
            let output = read_text(draw(&all, scale, false)?, &Params::new())?;
            assert_eq!(output.values.text("text")?, all, "scale {scale}");
            assert_eq!(output.values.integer("count")?, 36);
            assert_eq!(output.values.number("score")?, 1.0);
        }
        Ok(())
    }

    #[test]
    fn light_text_on_dark_is_read_when_the_polarity_says_so() -> Result<(), ToolError> {
        let params = Params::new().with("polarity", ParamValue::Choice("bright".to_owned()));
        let output = read_text(draw("LOT 4711", 4, true)?, &params)?;
        assert_eq!(output.values.text("text")?, "LOT 4711");
        // With the wrong polarity the paper is the ink and nothing readable is found.
        let wrong = read_text(draw("LOT 4711", 4, true)?, &Params::new())?;
        assert_ne!(wrong.values.text("text")?, "LOT 4711");
        Ok(())
    }

    #[test]
    fn a_wide_gap_is_a_space() -> Result<(), ToolError> {
        let image = draw("AB  CD", 4, false)?;
        let output = read_text(image, &Params::new())?;
        assert_eq!(output.values.text("text")?, "AB CD");
        Ok(())
    }

    #[test]
    fn verification_matches_only_the_expected_text() -> Result<(), ToolError> {
        let expect = |text: &str| Params::new().with("expected", ParamValue::Text(text.to_owned()));
        let image = || draw("EXP 2027", 4, false);
        assert_eq!(
            read_text(image()?, &expect("EXP 2027"))?
                .values
                .flag("match"),
            Ok(true)
        );
        assert_eq!(
            read_text(image()?, &expect("EXP 2028"))?
                .values
                .flag("match"),
            Ok(false)
        );
        // With nothing expected, match says that something was read.
        assert_eq!(
            read_text(image()?, &Params::new())?.values.flag("match"),
            Ok(true)
        );
        Ok(())
    }

    #[test]
    fn a_damaged_character_lowers_the_score_and_a_blank_picture_reads_nothing()
    -> Result<(), ToolError> {
        let mut damaged = draw("HELLO", 6, false)?;
        // Wipe a block out of the first letter.
        let mut pixels = to_gray8(&damaged)?.into_raw();
        let width = damaged.width() as usize;
        for y in 12..24 {
            for x in 12..30 {
                pixels[y * width + x] = 255;
            }
        }
        damaged = Image::from_u8(damaged.width(), damaged.height(), Layout::Mono, pixels)?;
        let output = read_text(
            damaged,
            &Params::new().with("expected", ParamValue::Text("HELLO".to_owned())),
        )?;
        assert!(output.values.number("score")? < 1.0);
        let blank = Image::from_u8(30, 20, Layout::Mono, vec![255; 600])?;
        let output = read_text(blank, &Params::new())?;
        assert_eq!(output.values.text("text")?, "");
        assert_eq!(output.values.flag("found"), Ok(false));
        assert_eq!(output.values.flag("match"), Ok(false));
        Ok(())
    }

    #[test]
    fn blur_and_noise_do_not_change_the_reading_of_a_clear_line() -> Result<(), ToolError> {
        let clean = draw("SN 90817 B2", 5, false)?;
        let (width, height) = (clean.width() as usize, clean.height() as usize);
        let source = to_gray8(&clean)?.into_raw();
        let mut pixels = source.clone();
        // A 3x3 box blur, then a fixed pseudo-random disturbance of up to 40 grey levels.
        let mut seed = 12345u32;
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let mut sum = 0u32;
                for dy in 0..3 {
                    for dx in 0..3 {
                        sum += u32::from(source[(y + dy - 1) * width + x + dx - 1]);
                    }
                }
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = i32::try_from(seed >> 27).unwrap_or(0) - 16;
                let value = i32::try_from(sum / 9).unwrap_or(0) + noise * 2;
                pixels[y * width + x] = u8::try_from(value.clamp(0, 255)).unwrap_or(0);
            }
        }
        let blurred = Image::from_u8(width as u32, height as u32, Layout::Mono, pixels)?;
        let output = read_text(blurred, &Params::new())?;
        assert_eq!(output.values.text("text")?, "SN 90817 B2");
        assert!(output.values.number("score")? > 0.9);
        Ok(())
    }
}
