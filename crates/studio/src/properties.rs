//! The properties pane: the parameters of the selected node, built only from the tool's
//! descriptor.

use eframe::egui::{self, Ui};
use tool_api::{ParamKind, ParamSpec, ParamValue};
use visioncore::{Binding, NodeId, NodeKind};

use crate::project::Project;

/// Draws the parameters of `selected`, or a hint when nothing is selected.
pub fn show(ui: &mut Ui, project: &mut Project, selected: Option<NodeId>) {
    let Some(id) = selected else {
        ui.weak("Select a node to see its parameters.");
        return;
    };
    let Some(node) = project.job.graph.nodes.get(&id) else {
        ui.weak("Select a node to see its parameters.");
        return;
    };
    let Some(descriptor) = project.descriptor_of(node).cloned() else {
        ui.weak("This node has no parameters.");
        return;
    };
    ui.heading(&descriptor.name);
    ui.weak(&descriptor.category);
    ui.separator();
    if descriptor.params.is_empty() {
        ui.weak("This tool has no parameters.");
    }
    let Some(node) = project.job.graph.nodes.get_mut(&id) else {
        return;
    };
    let NodeKind::Tool(tool) = &mut node.kind else {
        return;
    };
    egui::Grid::new("params").num_columns(2).show(ui, |ui| {
        for spec in &descriptor.params {
            let name = ui.label(&spec.label).id;
            let current = match tool.params.get(&spec.name) {
                Some(Binding::Literal(value)) => value.clone(),
                _ => spec.default.clone(),
            };
            if let Some(edited) = edit(ui, spec, &current, name) {
                tool.params
                    .insert(spec.name.clone(), Binding::Literal(edited));
            }
            ui.end_row();
        }
    });
}

/// Draws the editor for one parameter. Returns the new value when the user changed it.
fn edit(ui: &mut Ui, spec: &ParamSpec, current: &ParamValue, name: egui::Id) -> Option<ParamValue> {
    match (&spec.kind, current) {
        (ParamKind::Number { min, max }, ParamValue::Number(value)) => {
            let mut edited = *value;
            let response = ui.add(egui::Slider::new(&mut edited, *min..=*max));
            let response = response.labelled_by(name);
            response.changed().then_some(ParamValue::Number(edited))
        }
        (ParamKind::Integer { min, max }, ParamValue::Integer(value)) => {
            let mut edited = *value;
            let response = ui.add(egui::Slider::new(&mut edited, *min..=*max));
            let response = response.labelled_by(name);
            response.changed().then_some(ParamValue::Integer(edited))
        }
        (ParamKind::Bool, ParamValue::Bool(value)) => {
            let mut edited = *value;
            let response = ui.checkbox(&mut edited, "");
            let response = response.labelled_by(name);
            response.changed().then_some(ParamValue::Bool(edited))
        }
        (ParamKind::Text, ParamValue::Text(value)) => {
            let mut edited = value.clone();
            let response = ui.add(egui::TextEdit::singleline(&mut edited).desired_width(160.0));
            let response = response.labelled_by(name);
            response.changed().then_some(ParamValue::Text(edited))
        }
        (ParamKind::Choice { options }, ParamValue::Choice(value)) => {
            let mut edited = value.clone();
            let combo = egui::ComboBox::from_id_salt(&spec.name)
                .selected_text(&edited)
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut edited, option.clone(), option);
                    }
                });
            combo.response.labelled_by(name);
            (edited != *value).then_some(ParamValue::Choice(edited))
        }
        _ => {
            // Points, lines, circles and regions are edited on the image; settings come from the
            // device. Until those editors exist the value is shown as it is.
            ui.weak(format!("{current:?}"));
            None
        }
    }
}
