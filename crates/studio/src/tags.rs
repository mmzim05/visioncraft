//! The tag table: the program's tags with their types, and the values the last run left in them.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};
use tool_api::{IntKind, PortType, Value};
use visioncore::{DataType, TagId};

use studio_core::project::Project;

/// The types a pin of a folder can have besides an image: the elementary types.
fn offered() -> Vec<PortType> {
    let mut types = vec![PortType::Bool];
    types.extend(
        [
            IntKind::SInt,
            IntKind::Int,
            IntKind::DInt,
            IntKind::LInt,
            IntKind::USInt,
            IntKind::UInt,
            IntKind::UDInt,
            IntKind::ULInt,
        ]
        .map(PortType::Integer),
    );
    types.extend([
        PortType::Real,
        PortType::LReal,
        PortType::Text,
        PortType::Point,
        PortType::Line,
        PortType::Circle,
    ]);
    types
}

/// The types a pin of a folder can have: those of a tag, and an image.
pub(crate) fn pin_types() -> Vec<PortType> {
    let mut types = vec![PortType::Image];
    types.extend(offered());
    types
}

/// A value as one line of text.
#[must_use]
pub fn value_text(value: &Value) -> String {
    value.summary()
}

/// The height of a row of one-line cells, and of a row whose type is an array (which shows its
/// bounds and element type under the combo box).
const ROW: f32 = 26.0;
const ARRAY_ROW: f32 = 92.0;

/// The columns: a title and a first width.
const COLUMNS: [(&str, f32); 7] = [
    ("#", 34.0),
    ("Name", 130.0),
    ("Type", 150.0),
    ("Retentive", 72.0),
    ("Value", 110.0),
    ("Comment", 150.0),
    ("", 60.0),
];

/// Draws the table like a spreadsheet: a shaded header row, a column of row numbers, lines
/// between the cells and a highlighted selected row. `values` are the tag values of the last run.
pub fn show(ui: &mut Ui, project: &mut Project, values: &BTreeMap<TagId, Value>) {
    crate::data_types::show(ui, project);
    if ui.button("Add tag").clicked() {
        let name = format!("Tag {}", project.job.tags.tags.len() + 1);
        project.add_tag(&name, PortType::Integer(IntKind::DInt));
    }
    if project.job.tags.tags.is_empty() {
        ui.weak(
            "No tags yet. A tool writes its outputs to tags, and tags are how the outside \
             world sees the results.",
        );
        return;
    }
    let selected_key = ui.make_persistent_id("tag table selection");
    let mut selected: Option<TagId> = ui.data(|data| data.get_temp(selected_key));
    let ids: Vec<TagId> = project.job.tags.tags.keys().copied().collect();
    let heights: Vec<f32> = ids
        .iter()
        .map(
            |id| match project.job.tags.tags.get(id).map(|tag| &tag.data_type) {
                Some(DataType::Array { .. }) => ARRAY_ROW,
                _ => ROW,
            },
        )
        .collect();
    let types_in_use = project.job.types.clone();
    let line = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
    let header_fill = ui.visuals().widgets.inactive.weak_bg_fill;
    let selected_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.5);
    let mut remove = None;
    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut table = egui_extras::TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for (_, width) in COLUMNS {
            table = table.column(
                egui_extras::Column::initial(width)
                    .at_least(24.0)
                    .clip(true),
            );
        }
        table
            .header(ROW, |mut header| {
                for (title, _) in COLUMNS {
                    let (_, response) = header.col(|ui| {
                        ui.painter().rect_filled(ui.max_rect(), 0.0, header_fill);
                        ui.painter().rect_stroke(
                            ui.max_rect(),
                            0.0,
                            line,
                            egui::StrokeKind::Inside,
                        );
                        ui.add_space(4.0);
                        ui.strong(title);
                    });
                    let _ = response;
                }
            })
            .body(|body| {
                body.heterogeneous_rows(heights.iter().copied(), |mut row| {
                    let index = row.index();
                    let id = ids[index];
                    let is_selected = selected == Some(id);
                    let Some(tag) = project.job.tags.tags.get_mut(&id) else {
                        return;
                    };
                    let named = |what: &str| format!("{what} of tag {}", index + 1);
                    let cell = |row: &mut egui_extras::TableRow<'_, '_>,
                                numbered: bool,
                                add: &mut dyn FnMut(&mut Ui)| {
                        let (_, response) = row.col(|ui| {
                            let rect = ui.max_rect();
                            if numbered {
                                ui.painter().rect_filled(rect, 0.0, header_fill);
                            } else if is_selected {
                                ui.painter().rect_filled(rect, 0.0, selected_fill);
                            }
                            ui.painter()
                                .rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
                            ui.add_space(3.0);
                            add(ui);
                        });
                        response
                    };
                    let number = cell(&mut row, true, &mut |ui| {
                        ui.weak((index + 1).to_string());
                    });
                    if number.interact(egui::Sense::click()).clicked() {
                        selected = Some(id);
                    }
                    cell(&mut row, false, &mut |ui| {
                        let name = ui.add(
                            egui::TextEdit::singleline(&mut tag.name)
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        name.widget_info(|| {
                            egui::WidgetInfo::text_edit(true, "", &tag.name, named("Name"))
                        });
                        if name.gained_focus() {
                            selected = Some(id);
                        }
                    });
                    cell(&mut row, false, &mut |ui| {
                        let before = tag.data_type.clone();
                        let edited = ui
                            .vertical(|ui| {
                                crate::data_types::type_editor(
                                    ui,
                                    ui.make_persistent_id(("type", tag.id)),
                                    &mut tag.data_type,
                                    &types_in_use,
                                    None,
                                    &named("Type"),
                                )
                            })
                            .inner;
                        if edited && tag.data_type != before {
                            tag.initial = None;
                        }
                    });
                    cell(&mut row, false, &mut |ui| {
                        let retentive = ui.checkbox(&mut tag.retentive, "");
                        retentive.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::CheckBox,
                                true,
                                tag.retentive,
                                named("Retentive"),
                            )
                        });
                    });
                    cell(&mut row, false, &mut |ui| {
                        ui.monospace(
                            values
                                .get(&tag.id)
                                .map_or_else(|| "-".to_owned(), value_text),
                        );
                    });
                    cell(&mut row, false, &mut |ui| {
                        let comment = ui.add(
                            egui::TextEdit::singleline(&mut tag.comment)
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        comment.widget_info(|| {
                            egui::WidgetInfo::text_edit(true, "", &tag.comment, named("Comment"))
                        });
                        if comment.gained_focus() {
                            selected = Some(id);
                        }
                    });
                    cell(&mut row, false, &mut |ui| {
                        if ui.small_button("Delete").clicked() {
                            remove = Some(tag.id);
                        }
                    });
                });
            });
    });
    ui.data_mut(|data| {
        if let Some(id) = selected {
            data.insert_temp(selected_key, id);
        } else {
            data.remove::<TagId>(selected_key);
        }
    });
    if let Some(id) = remove {
        project.remove_tag(id);
    }
}
