//! The properties pane: the parameters of the selected node, built only from the tool's
//! descriptor.

use eframe::egui::{self, Ui};
use tool_api::{Descriptor, ParamKind, ParamSpec, ParamValue, PortType};
use visioncore::{Binding, DataType, NodeId, NodeKind};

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
    writes_section(ui, project, id, &descriptor);
}

/// Where the outputs of the node go: for each output, the tag it writes to after every scan.
fn writes_section(ui: &mut Ui, project: &mut Project, id: NodeId, descriptor: &Descriptor) {
    let outputs: Vec<_> = descriptor
        .outputs
        .iter()
        .filter(|port| port.port_type != PortType::Image)
        .collect();
    if outputs.is_empty() {
        return;
    }
    ui.separator();
    ui.strong("Write outputs to tags");
    let mut change = None;
    egui::Grid::new("writes").num_columns(2).show(ui, |ui| {
        for port in outputs {
            let label = ui.label(&port.name).id;
            let current = project
                .job
                .graph
                .nodes
                .get(&id)
                .and_then(|node| node.writes.get(&port.name))
                .copied();
            let shown = current
                .and_then(|tag| project.job.tags.tags.get(&tag))
                .map_or("(none)", |tag| tag.name.as_str())
                .to_owned();
            let combo = egui::ComboBox::from_id_salt(("write", &port.name))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(current.is_none(), "(none)").clicked() {
                        change = Some((port.name.clone(), None));
                    }
                    for tag in project.job.tags.tags.values() {
                        if tag.data_type == DataType::Scalar(port.port_type.clone())
                            && ui
                                .selectable_label(current == Some(tag.id), &tag.name)
                                .clicked()
                        {
                            change = Some((port.name.clone(), Some(tag.id)));
                        }
                    }
                });
            combo.response.labelled_by(label);
            ui.end_row();
        }
    });
    if let Some((output, tag)) = change {
        let _ = project.set_write(id, &output, tag);
    }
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
