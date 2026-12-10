//! Data types in the tag table: an editor for the type of a tag or of a member, and the section
//! that defines user data types (tables of members, as in a PLC).

use eframe::egui::{self, Ui};
use tool_api::{IntKind, PortType};
use visioncore::{DataType, DataTypeId, UserTypes};

use studio_core::project::{Project, type_name_in};

/// The elementary types a tag, a member or an array element can have.
pub(crate) fn scalar_types() -> Vec<PortType> {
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

/// Edits a data type: a combo box with the elementary types, ARRAY and the user data types, and
/// for an array its bounds and element type. `exclude` is a data type that may not be chosen (the
/// one being edited, so it cannot hold itself). `label` names the combo box for screen readers.
/// Returns whether the type changed.
pub fn type_editor(
    ui: &mut Ui,
    id: egui::Id,
    data_type: &mut DataType,
    types: &UserTypes,
    exclude: Option<DataTypeId>,
    label: &str,
) -> bool {
    let mut changed = false;
    let shown = if matches!(data_type, DataType::Array { .. }) {
        "ARRAY".to_owned()
    } else {
        type_name_in(data_type, types)
    };
    let combo = egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for option in scalar_types() {
                let current = *data_type == DataType::Scalar(option.clone());
                if ui.selectable_label(current, option.to_string()).clicked() && !current {
                    *data_type = DataType::Scalar(option);
                    changed = true;
                }
            }
            let is_array = matches!(data_type, DataType::Array { .. });
            if ui.selectable_label(is_array, "ARRAY").clicked() && !is_array {
                *data_type =
                    DataType::array(DataType::Scalar(PortType::Integer(IntKind::DInt)), 0, 9);
                changed = true;
            }
            for (type_id, definition) in types {
                if Some(*type_id) == exclude {
                    continue;
                }
                let current = *data_type == DataType::Udt(*type_id);
                if ui.selectable_label(current, &definition.name).clicked() && !current {
                    *data_type = DataType::Udt(*type_id);
                    changed = true;
                }
            }
        });
    let label = label.to_owned();
    combo
        .response
        .widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label.clone()));
    if let DataType::Array {
        element,
        lower,
        upper,
    } = data_type
    {
        ui.horizontal(|ui| {
            let first = ui.label("from").id;
            changed |= ui
                .add(egui::DragValue::new(lower))
                .labelled_by(first)
                .changed();
            let last = ui.label("to").id;
            changed |= ui
                .add(egui::DragValue::new(upper))
                .labelled_by(last)
                .changed();
            if *upper < *lower {
                *upper = *lower;
            }
            ui.label("of");
            changed |= type_editor(
                ui,
                id.with("element"),
                element,
                types,
                exclude,
                "Element type",
            );
        });
    }
    changed
}

/// What the user asked for in the section.
enum Action {
    Add,
    Remove(DataTypeId),
    AddMember(DataTypeId),
    RemoveMember(DataTypeId, usize),
}

/// Draws the section: a button to add a data type, and each type with its members.
pub fn show(ui: &mut Ui, project: &mut Project) {
    let mut action = None;
    crate::properties::show_note(ui, "data-types");
    let problems = project.data_type_problems();
    egui::CollapsingHeader::new("Data types")
        .id_salt("data-types")
        .show(ui, |ui| {
            if ui.button("Add data type").clicked() {
                action = Some(Action::Add);
            }
            if project.job.types.is_empty() {
                ui.weak(
                    "No data types yet. A data type is a table of members that a tag can have.",
                );
            }
            for problem in &problems {
                ui.colored_label(egui::Color32::LIGHT_RED, problem);
            }
            let in_use: std::collections::BTreeSet<DataTypeId> = project
                .job
                .types
                .keys()
                .copied()
                .filter(|id| project.data_type_in_use(*id))
                .collect();
            // The type editors read all the types while one is edited, so each is edited on a copy
            // that is put back.
            let snapshot = project.job.types.clone();
            for (id, definition) in &mut project.job.types {
                egui::CollapsingHeader::new(&definition.name)
                    .id_salt(("data-type", *id))
                    .show(ui, |ui| {
                        let name = ui.label("Data type name").id;
                        ui.add(
                            egui::TextEdit::singleline(&mut definition.name).desired_width(160.0),
                        )
                        .labelled_by(name);
                        egui::Grid::new(("members", *id))
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                for heading in ["Member", "Type", "Comment", ""] {
                                    ui.strong(heading);
                                }
                                ui.end_row();
                                for (index, member) in definition.members.iter_mut().enumerate() {
                                    let named = |what: &str| {
                                        format!(
                                            "{what} of member {} of {}",
                                            index + 1,
                                            snapshot[id].name
                                        )
                                    };
                                    let text = ui.add_sized(
                                        [120.0, 20.0],
                                        egui::TextEdit::singleline(&mut member.name),
                                    );
                                    text.widget_info(|| {
                                        egui::WidgetInfo::text_edit(
                                            true,
                                            "",
                                            &member.name,
                                            named("Name"),
                                        )
                                    });
                                    ui.vertical(|ui| {
                                        type_editor(
                                            ui,
                                            ui.make_persistent_id(("member-type", *id, index)),
                                            &mut member.data_type,
                                            &snapshot,
                                            Some(*id),
                                            &named("Type"),
                                        );
                                    });
                                    let comment = ui.add_sized(
                                        [160.0, 20.0],
                                        egui::TextEdit::singleline(&mut member.comment),
                                    );
                                    comment.widget_info(|| {
                                        egui::WidgetInfo::text_edit(
                                            true,
                                            "",
                                            &member.comment,
                                            named("Comment"),
                                        )
                                    });
                                    if ui
                                        .button("Remove member")
                                        .on_hover_text(named("Remove"))
                                        .clicked()
                                    {
                                        action = Some(Action::RemoveMember(*id, index));
                                    }
                                    ui.end_row();
                                }
                            });
                        ui.horizontal(|ui| {
                            if ui.button("Add member").clicked() {
                                action = Some(Action::AddMember(*id));
                            }
                            let used = in_use.contains(id);
                            if ui
                                .add_enabled(!used, egui::Button::new("Remove data type"))
                                .on_disabled_hover_text(
                                    "A tag or another data type uses it: change those first.",
                                )
                                .clicked()
                            {
                                action = Some(Action::Remove(*id));
                            }
                        });
                    });
            }
        });
    match action {
        Some(Action::Add) => {
            let name = format!("Data type {}", project.job.types.len() + 1);
            project.add_data_type(&name);
        }
        Some(Action::Remove(id)) => {
            crate::properties::note(ui, "data-types", project.remove_data_type(id));
        }
        Some(Action::AddMember(id)) => {
            crate::properties::note(ui, "data-types", project.add_member(id));
        }
        Some(Action::RemoveMember(id, index)) => {
            if let Some(definition) = project.job.types.get_mut(&id)
                && index < definition.members.len()
            {
                definition.members.remove(index);
            }
        }
        None => {}
    }
}
