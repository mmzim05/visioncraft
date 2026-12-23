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
        category: "Inspect".to_owned(),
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
            ParamSpec::text(
                "font",
                "Learned font (made by Learn in the properties pane; empty: the built-in font)",
                "",
            ),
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

impl Ink {
    /// The size of a cell of the 5 by 7 grid: a seventh of the height.
    fn cell(&self) -> f64 {
        (self.bottom - self.top + 1) as f64 / 7.0
    }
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

/// Where something is in a picture: the first column and row, and the ones after the last.
pub type Place = [u32; 4];

/// One character cut out of a line: whether a space came before it, its 5 by 7 cells and where
/// it is.
struct Glyph {
    space_before: bool,
    cells: [[bool; 5]; 7],
    place: Place,
}

/// Samples the character with ink in the columns `start` to `end` on the 5 by 7 grid. The grid is
/// centred on the ink of the character, and one cell is a seventh of the height of the line.
fn sample(foreground: &[Vec<bool>], line: &Ink, start: usize, end: usize) -> [[bool; 5]; 7] {
    let cell = line.cell();
    let left = (start + end) as f64 / 2.0 - 2.5 * cell;
    let mut sampled = [[false; 5]; 7];
    for (row, cells) in sampled.iter_mut().enumerate() {
        for (column, on) in cells.iter_mut().enumerate() {
            let (x0, y0) = (
                left + column as f64 * cell,
                line.top as f64 + row as f64 * cell,
            );
            let (mut hit, mut all) = (0u32, 0u32);
            let (xs, ys) = (x0.floor().max(0.0) as usize, y0.floor().max(0.0) as usize);
            let (xe, ye) = ((x0 + cell).ceil() as usize, (y0 + cell).ceil() as usize);
            for pixels in foreground.iter().take(ye).skip(ys) {
                for &pixel in pixels.iter().take(xe).skip(xs) {
                    all += 1;
                    hit += u32::from(pixel);
                }
            }
            *on = all > 0 && f64::from(hit) * 2.0 >= f64::from(all);
        }
    }
    sampled
}

/// Cuts a line into characters at the columns without ink.
fn glyphs(foreground: &[Vec<bool>]) -> Vec<Glyph> {
    let Some(ink) = ink(foreground) else {
        return Vec::new();
    };
    let mut found = Vec::new();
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
        let space_before =
            previous_end.is_some_and(|before| (start - before) as f64 > 5.0 * ink.cell());
        previous_end = Some(x);
        found.push(Glyph {
            space_before,
            cells: sample(foreground, &ink, start, x),
            place: [
                start as u32,
                ink.top as u32,
                x as u32,
                ink.bottom as u32 + 1,
            ],
        });
    }
    found
}

/// The foreground inside one of `boxes`, and nothing outside.
fn inside(foreground: &[Vec<bool>], boxes: &[Place]) -> Vec<Vec<bool>> {
    foreground
        .iter()
        .zip(0u32..)
        .map(|(row, y)| {
            row.iter()
                .zip(0u32..)
                .map(|(&on, x)| {
                    on && boxes.iter().any(|&[left, top, right, bottom]| {
                        (left..right).contains(&x) && (top..bottom).contains(&y)
                    })
                })
                .collect()
        })
        .collect()
}

/// The characters in `boxes`, one each and in their order, or the index of a box without ink.
fn boxed_glyphs(foreground: &[Vec<bool>], boxes: &[Place]) -> Result<Vec<Glyph>, usize> {
    // The height of the line is that of all its characters, as when it is read.
    let line = ink(&inside(foreground, boxes)).ok_or(0_usize)?;
    boxes
        .iter()
        .enumerate()
        .map(|(index, &place)| {
            let alone = inside(foreground, &[place]);
            let columns = ink(&alone).ok_or(index)?.columns;
            let start = columns.iter().position(|&on| on).ok_or(index)?;
            let end = columns.iter().rposition(|&on| on).ok_or(index)? + 1;
            Ok(Glyph {
                space_before: false,
                cells: sample(&alone, &line, start, end),
                place,
            })
        })
        .collect()
}

/// The rows of a sampled character, as the font writes them.
fn rows_of(cells: &[[bool; 5]; 7]) -> [u8; 7] {
    let mut rows = [0u8; 7];
    for (row, line) in rows.iter_mut().zip(cells) {
        for (column, on) in line.iter().enumerate() {
            *row |= u8::from(*on) << (4 - column);
        }
    }
    rows
}

/// The font a node reads with: what was learned (a character may have several shapes) and the
/// built-in font for every character that was not learned.
struct Font(Vec<(char, [u8; 7])>);

impl Font {
    fn new(learned: &str) -> Result<Self, ToolError> {
        let mut shapes: Vec<(char, [u8; 7])> = Vec::new();
        if !learned.trim().is_empty() {
            let map: std::collections::BTreeMap<String, Vec<[u8; 7]>> =
                serde_json::from_str(learned).map_err(|error| {
                    ToolError::Failed(format!("the learned font cannot be read: {error}"))
                })?;
            for (key, variants) in map {
                let Some(character) = key.chars().next() else {
                    continue;
                };
                shapes.extend(variants.into_iter().map(|rows| (character, rows)));
            }
        }
        for (character, rows) in FONT {
            if !shapes.iter().any(|(known, _)| *known == character) {
                shapes.push((character, rows));
            }
        }
        Ok(Self(shapes))
    }
}

/// One character read off a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The character.
    pub character: char,
    /// Where it is.
    pub place: Place,
    /// How well it agrees with the font, 0 to 1.
    pub score: f64,
}

/// The text of one picture and each character of it, spaces left out.
fn read(foreground: &[Vec<bool>], font: &Font) -> (String, Vec<Found>) {
    let mut text = String::new();
    let mut found = Vec::new();
    for glyph in glyphs(foreground) {
        if glyph.space_before {
            text.push(' ');
        }
        let (character, same) = font
            .0
            .iter()
            .map(|(character, rows)| (*character, agreement(&glyph.cells, rows)))
            .fold(
                ('?', 0),
                |best, next| if next.1 > best.1 { next } else { best },
            );
        text.push(character);
        found.push(Found {
            character,
            place: glyph.place,
            score: same as f64 / 35.0,
        });
    }
    (text, found)
}

/// One line of text to learn from.
#[derive(Clone, Debug)]
pub struct Example {
    /// The picture of the line.
    pub picture: image::GrayImage,
    /// What it says.
    pub text: String,
    /// Where each character is, spaces left out, in the order of the text. Empty: the characters
    /// are cut out at the columns without ink, as the node does when it reads.
    pub boxes: Vec<Place>,
}

/// Learns a font from lines of text in the user's own printing: each example is a picture of one
/// line and what it says. The picture is cut into foreground at `threshold` as the node does. The
/// number of characters boxed or cut out must be the number of non-space characters typed, so
/// each can be given its letter. Gives the font as the text for the node's `font` parameter.
///
/// # Errors
///
/// An example whose boxes or cuts do not match its text, a box without ink, or no example.
pub fn learn(examples: &[Example], bright: bool, threshold: u8) -> Result<String, String> {
    let mut shapes: std::collections::BTreeMap<String, Vec<[u8; 7]>> =
        std::collections::BTreeMap::new();
    for example in examples {
        let typed = &example.text;
        let foreground = foreground_of(&example.picture, bright, threshold);
        let letters: Vec<char> = typed.chars().filter(|c| !c.is_whitespace()).collect();
        let cut = if example.boxes.is_empty() {
            glyphs(&foreground)
        } else if example.boxes.len() == letters.len() {
            boxed_glyphs(&foreground, &example.boxes).map_err(|index| {
                format!(
                    "the box of '{}' in '{typed}' holds no character: check the threshold and the \
                     polarity",
                    letters[index]
                )
            })?
        } else {
            return Err(format!(
                "'{typed}' has {} characters but {} boxes",
                letters.len(),
                example.boxes.len()
            ));
        };
        if cut.len() != letters.len() {
            return Err(format!(
                "'{typed}' has {} characters but {} were cut out of its picture: check the \
                 threshold, the polarity and that the characters do not touch",
                letters.len(),
                cut.len()
            ));
        }
        for (glyph, letter) in cut.iter().zip(letters) {
            let rows = rows_of(&glyph.cells);
            let list = shapes.entry(letter.to_string()).or_default();
            if !list.contains(&rows) {
                list.push(rows);
            }
        }
    }
    if shapes.is_empty() {
        return Err("no examples to learn from".to_owned());
    }
    serde_json::to_string(&shapes).map_err(|error| error.to_string())
}

/// What an example line says when it is read back with the font learned from it.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadBack {
    /// The text that was read.
    pub text: String,
    /// Each character that was read. The line is cut as the node does, whatever boxes it has.
    pub found: Vec<Found>,
    /// How many characters were typed, spaces aside.
    pub characters: usize,
    /// How many characters to change, add or remove to get from what was read to what was typed,
    /// spaces aside.
    pub errors: usize,
}

impl ReadBack {
    /// Whether the line was read as typed, spaces aside.
    #[must_use]
    pub const fn right(&self) -> bool {
        self.errors == 0
    }
}

/// The share of the characters of all `lines` that were read right, 0 to 1: one less the errors
/// over the characters typed.
#[must_use]
pub fn character_accuracy(lines: &[ReadBack]) -> f64 {
    let typed: usize = lines.iter().map(|line| line.characters).sum();
    let errors: usize = lines.iter().map(|line| line.errors).sum();
    if typed == 0 {
        1.0
    } else {
        typed.saturating_sub(errors) as f64 / typed as f64
    }
}

/// [`learn`], and then reads every example line back with the learned font, in the order they were
/// given: a character whose shape is too like another one's is found this way. This is a
/// check on the lines the font was learned from, not on new ones.
///
/// # Errors
///
/// As [`learn`].
pub fn learn_checked(
    examples: &[Example],
    bright: bool,
    threshold: u8,
) -> Result<(String, Vec<ReadBack>), String> {
    let learned = learn(examples, bright, threshold)?;
    let font = Font::new(&learned).map_err(|error| error.to_string())?;
    let letters = |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let lines = examples
        .iter()
        .map(|example| {
            let foreground = foreground_of(&example.picture, bright, threshold);
            let (text, found) = read(&foreground, &font);
            let typed = letters(&example.text);
            ReadBack {
                errors: strsim::levenshtein(&letters(&text), &typed),
                characters: typed.chars().count(),
                text,
                found,
            }
        })
        .collect();
    Ok((learned, lines))
}

fn foreground_of(gray: &image::GrayImage, bright: bool, level: u8) -> Vec<Vec<bool>> {
    let (width, height) = gray.dimensions();
    (0..height)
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
        .collect()
}

fn run(inputs: &Values, params: &Params) -> Result<ToolOutput, ToolError> {
    let gray = to_gray8(inputs.image("image")?)?;
    let level = u8::try_from(params.integer("threshold")?)
        .map_err(|_| ToolError::Failed("threshold out of range".to_owned()))?;
    let bright = params.text("polarity")? == "bright";
    let foreground = foreground_of(&gray, bright, level);
    let font = Font::new(params.text("font")?)?;
    let (text, characters) = read(&foreground, &font);
    let scores: Vec<f64> = characters.iter().map(|one| one.score).collect();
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

    /// A user whose "X" looks like the built-in "Z", "Y" like "Q" and "Z" like "5": the built-in
    /// font reads their printing wrongly, a font learned from one example line reads it right.
    #[test]
    fn a_learned_font_reads_a_users_own_printing() -> Result<(), ToolError> {
        let gray = |text: &str| -> Result<image::GrayImage, ToolError> {
            to_gray8(&draw(text, 5, false)?)
        };
        let font = learn(&[line_of(gray("ZQ5")?, "XYZ")], false, 128).map_err(ToolError::Failed)?;
        let learned = Params::new().with("font", ParamValue::Text(font));
        let line = draw("5ZQ", 5, false)?;
        let built_in = read_text(line.clone(), &Params::new())?;
        assert_eq!(built_in.values.text("text")?, "5ZQ");
        let output = read_text(line, &learned)?;
        assert_eq!(output.values.text("text")?, "ZXY");
        // Characters that were not learned still read with the built-in font.
        let mixed = read_text(draw("5ZQ7", 5, false)?, &learned)?;
        assert_eq!(mixed.values.text("text")?, "ZXY7");
        Ok(())
    }

    /// A line without boxes.
    fn line_of(picture: image::GrayImage, text: &str) -> Example {
        Example {
            picture,
            text: text.to_owned(),
            boxes: Vec::new(),
        }
    }

    #[test]
    fn boxes_teach_characters_that_touch_and_the_check_says_the_node_cannot_part_them()
    -> Result<(), ToolError> {
        // A bar closes the gap between the two letters (columns 35 to 39).
        let mut picture = to_gray8(&draw("ZQ", 5, false)?)?;
        for x in 35..40 {
            for y in 25..30 {
                picture.put_pixel(x, y, image::Luma([0]));
            }
        }
        let mut line = line_of(picture, "XY");
        assert!(
            learn(std::slice::from_ref(&line), false, 128)
                .is_err_and(|message| message.contains("2 characters but 1"))
        );
        line.boxes = vec![[8, 8, 35, 47], [40, 8, 67, 47]];
        let (font, lines) =
            learn_checked(std::slice::from_ref(&line), false, 128).map_err(ToolError::Failed)?;
        assert_eq!(lines[0].found.len(), 1);
        assert!(!lines[0].right());
        // The shapes learned are those of the letters alone.
        let learned = Params::new().with("font", ParamValue::Text(font));
        let output = read_text(draw("QZ", 5, false)?, &learned)?;
        assert_eq!(output.values.text("text")?, "YX");
        // A box on the paper, and a box too few, are refused.
        line.boxes[1] = [36, 8, 39, 20];
        assert!(
            learn(std::slice::from_ref(&line), false, 128)
                .is_err_and(|message| message.contains("box of 'Y'"))
        );
        line.boxes.pop();
        assert!(learn(&[line], false, 128).is_err_and(|message| message.contains("1 boxes")));
        Ok(())
    }

    #[test]
    fn learning_refuses_an_example_whose_cuts_do_not_match_its_text() -> Result<(), ToolError> {
        let picture = to_gray8(&draw("AB", 5, false)?)?;
        let result = learn(&[line_of(picture, "ABC")], false, 128);
        assert!(result.is_err_and(|message| message.contains("3 characters but 2")));
        assert!(learn(&[], false, 128).is_err());
        let broken = Params::new().with("font", ParamValue::Text("{".to_owned()));
        assert!(read_text(draw("A", 5, false)?, &broken).is_err());
        Ok(())
    }

    #[test]
    fn two_characters_with_the_same_shape_are_found_by_the_check() -> Result<(), ToolError> {
        // The same picture typed as two different letters cannot both be read back.
        let picture = to_gray8(&draw("A", 5, false)?)?;
        let (font, lines) = learn_checked(
            &[line_of(picture.clone(), "A"), line_of(picture, "B")],
            false,
            128,
        )
        .map_err(ToolError::Failed)?;
        assert!(font.contains("\"A\"") && font.contains("\"B\""));
        // Both read as the same letter, so one of the two is wrong.
        assert_eq!(lines[0].text, lines[1].text);
        assert_eq!(lines.iter().filter(|line| !line.right()).count(), 1);
        let good = to_gray8(&draw("AB", 5, false)?)?;
        let (_, read) =
            learn_checked(&[line_of(good, "AB")], false, 128).map_err(ToolError::Failed)?;
        assert_eq!((read[0].text.as_str(), read[0].characters), ("AB", 2));
        assert!(read[0].right());
        // The first letter starts after the margin of 10 pixels, is 5 cells of 5 pixels wide and 7
        // cells high.
        let first = &read[0].found[0];
        assert_eq!((first.character, first.place), ('A', [10, 10, 35, 45]));
        // One wrong of the four characters of the three lines.
        assert_eq!(character_accuracy(&[lines, read].concat()), 0.75);
        assert_eq!(character_accuracy(&[]), 1.0);
        Ok(())
    }
}
