//! The tag table: the program's tags with their types, and the values the last run left in them.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};
use tool_api::{IntKind, PortType, Value};
use visioncore::{DataType, TagId};

use crate::project::{Project, type_name};

/// The types a tag can have in the table.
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
    match value {
        Value::Integer(integer) => integer.value().to_string(),
        Value::Real(number) => format!("{number:.4}"),
        Value::LReal(number) => format!("{number:.6}"),
        Value::Bool(flag) => flag.to_string().to_uppercase(),
        Value::Text(text) => format!("'{text}'"),
        Value::Point(point) => format!("({:.2}, {:.2})", point.x, point.y),
        Value::List { items, .. } => format!("{} item(s)", items.len()),
        other => other.port_type().to_string(),
    }
}

/// Draws the table. `values` are the tag values of the last run.
pub fn show(ui: &mut Ui, project: &mut Project, values: &BTreeMap<TagId, Value>) {
    if ui.button("Add tag").clicked() {
        let name = format!("Tag {}", project.job.tags.tags.len() + 1);
        project.add_tag(&name, PortType::Integer(IntKind::DInt));
    }
    if project.job.tags.tags.is_empty() {
        ui.weak("No tags yet. A tool writes its outputs to tags, and tags are how the outside world sees the results.");
        return;
    }
    let mut remove = None;
    let types = offered();
    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("tags")
            .num_columns(6)
            .striped(true)
            .show(ui, |ui| {
                for heading in ["Name", "Type", "Retentive", "Value", "Comment", ""] {
                    ui.strong(heading);
                }
                ui.end_row();
                for (row, tag) in project.job.tags.tags.values_mut().enumerate() {
                    let named = |what: &str| format!("{what} of tag {}", row + 1);
                    let name =
                        ui.add_sized([140.0, 20.0], egui::TextEdit::singleline(&mut tag.name));
                    name.widget_info(|| {
                        egui::WidgetInfo::text_edit(true, "", &tag.name, named("Name"))
                    });
                    let shown = type_name(&tag.data_type);
                    let combo = egui::ComboBox::from_id_salt(("type", tag.id))
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for option in &types {
                                let current = tag.data_type == DataType::Scalar(option.clone());
                                if ui.selectable_label(current, option.to_string()).clicked()
                                    && !current
                                {
                                    tag.data_type = DataType::Scalar(option.clone());
                                    tag.initial = None;
                                }
                            }
                        });
                    combo.response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, named("Type"))
                    });
                    let retentive = ui.checkbox(&mut tag.retentive, "");
                    retentive.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            true,
                            tag.retentive,
                            named("Retentive"),
                        )
                    });
                    ui.monospace(
                        values
                            .get(&tag.id)
                            .map_or_else(|| "-".to_owned(), value_text),
                    );
                    let comment =
                        ui.add_sized([200.0, 20.0], egui::TextEdit::singleline(&mut tag.comment));
                    comment.widget_info(|| {
                        egui::WidgetInfo::text_edit(true, "", &tag.comment, named("Comment"))
                    });
                    if ui.button("Delete").clicked() {
                        remove = Some(tag.id);
                    }
                    ui.end_row();
                }
            });
    });
    if let Some(id) = remove {
        project.remove_tag(id);
    }
}
