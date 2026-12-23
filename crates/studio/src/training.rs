//! Training the Edge models of a node from the picture library, and the window that shows the
//! pictures a model was checked on, right and wrong side by side.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, Ui};
use holdout::Holdout;
use image::GrayImage;
use package::Hash;
use studio_core::project::Project;
use tool_api::ParamValue;
use visioncore::{Binding, NodeId, NodeKind};

/// The largest size of a picture in the results window, in points and in pixels.
const PICTURE: [u32; 2] = [240, 120];
/// The color of a mask or a box drawn over its picture.
const MASK: [u8; 3] = [0x6e, 0xe0, 0x9a];
/// The color of a box whose character was read wrong.
const WRONG: [u8; 3] = [0xff, 0x5a, 0x5a];

/// A box drawn over a picture of the results window.
struct Mark {
    /// Its corners, as shares of the width and height of the picture.
    corners: [egui::Vec2; 4],
    label: String,
    /// Whether what is in it was read wrong.
    wrong: bool,
}

impl Mark {
    fn new(place: &tool_api::Rect, of: (u32, u32), label: String) -> Self {
        let (width, height) = (f64::from(of.0), f64::from(of.1));
        Self {
            corners: place
                .corners()
                .map(|at| egui::vec2((at.x / width) as f32, (at.y / height) as f32)),
            label,
            wrong: false,
        }
    }

    /// An upright box given by its edges.
    fn upright([left, top, right, bottom]: [u32; 4], of: (u32, u32), label: String) -> Self {
        let size = (f64::from(right - left), f64::from(bottom - top));
        let place = tool_api::Rect::axis_aligned(left.into(), top.into(), size.0, size.1);
        Self::new(&place, of, label)
    }
}

/// The edges of an upright box, in whole pixels of a picture.
fn edges_of(place: &tool_api::Rect) -> [u32; 4] {
    let [first, _, last, _] = place.corners();
    // A float beyond the range of the integer becomes its nearest end.
    [first.x, first.y, last.x, last.y].map(|edge| edge.round() as u32)
}

/// A picture of the results window with the boxes over it.
struct Picture {
    /// What it shows, for a screen reader.
    what: &'static str,
    image: egui::ColorImage,
    marks: Vec<Mark>,
}

impl Picture {
    const fn new(what: &'static str, image: egui::ColorImage) -> Self {
        Self {
            what,
            image,
            marks: Vec::new(),
        }
    }

    fn with_marks(mut self, marks: Vec<Mark>) -> Self {
        self.marks = marks;
        self
    }
}

/// One picture the model was asked about.
struct Shown {
    /// Its name in the library and what the model said.
    caption: String,
    /// The picture, or the picture with what was marked and with what was found.
    pictures: Vec<Picture>,
    /// The same on the GPU, made when they are first on screen.
    textures: Vec<egui::TextureHandle>,
}

impl Shown {
    const fn new(caption: String, pictures: Vec<Picture>) -> Self {
        Self {
            caption,
            pictures,
            textures: Vec::new(),
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        // The labels of the boxes stand above the picture.
        if self.pictures.iter().any(|one| !one.marks.is_empty()) {
            ui.add_space(14.0);
        }
        ui.horizontal_wrapped(|ui| {
            for index in 0..self.pictures.len() {
                let size = self.pictures[index].image.source_size;
                let size = size * (ui.available_width().max(20.0) / size.x).min(1.0);
                let (area, response) = ui.allocate_exact_size(size, egui::Sense::hover());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Image, true, self.pictures[index].what)
                });
                if !ui.is_rect_visible(area) {
                    continue;
                }
                if self.textures.is_empty() {
                    self.textures = self
                        .pictures
                        .iter()
                        .map(|picture| {
                            ui.ctx().load_texture(
                                "checked-picture",
                                picture.image.clone(),
                                egui::TextureOptions::LINEAR,
                            )
                        })
                        .collect();
                }
                egui::Image::new((self.textures[index].id(), size)).paint_at(ui, area);
                for mark in &self.pictures[index].marks {
                    let [r, g, b] = if mark.wrong { WRONG } else { MASK };
                    let color = egui::Color32::from_rgb(r, g, b);
                    let corners = mark.corners.map(|at| area.min + at * size);
                    let line = egui::Stroke::new(1.0, color);
                    // A turned box may reach over the edge of the picture.
                    let painter = ui.painter();
                    painter
                        .with_clip_rect(area.intersect(ui.clip_rect()))
                        .add(egui::Shape::closed_line(corners.to_vec(), line));
                    painter.text(
                        corners[0],
                        egui::Align2::LEFT_BOTTOM,
                        &mark.label,
                        egui::FontId::proportional(11.0),
                        color,
                    );
                }
            }
        });
        ui.label(&self.caption);
        ui.add_space(6.0);
    }
}

/// How a model did on the pictures it was checked on.
#[derive(Default)]
struct Report {
    /// The figures of the check, in a sentence.
    summary: String,
    /// For a classifier: the classes, and how many pictures of each (row) were taken for each
    /// (column).
    confusion: Option<(Vec<String>, Vec<Vec<usize>>)>,
    /// The pictures in titled columns.
    columns: Vec<(&'static str, Vec<Shown>)>,
}

impl Report {
    /// The pictures the model got wrong next to the ones it got right.
    fn right_and_wrong(summary: String, pictures: Vec<(bool, Shown)>) -> Self {
        let (right, wrong): (Vec<_>, Vec<_>) = pictures.into_iter().partition(|(right, _)| *right);
        let shown = |pictures: Vec<(bool, Shown)>| pictures.into_iter().map(|(_, s)| s).collect();
        Self {
            summary,
            confusion: None,
            columns: vec![("Right", shown(right)), ("Wrong", shown(wrong))],
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.label(&self.summary);
        if let Some((classes, counts)) = &self.confusion {
            ui.add_space(6.0);
            egui::Grid::new("confusion").striped(true).show(ui, |ui| {
                ui.weak("Is / taken for");
                for class in classes {
                    ui.strong(class);
                }
                ui.end_row();
                for (class, row) in classes.iter().zip(counts) {
                    ui.strong(class);
                    for count in row {
                        ui.label(count.to_string());
                    }
                    ui.end_row();
                }
            });
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.columns(self.columns.len().max(1), |areas| {
                    for (ui, (title, pictures)) in areas.iter_mut().zip(&mut self.columns) {
                        ui.strong(format!("{title} ({})", pictures.len()));
                        for shown in pictures {
                            shown.show(ui);
                        }
                    }
                });
            });
    }
}

/// A model or font as text, and how it did when there was enough to check it on.
struct Trained {
    text: String,
    /// What to say next to the button.
    note: String,
    report: Option<Report>,
}

/// What the last training of a node gave.
struct Outcome {
    message: String,
    report: Option<Report>,
}

/// The trainings of this session by node, and which one's pictures are on show.
#[derive(Default)]
pub struct Training {
    outcomes: BTreeMap<NodeId, Outcome>,
    /// How the examples a model is checked on are drawn.
    holdout: Holdout,
    open: Option<NodeId>,
}

impl Training {
    /// Puts a new model into the parameter `param` of `node`, and opens the pictures it was
    /// checked on.
    fn finish(
        &mut self,
        project: &mut Project,
        node: NodeId,
        param: &str,
        result: Result<Trained, String>,
    ) {
        let outcome = match result {
            Ok(trained) => {
                project.set_param(node, param, ParamValue::Text(trained.text));
                Outcome {
                    message: format!("Trained. {}", trained.note),
                    report: trained.report,
                }
            }
            Err(reason) => Outcome {
                message: format!("Not trained: {reason}"),
                report: None,
            },
        };
        self.open = outcome.report.is_some().then_some(node);
        self.outcomes.insert(node, outcome);
    }

    /// The settings of the split, above the Train button.
    fn show_holdout(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Hold out for the check").id;
            ui.add(
                egui::DragValue::new(&mut self.holdout.percent)
                    .range(5..=50)
                    .suffix(" %"),
            )
            .labelled_by(label);
            let label = ui.label("Seed").id;
            ui.add(egui::DragValue::new(&mut self.holdout.seed))
                .labelled_by(label)
                .on_hover_text(
                    "The same seed holds out the same pictures. Another one draws others.",
                );
        });
    }

    /// What the last training of `node` gave, under its Train button.
    fn show_outcome(&mut self, ui: &mut Ui, node: NodeId) {
        let Some(outcome) = self.outcomes.get(&node) else {
            return;
        };
        ui.label(&outcome.message);
        if outcome.report.is_some() && ui.button("Show the checked pictures").clicked() {
            self.open = Some(node);
        }
    }

    /// The window with the pictures a model was checked on, while it is open.
    pub fn show_window(&mut self, ctx: &egui::Context) {
        let Some(report) = self
            .open
            .and_then(|node| self.outcomes.get_mut(&node))
            .and_then(|outcome| outcome.report.as_mut())
        else {
            return;
        };
        let mut open = true;
        egui::Window::new("Training results")
            .open(&mut open)
            .default_size([640.0, 480.0])
            .show(ctx, |ui| report.show(ui));
        if !open {
            self.open = None;
        }
    }
}

/// What the training sections of the Properties pane work with.
pub struct Bench<'a> {
    /// The picture library of the project, once it has one.
    pub library: Option<&'a dataset::Dataset>,
    /// Where the results go.
    pub training: &'a mut Training,
}

impl Bench<'_> {
    /// The training section of `node`, when `tool` is one that learns.
    pub fn show(self, ui: &mut Ui, project: &mut Project, node: NodeId, tool: &str) {
        let section = match tool {
            tool_classify::ID => train_section,
            tool_ocr_classic::ID => learn_font_section,
            tool_segment::ID => train_segment_section,
            _ => return,
        };
        section(ui, project, node, self.library, self.training);
        self.training.show_outcome(ui, node);
        ui.separator();
    }
}

/// A picture small enough for the results window.
fn small(picture: image::DynamicImage) -> egui::ColorImage {
    let picture = if picture.width() > PICTURE[0] || picture.height() > PICTURE[1] {
        picture.thumbnail(PICTURE[0], PICTURE[1])
    } else {
        picture
    }
    .to_rgb8();
    let size = [picture.width() as usize, picture.height() as usize];
    egui::ColorImage::from_rgb(size, picture.as_raw())
}

/// A picture with its mask over it, small enough for the results window.
fn masked(picture: &GrayImage, mask: &GrayImage) -> egui::ColorImage {
    let blended = image::RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let level = picture.get_pixel(x, y).0[0];
        image::Rgb(if mask.get_pixel(x, y).0[0] > 127 {
            MASK.map(|part| part / 2 + level / 2)
        } else {
            [level; 3]
        })
    });
    small(blended.into())
}

/// A picture of the library in gray, as the Edge tools see it.
fn gray(library: &dataset::Dataset, id: Hash) -> Result<GrayImage, String> {
    let bytes = library.bytes(id).map_err(|error| error.to_string())?;
    image::load_from_memory(&bytes)
        .map(|picture| picture.to_luma8())
        .map_err(|error| {
            let name = crate::gallery::pair_name(library, id);
            format!("the picture {name} cannot be read: {error}")
        })
}

fn in_folder(library: &dataset::Dataset, folder: &str) -> Vec<Hash> {
    library.list(&dataset::Filter {
        folder: Some(folder.to_owned()),
        ..dataset::Filter::default()
    })
}

/// Fits an Edge classifier from the library: each of the `classes` is a tag, and its pictures
/// are the pictures with that tag.
fn train_from_library(
    library: &dataset::Dataset,
    classes: &[String],
    holdout: Holdout,
) -> Result<Trained, String> {
    let mut examples = Vec::new();
    let mut ids = BTreeMap::new();
    for class in classes {
        let tagged = library.list(&dataset::Filter {
            tags: std::iter::once(class.clone()).collect(),
            ..dataset::Filter::default()
        });
        let pictures = tagged
            .iter()
            .map(|id| Ok((gray(library, *id)?, Some(format!("{id:?}")))))
            .collect::<Result<_, String>>()?;
        examples.push(edge_classify::Examples {
            name: class,
            pictures,
        });
        ids.insert(class.as_str(), tagged);
    }
    let (model, validation) =
        edge_classify::train_validated(&examples, holdout).map_err(|error| error.to_string())?;
    let text = model.to_text();
    let Some(validation) = validation else {
        return Ok(Trained {
            text,
            note: format!(
                "Too few pictures to hold some out ({} per class are needed to check the model).",
                holdout.least()
            ),
            report: None,
        });
    };
    let note = format!(
        "Checked on pictures held out of a first fit: {} of {} right.",
        validation.correct(),
        validation.held_out()
    );
    let mut counts = vec![vec![0; classes.len()]; classes.len()];
    let mut pictures = Vec::new();
    for checked in &validation.checked {
        let place = |class: &str| classes.iter().position(|name| name == class);
        let (Some(row), Some(column)) = (place(&checked.class), place(&checked.taken_for)) else {
            continue;
        };
        counts[row][column] += 1;
        let id = ids[checked.class.as_str()][checked.picture];
        let name = crate::gallery::pair_name(library, id);
        let caption = if checked.right() {
            format!("{name}: {}", checked.class)
        } else {
            format!("{name}: {}, taken for {}", checked.class, checked.taken_for)
        };
        let picture = examples[row].pictures[checked.picture].0.clone();
        let of = picture.dimensions();
        let boxes = library.meta(id).map_or(&[][..], |meta| &meta.boxes);
        let marks = boxes
            .iter()
            .map(|one| Mark::new(&one.place, of, one.label.clone()))
            .collect();
        let picture = Picture::new("Picture", small(picture.into())).with_marks(marks);
        pictures.push((checked.right(), Shown::new(caption, vec![picture])));
    }
    let mut report = Report::right_and_wrong(note.clone(), pictures);
    report.confusion = Some((classes.to_vec(), counts));
    Ok(Trained {
        text,
        note,
        report: Some(report),
    })
}

/// Fits an Edge segmenter from the library: a picture in the folder `pictures` and the picture
/// with the same file name in the folder `masks` (white where the thing is) are one example.
fn train_segment_from_library(
    library: &dataset::Dataset,
    holdout: Holdout,
) -> Result<Trained, String> {
    let masks: BTreeMap<String, Hash> = in_folder(library, "masks")
        .into_iter()
        .map(|id| (crate::gallery::pair_name(library, id), id))
        .collect();
    let mut names = Vec::new();
    let mut examples = Vec::new();
    for id in in_folder(library, "pictures") {
        let name = crate::gallery::pair_name(library, id);
        if let Some(mask) = masks.get(&name) {
            examples.push((gray(library, id)?, gray(library, *mask)?));
            names.push(name);
        }
    }
    if examples.is_empty() {
        return Err(
            "no picture in the folder 'pictures' has a mask with the same file name in the \
             folder 'masks'"
                .to_owned(),
        );
    }
    let (model, validation) =
        edge_segment::train_validated(&examples, holdout).map_err(|error| error.to_string())?;
    let text = model.to_text();
    let Some(mut validation) = validation else {
        return Ok(Trained {
            text,
            note: format!(
                "Too few examples to hold some out ({} are needed to check the model).",
                holdout.least()
            ),
            report: None,
        });
    };
    let note = format!(
        "Checked on {} example(s) held out of a first fit: {:.1} % of pixels right, overlap \
         {:.1} %.",
        validation.checked.len(),
        validation.accuracy * 100.0,
        validation.overlap * 100.0
    );
    validation
        .checked
        .sort_by(|a, b| a.overlap.total_cmp(&b.overlap));
    let pictures = validation
        .checked
        .iter()
        .map(|checked| {
            let (picture, marked) = &examples[checked.example];
            Shown::new(
                format!(
                    "{}: overlap {:.1} %",
                    names[checked.example],
                    checked.overlap * 100.0
                ),
                vec![
                    Picture::new("Marked", masked(picture, marked)),
                    Picture::new("Found", masked(picture, &checked.found)),
                ],
            )
        })
        .collect();
    Ok(Trained {
        text,
        note: note.clone(),
        report: Some(Report {
            summary: note,
            confusion: None,
            columns: vec![("Marked and found, worst overlap first", pictures)],
        }),
    })
}

/// What a line of text says by its file name: the name without the extension.
#[must_use]
pub fn text_of(file: &str) -> String {
    std::path::Path::new(file)
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// The picture `id` as a line of text to learn from. Boxes drawn around its characters say what it
/// says, from left to right; without boxes its file name does. `None` when neither does.
fn line_example(
    library: &dataset::Dataset,
    id: Hash,
) -> Result<Option<tool_ocr_classic::Example>, String> {
    let Some(meta) = library.meta(id) else {
        return Ok(None);
    };
    let mut boxes: Vec<&dataset::LabelBox> = meta.boxes.iter().collect();
    boxes.sort_by(|a, b| a.place.center.x.total_cmp(&b.place.center.x));
    let text = match &meta.source {
        _ if !boxes.is_empty() => {
            if let Some(long) = boxes.iter().find(|one| one.label.chars().count() != 1) {
                return Err(format!(
                    "a box of {} is labelled '{}': a line needs one character per box",
                    crate::gallery::pair_name(library, id),
                    long.label
                ));
            }
            if let Some(turned) = boxes.iter().find(|one| one.place.angle_deg != 0.0) {
                return Err(format!(
                    "the box of '{}' in {} is turned: the characters of a line must be upright",
                    turned.label,
                    crate::gallery::pair_name(library, id)
                ));
            }
            boxes.iter().map(|one| one.label.as_str()).collect()
        }
        dataset::Source::Import(file) => text_of(file),
        dataset::Source::Camera { .. } => return Ok(None),
    };
    Ok(Some(tool_ocr_classic::Example {
        picture: gray(library, id)?,
        text,
        boxes: boxes.iter().map(|one| edges_of(&one.place)).collect(),
    }))
}

/// Learns the font of a Classic OCR node from the library: each picture in the folder `lines` is
/// a line of text (see [`line_example`]).
fn learn_font_from_library(
    library: &dataset::Dataset,
    bright: bool,
    threshold: u8,
) -> Result<Trained, String> {
    let examples = in_folder(library, "lines")
        .into_iter()
        .filter_map(|id| line_example(library, id).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let (text, lines) = tool_ocr_classic::learn_checked(&examples, bright, threshold)?;
    let right = lines.iter().filter(|line| line.right()).count();
    let note = format!(
        "Read back with the learned font: {right} of {} example line(s) right, {:.1} % of the \
         characters.",
        lines.len(),
        tool_ocr_classic::character_accuracy(&lines) * 100.0
    );
    let pictures = examples
        .into_iter()
        .zip(lines)
        .map(|(example, line)| {
            let right = line.right();
            let caption = if right {
                example.text.clone()
            } else {
                format!(
                    "{}, read as {} ({} of {} characters wrong)",
                    example.text, line.text, line.errors, line.characters
                )
            };
            (right, Shown::new(caption, line_pictures(&example, &line)))
        })
        .collect();
    Ok(Trained {
        text,
        note: note.clone(),
        report: Some(Report::right_and_wrong(note, pictures)),
    })
}

/// A line with the characters that were found in it, and before that the ones that were boxed by
/// hand, if any were.
fn line_pictures(
    example: &tool_ocr_classic::Example,
    line: &tool_ocr_classic::ReadBack,
) -> Vec<Picture> {
    let of = example.picture.dimensions();
    let image = small(example.picture.clone().into());
    let typed: Vec<char> = example
        .text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut pictures = Vec::new();
    if !example.boxes.is_empty() {
        let marks = example
            .boxes
            .iter()
            .zip(&typed)
            .map(|(place, letter)| Mark::upright(*place, of, letter.to_string()))
            .collect();
        pictures.push(Picture::new("Marked", image.clone()).with_marks(marks));
    }
    // With a character too many or too few, which one is at fault is not known: all are in doubt.
    let same_count = typed.len() == line.found.len();
    let marks = line
        .found
        .iter()
        .enumerate()
        .map(|(index, found)| Mark {
            wrong: !same_count || typed[index] != found.character,
            ..Mark::upright(found.place, of, found.character.to_string())
        })
        .collect();
    pictures.push(Picture::new("Found", image).with_marks(marks));
    pictures
}

/// The Learn section of a Classic OCR node.
fn learn_font_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
    training: &mut Training,
) {
    ui.strong("Learn a font from your printing");
    let Some(library) = library else {
        ui.weak("Save the project and fill its Dataset pane first.");
        return;
    };
    ui.weak(
        "Put pictures of lines of text in the library folder 'lines', each named by what it \
         says (SN90817.png), or draw a labelled box around each character with Annotate. The \
         polarity and threshold below are used to cut the characters.",
    );
    let literal = |project: &Project, name: &str| -> Option<ParamValue> {
        match project.graph().nodes.get(&node).map(|found| &found.kind) {
            Some(NodeKind::Tool(tool)) => match tool.params.get(name) {
                Some(Binding::Literal(value)) => Some(value.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    let bright =
        matches!(literal(project, "polarity"), Some(ParamValue::Choice(c)) if c == "bright");
    let threshold = match literal(project, "threshold") {
        Some(ParamValue::Integer(level)) => u8::try_from(level).unwrap_or(128),
        _ => 128,
    };
    if ui.button("Learn the font").clicked() {
        let result = learn_font_from_library(library, bright, threshold);
        training.finish(project, node, "font", result);
    }
}

/// The Train section of a Segment node: pictures and masks of the library.
fn train_segment_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
    training: &mut Training,
) {
    ui.strong("Train (Edge mode)");
    let Some(library) = library else {
        ui.weak("Save the project and fill its Dataset pane first.");
        return;
    };
    ui.weak(
        "Examples: a picture in the library folder 'pictures' and a mask (white where the thing \
         is) with the same file name in the folder 'masks'.",
    );
    training.show_holdout(ui);
    if ui.button("Train from pictures and masks").clicked() {
        training.finish(
            project,
            node,
            "model",
            train_segment_from_library(library, training.holdout),
        );
    }
}

/// The Train section of a Classify node: the tags of the library are the classes.
fn train_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
    training: &mut Training,
) {
    ui.strong("Train (Edge mode)");
    let Some(library) = library else {
        ui.weak("Save the project and fill its Dataset pane: each tag is a class.");
        return;
    };
    let tags = library.tags();
    if tags.len() < 2 {
        ui.weak("Tag pictures in the Dataset pane with the class names: at least two classes.");
        return;
    }
    let key = ui.make_persistent_id(("classes", node));
    let mut left_out: BTreeSet<String> = ui.data_mut(|data| data.get_temp(key).unwrap_or_default());
    for (tag, count) in &tags {
        let mut used = !left_out.contains(tag);
        if ui
            .checkbox(&mut used, format!("{tag} ({count} pictures)"))
            .changed()
        {
            if used {
                left_out.remove(tag);
            } else {
                left_out.insert(tag.clone());
            }
        }
    }
    ui.data_mut(|data| data.insert_temp(key, left_out.clone()));
    let classes: Vec<String> = tags
        .keys()
        .filter(|tag| !left_out.contains(*tag))
        .cloned()
        .collect();
    training.show_holdout(ui);
    if ui.button("Train from these classes").clicked() {
        let result = train_from_library(library, &classes, training.holdout);
        training.finish(project, node, "model", result);
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    fn picture(level: u8, bar: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        let image = image::GrayImage::from_fn(48, 32, |x, _| {
            image::Luma([if bar && (20..26).contains(&x) {
                230
            } else {
                level
            }])
        });
        let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
        let _ = image::ImageEncoder::write_image(
            encoder,
            image.as_raw(),
            48,
            32,
            image::ExtendedColorType::L8,
        );
        bytes
    }

    #[test]
    fn pictures_and_masks_with_the_same_file_name_are_the_examples_of_a_segmenter()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("train-segment-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        assert!(
            train_segment_from_library(&library, Holdout::default())
                .err()
                .is_some_and(|e| e.contains("no picture"))
        );
        for (index, left) in [5_u32, 30].into_iter().enumerate() {
            let png = |mask: bool| {
                let mut bytes = Vec::new();
                let image = image::GrayImage::from_fn(60, 40, |x, y| {
                    let inside = (left..left + 20).contains(&x);
                    image::Luma([match (mask, inside) {
                        (true, true) => 255,
                        (true, false) => 0,
                        (false, true) => {
                            if (x + y) % 2 == 0 {
                                40
                            } else {
                                210
                            }
                        }
                        (false, false) => 125,
                    }])
                });
                let _ = image::ImageEncoder::write_image(
                    image::codecs::png::PngEncoder::new(&mut bytes),
                    image.as_raw(),
                    60,
                    40,
                    image::ExtendedColorType::L8,
                );
                bytes
            };
            let name = format!("part{index}.png");
            library.add(
                &png(false),
                dataset::Source::Import(name.clone()),
                "pictures",
                1,
            )?;
            library.add(&png(true), dataset::Source::Import(name), "masks", 1)?;
        }
        let trained = train_segment_from_library(&library, Holdout::default())?;
        assert!(trained.note.contains("Too few") && trained.report.is_none());
        assert!(edge_segment::Model::from_text(&trained.text).is_ok());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn lines_named_by_their_text_teach_the_ocr_node_a_font()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("learn-font-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        // Two letters of a made-up printing: a bar, and a box, 7 rows high.
        let mut line = image::GrayImage::from_pixel(60, 30, image::Luma([255]));
        for y in 8..22 {
            for x in 10..14 {
                line.put_pixel(x, y, image::Luma([0]));
            }
            for x in 30..42 {
                if !(10..20).contains(&y) || !(32..40).contains(&x) {
                    line.put_pixel(x, y, image::Luma([0]));
                }
            }
        }
        let mut bytes = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut bytes),
            line.as_raw(),
            60,
            30,
            image::ExtendedColorType::L8,
        )?;
        library.add(
            &bytes,
            dataset::Source::Import("IO.png".to_owned()),
            "lines",
            1,
        )?;
        let Trained { text, note, .. } = learn_font_from_library(&library, false, 128)?;
        assert!(
            note.contains("1 of 1 example line(s) right, 100.0 %"),
            "{note}"
        );
        assert!(text.contains("\"I\"") && text.contains("\"O\""), "{text}");
        // A name that does not match the cuts is refused with the reason.
        let mut library = dataset::Dataset::open(&folder.join("second"))?;
        library.add(
            &bytes,
            dataset::Source::Import("IOX.png".to_owned()),
            "lines",
            1,
        )?;
        assert!(
            learn_font_from_library(&library, false, 128)
                .err()
                .is_some_and(|e| e.contains("3 characters"))
        );
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn the_tags_of_the_library_are_the_classes_a_model_is_fitted_from()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("train-library-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        for (level, bar, tag) in [
            (20, false, "plain"),
            (30, false, "plain"),
            (25, true, "barred"),
            (35, true, "barred"),
        ] {
            let id = library.add(
                &picture(level, bar),
                dataset::Source::Import("test".to_owned()),
                "",
                1,
            )?;
            library.tag(id, tag)?;
        }
        let trained = train_from_library(
            &library,
            &["plain".to_owned(), "barred".to_owned()],
            Holdout::default(),
        )?;
        // Two pictures a class are too few to hold any out, and the message says so.
        assert!(trained.note.contains("Too few pictures") && trained.report.is_none());
        let model = edge_classify::Model::from_text(&trained.text)?;
        assert_eq!(model.classes.len(), 2);
        assert!(model.classes.iter().all(|class| class.lineage.len() == 2));
        // One class is not enough.
        assert!(train_from_library(&library, &["plain".to_owned()], Holdout::default()).is_err());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    /// The Properties section of a node and the results window, as the studio draws them.
    struct Desk {
        library: dataset::Dataset,
        project: Project,
        node: NodeId,
        tool: &'static str,
        training: Training,
    }

    fn drawn(
        library: dataset::Dataset,
        tool: &'static str,
    ) -> Result<Harness<'static, Desk>, crate::EditError> {
        let mut project = Project::new(crate::builtin_tools());
        let node = project.add_tool(tool)?;
        let desk = Desk {
            library,
            project,
            node,
            tool,
            training: Training::default(),
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(1000.0, 700.0))
            .build_ui_state(
                |ui, desk: &mut Desk| {
                    let bench = Bench {
                        library: Some(&desk.library),
                        training: &mut desk.training,
                    };
                    bench.show(ui, &mut desk.project, desk.node, desk.tool);
                    desk.training.show_window(ui.ctx());
                },
                desk,
            );
        harness.run();
        Ok(harness)
    }

    #[test]
    fn a_trained_classifier_shows_the_held_out_pictures_right_and_wrong_side_by_side()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("train-window-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        // The first picture of each class is held out. The first plain one shows a bar.
        for index in 0..5_u8 {
            for (bar, tag) in [(index == 0, "plain"), (true, "barred")] {
                let level = 20 + index * 7 + u8::from(tag == "barred");
                let id = library.add(
                    &picture(level, bar),
                    dataset::Source::Import(format!("{tag}{index}.png")),
                    "",
                    u64::from(index),
                )?;
                library.tag(id, tag)?;
            }
        }
        let mut harness = drawn(library, tool_classify::ID)?;
        assert!(harness.query_by_label("Training results").is_none());
        harness.get_by_label("Train from these classes").click();
        harness.run();
        let right = harness.get_by_label("Right (1)").rect();
        let wrong = harness.get_by_label("Wrong (1)").rect();
        assert!(right.right() < wrong.left() && right.top() == wrong.top());
        let good = harness.get_by_label("barred0.png: barred").rect();
        let bad = harness
            .get_by_label("plain0.png: plain, taken for barred")
            .rect();
        assert!(good.left() < wrong.left() && bad.left() >= wrong.left());
        assert_eq!(harness.get_all_by_label("Picture").count(), 2);
        // Another share holds out more: two of five are left out at 40 %.
        harness.state_mut().training.holdout.percent = 40;
        harness.get_by_label("Close window").click();
        harness.run();
        harness.get_by_label("Train from these classes").click();
        harness.run();
        assert_eq!(harness.get_all_by_label("Picture").count(), 4);
        harness.state_mut().training.holdout.percent = 20;
        harness.get_by_label("Close window").click();
        harness.run();
        harness.get_by_label("Train from these classes").click();
        harness.run();
        // Closed, the pictures come back from the Properties pane.
        harness.get_by_label("Close window").click();
        harness.run();
        assert!(harness.query_by_label("Right (1)").is_none());
        harness.get_by_label("Show the checked pictures").click();
        harness.run();
        assert!(harness.query_by_label("Right (1)").is_some());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn a_trained_segmenter_shows_the_marked_and_the_found_mask_of_a_held_out_picture()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("train-masks-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        for index in 0..5_u8 {
            let left = 4 + u32::from(index) * 6;
            for (kind, inside, outside) in [("pictures", 220, 40), ("masks", 255, 0)] {
                let mut bytes = Vec::new();
                GrayImage::from_fn(60, 40, |x, _| {
                    image::Luma([if (left..left + 20).contains(&x) {
                        inside
                    } else {
                        outside
                    }])
                })
                .write_to(
                    &mut std::io::Cursor::new(&mut bytes),
                    image::ImageFormat::Png,
                )?;
                library.add(
                    &bytes,
                    dataset::Source::Import(format!("part{index}.png")),
                    kind,
                    u64::from(index),
                )?;
            }
        }
        let mut harness = drawn(library, tool_segment::ID)?;
        harness
            .get_by_label("Train from pictures and masks")
            .click();
        harness.run();
        let marked = harness.get_by_label("Marked").rect();
        let found = harness.get_by_label("Found").rect();
        assert!(marked.right() < found.left() && marked.size() == found.size());
        assert!(
            harness
                .query_by_label_contains("part0.png: overlap")
                .is_some()
        );
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn boxes_around_characters_teach_a_line_from_a_camera_and_show_marked_and_found()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = std::env::temp_dir().join(format!("train-boxes-{}", std::process::id()));
        let mut library = dataset::Dataset::open(&folder)?;
        // Two bars 14 high, with nothing to say what they are but their boxes.
        let mut bytes = Vec::new();
        GrayImage::from_fn(60, 30, |x, y| {
            let bar = (10..14).contains(&x) || (30..40).contains(&x);
            image::Luma([if bar && (8..22).contains(&y) { 0 } else { 255 }])
        })
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )?;
        let camera = dataset::Source::Camera {
            camera: "camera1".to_owned(),
            runtime: None,
            scan: None,
        };
        let id = library.add(&bytes, camera, "lines", 1)?;
        assert!(learn_font_from_library(&library, false, 128).is_err());
        let boxed = |label: &str, left, right| dataset::LabelBox {
            label: label.to_owned(),
            place: tool_api::Rect::axis_aligned(left, 6.0, right - left, 18.0),
        };
        library.set_boxes(id, vec![boxed("OO", 28.0, 42.0), boxed("I", 8.0, 16.0)])?;
        assert!(
            learn_font_from_library(&library, false, 128)
                .err()
                .is_some_and(|reason| reason.contains("one character per box"))
        );
        let mut turned = boxed("O", 28.0, 42.0);
        turned.place.angle_deg = 10.0;
        library.set_boxes(id, vec![turned])?;
        assert!(
            learn_font_from_library(&library, false, 128)
                .err()
                .is_some_and(|reason| reason.contains("is turned"))
        );
        // The order the boxes were drawn in does not matter.
        library.set_boxes(id, vec![boxed("O", 28.0, 42.0), boxed("I", 8.0, 16.0)])?;
        let mut harness = drawn(library, tool_ocr_classic::ID)?;
        harness.get_by_label("Learn the font").click();
        harness.run();
        for text in ["Right (1)", "Wrong (0)", "IO", "Marked", "Found"] {
            assert!(harness.query_by_label(text).is_some(), "no '{text}'");
        }
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }
}
