//! The properties pane: the parameters of the selected node, built only from the tool's
//! descriptor.

use eframe::egui::{self, Ui};
use tool_api::{ParamKind, ParamSpec, ParamValue, PortType, Region};
use visioncore::{Binding, NodeId, NodeKind};

use studio_core::project::Project;

/// Fits an Edge classifier from the library: each of the `classes` is a tag, and its pictures
/// are the pictures with that tag. Gives the model as text, or why it could not be made.
pub fn train_from_library(
    library: &dataset::Dataset,
    classes: &[String],
) -> Result<(String, String), String> {
    // Each class with its pictures and the hash of each.
    type Pictures = Vec<(image::GrayImage, Option<String>)>;
    let mut sets: Vec<(String, Pictures)> = Vec::new();
    for class in classes {
        let filter = dataset::Filter {
            tags: std::iter::once(class.clone()).collect(),
            ..dataset::Filter::default()
        };
        let mut pictures = Vec::new();
        for id in library.list(&filter) {
            let bytes = library.bytes(id).map_err(|error| error.to_string())?;
            let picture = image::load_from_memory(&bytes)
                .map_err(|error| format!("a picture of '{class}' cannot be read: {error}"))?;
            pictures.push((picture.to_luma8(), Some(format!("{id:?}"))));
        }
        sets.push((class.clone(), pictures));
    }
    let examples: Vec<edge_classify::Examples<'_>> = sets
        .iter()
        .map(|(name, pictures)| edge_classify::Examples {
            name,
            pictures: pictures.clone(),
        })
        .collect();
    edge_classify::train_validated(&examples)
        .map(|(model, validation)| {
            let result = validation.map_or_else(
                || {
                    "Too few pictures to hold some out (five per class are needed to check the model)."
                        .to_owned()
                },
                |validation| {
                    let classes: Vec<String> = validation
                        .per_class
                        .iter()
                        .map(|(name, held, right)| format!("{name} {right}/{held}"))
                        .collect();
                    let wrong: Vec<String> = validation
                        .wrong
                        .iter()
                        .map(|(class, hash, taken_for)| {
                            format!(
                                "{} is {class}, taken for {taken_for}",
                                hash.as_deref().map_or("a picture", |h| &h[..h.len().min(8)])
                            )
                        })
                        .collect();
                    format!(
                        "Checked on pictures held out of a first fit: {} of {} right ({}).{}",
                        validation.correct(),
                        validation.held_out(),
                        classes.join(", "),
                        if wrong.is_empty() {
                            String::new()
                        } else {
                            format!(" Wrong: {}.", wrong.join("; "))
                        }
                    )
                },
            );
            (model.to_text(), result)
        })
        .map_err(|error| error.to_string())
}

/// Fits an Edge segmenter from the library: a picture in the folder `pictures` and the picture
/// with the same file name in the folder `masks` (white where the thing is) are one example.
pub fn train_segment_from_library(library: &dataset::Dataset) -> Result<(String, String), String> {
    let in_folder = |folder: &str| {
        library.list(&dataset::Filter {
            folder: Some(folder.to_owned()),
            ..dataset::Filter::default()
        })
    };
    let name_of = |id: package::Hash| Some(crate::gallery::pair_name(library, id));
    let masks: std::collections::BTreeMap<String, package::Hash> = in_folder("masks")
        .into_iter()
        .filter_map(|id| name_of(id).map(|name| (name, id)))
        .collect();
    let gray = |id: package::Hash| -> Result<image::GrayImage, String> {
        let bytes = library.bytes(id).map_err(|error| error.to_string())?;
        image::load_from_memory(&bytes)
            .map(|picture| picture.to_luma8())
            .map_err(|error| error.to_string())
    };
    let mut examples = Vec::new();
    for id in in_folder("pictures") {
        if let Some(mask) = name_of(id).and_then(|name| masks.get(&name)) {
            examples.push((gray(id)?, gray(*mask)?));
        }
    }
    if examples.is_empty() {
        return Err(
            "no picture in the folder 'pictures' has a mask with the same file name in the \
             folder 'masks'"
                .to_owned(),
        );
    }
    edge_segment::train_validated(&examples)
        .map(|(model, validation)| {
            let result = validation.map_or_else(
                || "Too few examples to hold some out (five are needed to check the model).".to_owned(),
                |v| {
                    format!(
                        "Checked on {} example(s) held out of a first fit: {:.1} % of pixels right, overlap {:.1} %.",
                        v.held_out,
                        v.accuracy * 100.0,
                        v.overlap * 100.0
                    )
                },
            );
            (model.to_text(), result)
        })
        .map_err(|error| error.to_string())
}

/// Learns the font of a Classic OCR node from the library: each picture in the folder `lines` is
/// a line of text, and what it says is its file name without the extension (`SN90817.png`).
pub fn learn_font_from_library(
    library: &dataset::Dataset,
    bright: bool,
    threshold: u8,
) -> Result<(String, String), String> {
    let mut examples = Vec::new();
    for id in library.list(&dataset::Filter {
        folder: Some("lines".to_owned()),
        ..dataset::Filter::default()
    }) {
        let Some(dataset::Source::Import(file)) = library.meta(id).map(|meta| meta.source.clone())
        else {
            continue;
        };
        let typed = std::path::Path::new(&file)
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let bytes = library.bytes(id).map_err(|error| error.to_string())?;
        let picture = image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
        examples.push((picture.to_luma8(), typed));
    }
    tool_ocr_classic::learn_checked(&examples, bright, threshold).map(|(font, wrong)| {
        let result = if wrong.is_empty() {
            "Every example line reads back right.".to_owned()
        } else {
            format!("These lines do not read back right: {}.", wrong.join("; "))
        };
        (font, result)
    })
}

/// The Learn section of a Classic OCR node.
fn learn_font_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
) {
    ui.strong("Learn a font from your printing");
    let Some(library) = library else {
        ui.weak("Save the project and fill its Dataset pane first.");
        return;
    };
    ui.weak(
        "Put pictures of lines of text in the library folder 'lines', each named by what it \
         says (SN90817.png). The polarity and threshold below are used to cut the characters.",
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
    let result_key = ui.make_persistent_id(("learn-font-result", node));
    if ui.button("Learn the font").clicked() {
        let message = match learn_font_from_library(library, bright, threshold) {
            Ok((font, result)) => {
                project.set_param(node, "font", ParamValue::Text(font));
                format!("Learned. {result}")
            }
            Err(reason) => format!("Not learned: {reason}"),
        };
        ui.data_mut(|data| data.insert_temp(result_key, message));
    }
    if let Some(message) = ui.data(|data| data.get_temp::<String>(result_key)) {
        ui.label(message);
    }
}

/// The Train section of a Segment node: pictures and masks of the library.
fn train_segment_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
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
    let result_key = ui.make_persistent_id(("train-segment-result", node));
    if ui.button("Train from pictures and masks").clicked() {
        let message = match train_segment_from_library(library) {
            Ok((model, result)) => {
                project.set_param(node, "model", ParamValue::Text(model));
                format!("Trained. {result}")
            }
            Err(reason) => format!("Not trained: {reason}"),
        };
        ui.data_mut(|data| data.insert_temp(result_key, message));
    }
    if let Some(message) = ui.data(|data| data.get_temp::<String>(result_key)) {
        ui.label(message);
    }
}

/// The Train section of a Classify node: the tags of the library are the classes.
fn train_section(
    ui: &mut Ui,
    project: &mut Project,
    node: NodeId,
    library: Option<&dataset::Dataset>,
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
    let mut left_out: std::collections::BTreeSet<String> =
        ui.data_mut(|data| data.get_temp(key).unwrap_or_default());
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
    let result_key = ui.make_persistent_id(("train-result", node));
    if ui.button("Train from these classes").clicked() {
        let message = match train_from_library(library, &classes) {
            Ok(model) => {
                project.set_param(node, "model", ParamValue::Text(model.0));
                format!("Trained on {} class(es). {}", classes.len(), model.1)
            }
            Err(reason) => format!("Not trained: {reason}"),
        };
        ui.data_mut(|data| data.insert_temp(result_key, message));
    }
    if let Some(message) = ui.data(|data| data.get_temp::<String>(result_key)) {
        ui.label(message);
    }
}

/// Draws the parameters of `selected`, or a hint when nothing is selected.
pub fn show(
    ui: &mut Ui,
    project: &mut Project,
    selected: Option<NodeId>,
    timings: &crate::Timings,
    breakpoints: &mut std::collections::BTreeSet<NodeId>,
    devices: &crate::devices_pane::DevicesEditor,
    dataset: Option<&dataset::Dataset>,
) {
    let Some(id) = selected else {
        if let Some(block) = project.open_block().filter(|_| project.scope().is_empty()) {
            show_block_definition(ui, project, block);
        } else {
            ui.weak("Select a node to see its parameters.");
        }
        return;
    };
    let Some(node) = project.graph().nodes.get(&id) else {
        ui.weak("Select a node to see its parameters.");
        return;
    };
    if matches!(node.kind, NodeKind::Folder(_)) {
        show_folder(ui, project, id, timings);
        return;
    }
    if matches!(node.kind, NodeKind::Script(_)) {
        show_script(ui, project, id, timings);
        return;
    }
    if let NodeKind::Block(instance) = &node.kind {
        let block = instance.block;
        show_block_instance(ui, project, id, block);
        return;
    }
    let Some(descriptor) = project.descriptor_of(node).cloned() else {
        ui.weak("This node has no parameters.");
        return;
    };
    ui.heading(&descriptor.name);
    ui.weak(&descriptor.category);
    node_settings(ui, project, id);
    // Why the node failed, in words, where the user is looking at its settings.
    if let Some(timing) = timings.at(project.scope(), project.open_block().is_some(), &id) {
        match &timing.status {
            visioncore::NodeStatus::Failed(message) => {
                ui.colored_label(
                    crate::timings::status_color(&timing.status),
                    format!("Failed in the last run: {message}"),
                );
            }
            visioncore::NodeStatus::Skipped => {
                ui.colored_label(
                    crate::timings::status_color(&timing.status),
                    "Skipped in the last run: an input has no value.",
                );
            }
            visioncore::NodeStatus::Ok | visioncore::NodeStatus::Disabled => {}
        }
    }
    let mut stop = breakpoints.contains(&id);
    if ui
        .checkbox(&mut stop, "Breakpoint before this node")
        .on_hover_text("A scan started by hand stops here while the runtime is deactivated.")
        .changed()
    {
        if stop {
            breakpoints.insert(id);
        } else {
            breakpoints.remove(&id);
        }
    }
    ui.separator();
    if descriptor.id == tool_classify::ID {
        train_section(ui, project, id, dataset);
        ui.separator();
    } else if descriptor.id == tool_ocr_classic::ID {
        learn_font_section(ui, project, id, dataset);
        ui.separator();
    } else if descriptor.id == tool_segment::ID {
        train_segment_section(ui, project, id, dataset);
        ui.separator();
    }
    if descriptor.params.is_empty() {
        ui.weak("This tool has no parameters.");
    }
    // The parameters that read a cell, with what each reads, before the tool is borrowed to change.
    let wires: std::collections::BTreeMap<String, (NodeId, String, Option<String>)> = descriptor
        .params
        .iter()
        .filter_map(|spec| {
            project
                .sheet_param_wire(id, &spec.name)
                .map(|wire| (spec.name.clone(), wire))
        })
        .collect();
    // A change to a cell reference: the parameter and the text, empty to read a value again.
    let mut reference: Option<(String, String)> = None;
    let Some(node) = project.graph_mut().nodes.get_mut(&id) else {
        return;
    };
    let NodeKind::Tool(tool) = &mut node.kind else {
        return;
    };
    // One parameter per block, the label above its editor: a narrow pane then cuts nothing off.
    ui.vertical(|ui| {
        for spec in &descriptor.params {
            let name = ui.label(&spec.label).id;
            let current = match tool.params.get(&spec.name) {
                Some(Binding::Literal(value)) => value.clone(),
                _ => spec.default.clone(),
            };
            let wire = wires.get(&spec.name);
            ui.horizontal(|ui| {
                // Settings are built from a device's own schema: no cell gives them.
                if !matches!(spec.kind, ParamKind::Settings)
                    && let Some(text) = reference_field(ui, id, &spec.name, wire)
                {
                    reference = Some((spec.name.clone(), text));
                }
                ui.add_enabled_ui(wire.is_none(), |ui| {
                    let edited = match &current {
                        ParamValue::Map(map) if matches!(spec.kind, ParamKind::Settings) => {
                            edit_settings(ui, &camera_settings(devices, tool), map)
                        }
                        _ => edit_param(ui, spec, &current, name),
                    };
                    if let Some(edited) = edited {
                        tool.params
                            .insert(spec.name.clone(), Binding::Literal(edited));
                    }
                });
            });
            ui.add_space(4.0);
        }
    });
    if let Some((param, text)) = reference {
        if text.trim().is_empty() {
            project.sheet_unbind_param(id, &param);
            note(ui, "param-reference", Ok(()));
        } else {
            note(
                ui,
                "param-reference",
                project.sheet_bind_param(id, &param, &text),
            );
        }
    }
    show_note(ui, "param-reference");
    let outputs: Vec<(String, PortType)> = descriptor
        .outputs
        .iter()
        .map(|port| (port.name.clone(), port.port_type.clone()))
        .collect();
    writes_section(ui, project, id, &outputs);
}

/// Remembers why the last edit of a pane was refused, or forgets it after one that worked, so
/// [`show_note`] can say it where the user is looking.
pub(crate) fn note<T>(ui: &Ui, key: &str, result: Result<T, crate::EditError>) {
    let id = ui.make_persistent_id(("edit-note", key));
    let text = result.err().map(|error| error.to_string());
    ui.data_mut(|data| match text {
        Some(text) => {
            data.insert_temp(id, text);
        }
        None => data.remove::<String>(id),
    });
}

/// Shows the reason the last edit of a pane was refused, if there is one.
pub(crate) fn show_note(ui: &mut Ui, key: &str) {
    let id = ui.make_persistent_id(("edit-note", key));
    if let Some(text) = ui.data(|data| data.get_temp::<String>(id)) {
        ui.colored_label(egui::Color32::LIGHT_RED, text);
    }
}

/// Whose pins a pin editor changes.
#[derive(Clone, Copy)]
enum PinOwner {
    Folder(NodeId),
    Block(visioncore::BlockId),
    Script(NodeId),
}

/// The properties of a folder: its name, its pins and where its outputs are written.
fn show_folder(ui: &mut Ui, project: &mut Project, id: NodeId, timings: &crate::Timings) {
    ui.heading("Folder");
    ui.weak("Groups nodes. Its pins are what goes in and out; open it to wire them.");
    node_settings(ui, project, id);
    if let Some(timing) = timings.at(project.scope(), project.open_block().is_some(), &id)
        && let visioncore::NodeStatus::Failed(message) = &timing.status
    {
        ui.colored_label(
            crate::timings::status_color(&timing.status),
            format!("Failed in the last run: {message}"),
        );
    }
    ui.separator();
    ui.strong("Pins");
    let Some(ports) = project
        .graph()
        .nodes
        .get(&id)
        .and_then(|node| project.ports_of(node))
    else {
        return;
    };
    pins_section(ui, project, PinOwner::Folder(id), &ports);
    writes_section(ui, project, id, &ports.outputs);
}

/// The properties of an instance of a function block: its name and where its outputs are written.
/// The pins belong to the definition.
fn show_block_instance(ui: &mut Ui, project: &mut Project, id: NodeId, block: visioncore::BlockId) {
    let name = project
        .job
        .blocks
        .get(&block)
        .map_or_else(|| "?".to_owned(), |found| found.name.clone());
    ui.heading(format!("Function block {name}"));
    ui.weak(
        "An instance of a function block. Open it to change the definition, which every \
         instance shares.",
    );
    node_settings(ui, project, id);
    ui.separator();
    if let Some(ports) = project
        .graph()
        .nodes
        .get(&id)
        .and_then(|node| project.ports_of(node))
    {
        writes_section(ui, project, id, &ports.outputs);
    }
}

/// The properties of the open function block definition: its name and pins.
fn show_block_definition(ui: &mut Ui, project: &mut Project, block: visioncore::BlockId) {
    ui.heading("Function block");
    ui.weak("The definition: every instance shares its nodes and pins.");
    if let Some(found) = project.job.blocks.get_mut(&block) {
        let label = ui.label("Function block name").id;
        ui.add(egui::TextEdit::singleline(&mut found.name).desired_width(f32::INFINITY))
            .labelled_by(label);
    }
    ui.separator();
    ui.strong("Pins");
    let Some(body) = project.job.blocks.get(&block).map(|found| &found.body) else {
        return;
    };
    let ports = studio_core::project::Ports {
        inputs: body
            .inputs
            .iter()
            .map(|pin| (pin.name.clone(), pin.port_type.clone()))
            .collect(),
        outputs: body
            .outputs
            .iter()
            .map(|pin| (pin.name.clone(), pin.port_type.clone()))
            .collect(),
    };
    pins_section(ui, project, PinOwner::Block(block), &ports);
}

/// The pins of a folder or function block with a button to remove each, and the form that adds one.
fn pins_section(
    ui: &mut Ui,
    project: &mut Project,
    owner: PinOwner,
    ports: &studio_core::project::Ports,
) {
    let mut remove: Option<(bool, String)> = None;
    egui::Grid::new("folder-pins")
        .num_columns(3)
        .show(ui, |ui| {
            for (input, pins) in [(true, &ports.inputs), (false, &ports.outputs)] {
                for (name, port_type) in pins {
                    ui.label(if input { "Input" } else { "Output" });
                    ui.label(format!("{name}: {port_type}"));
                    if ui
                        .small_button("Remove")
                        .on_hover_text(format!("Remove the pin {name} and its wires"))
                        .clicked()
                    {
                        remove = Some((input, name.clone()));
                    }
                    ui.end_row();
                }
            }
        });
    if ports.inputs.is_empty() && ports.outputs.is_empty() {
        ui.weak("No pins yet.");
    }
    if let Some((input, name)) = remove {
        let result = match owner {
            PinOwner::Folder(id) => project.remove_pin(id, input, &name),
            PinOwner::Block(id) => project.remove_block_pin(id, input, &name),
            PinOwner::Script(id) => project.remove_script_pin(id, input, &name),
        };
        note(ui, "pins", result);
    }
    show_note(ui, "pins");
    new_pin(ui, project, owner);
}

/// The form that adds a pin.
fn new_pin(ui: &mut Ui, project: &mut Project, owner: PinOwner) {
    #[derive(Clone, Default)]
    struct Form {
        name: String,
        input: bool,
        type_index: usize,
        /// Why the last pin was refused.
        problem: Option<String>,
    }
    let salt = match owner {
        PinOwner::Folder(id) => format!("folder-{id}"),
        PinOwner::Block(id) => format!("block-{id}"),
        PinOwner::Script(id) => format!("script-{id}"),
    };
    let key = ui.make_persistent_id(("new-pin", &salt));
    let mut form: Form = ui.data_mut(|data| data.get_temp(key)).unwrap_or(Form {
        input: true,
        ..Form::default()
    });
    let mut types = crate::tags::pin_types();
    if matches!(owner, PinOwner::Script(_)) {
        // A script cannot take an image, but it reads lists of what the tools find.
        types.retain(visioncore::script_pin_type_ok);
        types.extend([
            PortType::Blob,
            PortType::List(Box::new(PortType::Blob)),
            PortType::List(Box::new(PortType::Point)),
            PortType::List(Box::new(PortType::LReal)),
            PortType::List(Box::new(PortType::Integer(tool_api::IntKind::DInt))),
        ]);
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("New pin name").id;
        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(100.0))
            .labelled_by(label);
        ui.radio_value(&mut form.input, true, "Input");
        ui.radio_value(&mut form.input, false, "Output");
        let type_label = ui.label("Type of the new pin").id;
        let shown = types
            .get(form.type_index)
            .map_or_else(String::new, ToString::to_string);
        egui::ComboBox::from_id_salt(("new-pin-type", &salt))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (index, port_type) in types.iter().enumerate() {
                    ui.selectable_value(&mut form.type_index, index, port_type.to_string());
                }
            })
            .response
            .labelled_by(type_label);
        if ui
            .add_enabled(!form.name.trim().is_empty(), egui::Button::new("Add pin"))
            .clicked()
            && let Some(port_type) = types.get(form.type_index).cloned()
        {
            let added = match owner {
                PinOwner::Folder(id) => project.add_pin(id, form.input, &form.name, port_type),
                PinOwner::Block(id) => project.add_block_pin(id, form.input, &form.name, port_type),
                PinOwner::Script(id) => {
                    project.add_script_pin(id, form.input, &form.name, port_type)
                }
            };
            match added {
                Ok(()) => {
                    form.name.clear();
                    form.problem = None;
                }
                Err(error) => form.problem = Some(error.to_string()),
            }
        }
    });
    if let Some(problem) = &form.problem {
        ui.colored_label(egui::Color32::LIGHT_RED, problem);
    }
    ui.data_mut(|data| data.insert_temp(key, form));
}

/// The properties of a script node: its name, the script, its pins and where its outputs go.
fn show_script(ui: &mut Ui, project: &mut Project, id: NodeId, timings: &crate::Timings) {
    ui.heading("Script");
    ui.weak(
        "Python. Each input pin is a variable. End with a dictionary with a value for each \
         output pin.",
    );
    node_settings(ui, project, id);
    if let Some(timing) = timings.at(project.scope(), project.open_block().is_some(), &id)
        && let visioncore::NodeStatus::Failed(message) = &timing.status
    {
        ui.colored_label(
            crate::timings::status_color(&timing.status),
            format!("Failed in the last run: {message}"),
        );
    }
    ui.separator();
    ui.strong("Script");
    let Some((mut code, names)) =
        project
            .graph()
            .nodes
            .get(&id)
            .and_then(|node| match &node.kind {
                NodeKind::Script(script) => Some((
                    script.code.clone(),
                    script
                        .input_pins
                        .iter()
                        .map(|pin| pin.name.clone())
                        // A script that keeps state has one more variable.
                        .chain(
                            script
                                .keeps_state
                                .then(|| visioncore::SCRIPT_STATE_NAME.to_owned()),
                        )
                        .collect::<Vec<_>>(),
                )),
                _ => None,
            })
    else {
        return;
    };
    let label = ui.label("Script text").id;
    let edited = ui
        .add(
            egui::TextEdit::multiline(&mut code)
                .code_editor()
                .desired_rows(10)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label)
        .changed();
    if edited {
        note(ui, "script", project.set_script_code(id, &code));
    }
    show_note(ui, "script");
    // Whether it compiles, checked again when the text or the input names change.
    let key = ui.make_persistent_id(("script-check", id));
    let wanted = (code.clone(), names.clone());
    /// A script and its input names, with whether it compiled.
    type Checked = ((String, Vec<String>), Result<(), String>);
    let mut checked: Option<Checked> = ui.data_mut(|data| data.get_temp(key));
    if checked.as_ref().map(|(seen, _)| seen) != Some(&wanted) {
        let result = visioncore::ScriptEngine::check(&scripting::MontyEngine::new(), &code, &names);
        checked = Some((wanted, result));
    }
    match checked.as_ref().map(|(_, result)| result) {
        Some(Err(problem)) => {
            ui.colored_label(egui::Color32::LIGHT_RED, problem);
        }
        _ => {
            ui.colored_label(
                egui::Color32::from_rgb(0x4c, 0xd9, 0x64),
                "The script compiles.",
            );
        }
    }
    ui.data_mut(|data| data.insert_temp(key, checked));
    time_limit_row(ui, project, id);
    keeps_state_row(ui, project, id);
    ui.separator();
    ui.strong("Pins");
    let Some(ports) = project
        .graph()
        .nodes
        .get(&id)
        .and_then(|node| project.ports_of(node))
    else {
        return;
    };
    pins_section(ui, project, PinOwner::Script(id), &ports);
    writes_section(ui, project, id, &ports.outputs);
}

/// Whether a script node keeps state between scans.
fn keeps_state_row(ui: &mut Ui, project: &mut Project, id: NodeId) {
    let current = project
        .graph()
        .nodes
        .get(&id)
        .and_then(|node| match &node.kind {
            NodeKind::Script(script) => Some(script.keeps_state),
            _ => None,
        });
    let Some(current) = current else {
        return;
    };
    let mut keeps = current;
    ui.checkbox(&mut keeps, "Keeps state between scans");
    if keeps {
        ui.weak(
            "The script sees a dictionary `state` (empty at first) and must end its \
             result with a 'state' entry for the next scan. It runs in every scan.",
        );
    }
    if keeps != current {
        note(ui, "script", project.set_script_keeps_state(id, keeps));
    }
}

/// The time limit of a script node: the engine's own unless the node sets one.
fn time_limit_row(ui: &mut Ui, project: &mut Project, id: NodeId) {
    let current = project
        .graph()
        .nodes
        .get(&id)
        .and_then(|node| match &node.kind {
            NodeKind::Script(script) => Some(script.time_limit_ms),
            _ => None,
        });
    let Some(current) = current else {
        return;
    };
    let mut own = current.is_some();
    let mut ms = current.unwrap_or(50);
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut own, "Own time limit");
        if own {
            let response = ui.add(
                egui::DragValue::new(&mut ms)
                    .range(1..=visioncore::SCRIPT_TIME_LIMIT_MAX_MS)
                    .suffix(" ms"),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "Script time limit")
            });
        } else {
            ui.weak("The engine's limit (50 ms) applies.");
        }
    });
    let wanted = own.then_some(ms);
    if wanted != current {
        note(ui, "script", project.set_script_time_limit(id, wanted));
    }
}

/// The name of the node and whether it runs. A disabled node does not run and holds its last
/// outputs.
fn node_settings(ui: &mut Ui, project: &mut Project, id: NodeId) {
    let Some(node) = project.graph_mut().nodes.get_mut(&id) else {
        return;
    };
    let label = ui.label("Node name").id;
    ui.add(egui::TextEdit::singleline(&mut node.name).desired_width(f32::INFINITY))
        .labelled_by(label);
    match &mut node.enabled {
        Binding::Literal(enabled) => {
            ui.checkbox(enabled, "Enabled");
        }
        Binding::Tag(_) | Binding::Wire { .. } | Binding::Pin(_) => {
            ui.weak("Whether this node runs is set by a tag or a wire.");
        }
    }
}

/// Where the outputs of the node go: for each output, the tag it writes to after every scan.
fn writes_section(ui: &mut Ui, project: &mut Project, id: NodeId, ports: &[(String, PortType)]) {
    let outputs: Vec<_> = ports
        .iter()
        .filter(|(_, port_type)| *port_type != PortType::Image)
        .collect();
    if outputs.is_empty() {
        return;
    }
    ui.separator();
    ui.strong("Write outputs to tags");
    let mut change = None;
    let mut create = None;
    egui::Grid::new("writes").num_columns(2).show(ui, |ui| {
        for (port_name, port_type) in outputs {
            let label = ui.label(port_name).id;
            let current = project
                .graph()
                .nodes
                .get(&id)
                .and_then(|node| node.writes.get(port_name))
                .copied();
            let shown = current
                .and_then(|tag| project.job.tags.tags.get(&tag))
                .map_or("(none)", |tag| tag.name.as_str())
                .to_owned();
            let combo = egui::ComboBox::from_id_salt(("write", port_name))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(current.is_none(), "(none)").clicked() {
                        change = Some((port_name.clone(), None));
                    }
                    if ui.button("New tag of this type").clicked() {
                        create = Some(port_name.clone());
                        ui.close();
                    }
                    ui.separator();
                    for tag in project.job.tags.tags.values() {
                        if tag.data_type.port_type(&project.job.types).as_ref() == Ok(port_type)
                            && ui
                                .selectable_label(current == Some(tag.id), &tag.name)
                                .clicked()
                        {
                            change = Some((port_name.clone(), Some(tag.id)));
                        }
                    }
                });
            combo.response.labelled_by(label);
            ui.end_row();
        }
    });
    if let Some(output) = create {
        note(
            ui,
            "writes",
            project.add_tag_for_output(id, &output).map(|_| ()),
        );
    }
    if let Some((output, tag)) = change {
        note(ui, "writes", project.set_write(id, &output, tag));
    }
    show_note(ui, "writes");
}

/// The field where a cell reference such as `=B3` is typed for a parameter. It shows the cell
/// the parameter reads, and gives the text when the user finished typing a different one.
fn reference_field(
    ui: &mut Ui,
    node: NodeId,
    param: &str,
    wire: Option<&(NodeId, String, Option<String>)>,
) -> Option<String> {
    let shown = wire.map_or_else(String::new, |(_, output, cell)| {
        cell.clone().unwrap_or_else(|| format!("={output}"))
    });
    let id = ui.make_persistent_id(("param-reference", node, param));
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| shown.clone());
    let response = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(56.0)
                .hint_text("=cell"),
        )
        .on_hover_text("Type = and a cell, then Enter: the parameter reads what that cell shows");
    if response.changed() || response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, text.clone()));
    }
    if response.lost_focus() {
        ui.data_mut(|data| data.remove::<String>(id));
        if text != shown {
            return Some(text);
        }
    } else if !response.has_focus() {
        ui.data_mut(|data| data.remove::<String>(id));
    }
    None
}

/// Draws the editor for one parameter. Returns the new value when the user changed it.
pub(crate) fn edit_param(
    ui: &mut Ui,
    spec: &ParamSpec,
    current: &ParamValue,
    name: egui::Id,
) -> Option<ParamValue> {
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
        (ParamKind::Point, ParamValue::Point(point)) => {
            let mut edited = *point;
            let changed = ui.vertical(|ui| point_row(ui, &mut edited, "point")).inner;
            changed.then_some(ParamValue::Point(edited))
        }
        (ParamKind::Line, ParamValue::Line(line)) => {
            let mut edited = *line;
            let changed = ui
                .vertical(|ui| {
                    let first = point_row(ui, &mut edited.a, "start");
                    let second = point_row(ui, &mut edited.b, "end");
                    first || second
                })
                .inner;
            changed.then_some(ParamValue::Line(edited))
        }
        (ParamKind::Circle, ParamValue::Circle(circle)) => {
            let mut edited = *circle;
            let changed = ui
                .vertical(|ui| {
                    let moved = point_row(ui, &mut edited.center, "center");
                    let sized = number(ui, &mut edited.radius, "radius", 1.0);
                    edited.radius = edited.radius.max(1.0);
                    moved || sized
                })
                .inner;
            changed.then_some(ParamValue::Circle(edited))
        }
        (ParamKind::Region, ParamValue::Region(region)) => {
            let mut edited = region.clone();
            let changed = ui.vertical(|ui| region_editor(ui, &mut edited)).inner;
            changed.then_some(ParamValue::Region(edited))
        }
        _ => {
            // Settings come from the device. Until that editor exists the value is shown as text.
            ui.weak(match current {
                ParamValue::Map(map) => settings_summary(map),
                other => format!("{other:?}"),
            });
            None
        }
    }
}

/// The settings of the camera a node names. With a runtime connected they are those of the
/// driver the runtime uses for that camera; otherwise every camera is the file camera that reads
/// the test pictures.
fn camera_settings(
    devices: &crate::devices_pane::DevicesEditor,
    tool: &visioncore::ToolNode,
) -> Vec<tool_api::ParamSpec> {
    let name = match tool.params.get("device") {
        Some(Binding::Literal(ParamValue::Text(name))) => name.as_str(),
        _ => "",
    };
    devices
        .camera_settings(name)
        .unwrap_or_else(|| driver_file_camera::driver().descriptor().settings.clone())
}

/// An editor for the settings of a device, one row for each setting its driver describes. A
/// setting the user did not touch is not written, so the device keeps its own. Returns the
/// settings when one changed.
fn edit_settings(
    ui: &mut Ui,
    schema: &[tool_api::ParamSpec],
    settings: &std::collections::BTreeMap<String, ParamValue>,
) -> Option<ParamValue> {
    let mut edited = settings.clone();
    let mut changed = false;
    ui.vertical(|ui| {
        for spec in schema {
            ui.horizontal(|ui| {
                let label = ui.label(&spec.label).id;
                let current = settings
                    .get(&spec.name)
                    .cloned()
                    .unwrap_or_else(|| spec.default.clone());
                if let Some(value) = edit_param(ui, spec, &current, label) {
                    edited.insert(spec.name.clone(), value);
                    changed = true;
                }
            });
        }
    });
    changed.then_some(ParamValue::Map(edited))
}

/// The settings of a device as one line of text: "none set", or `name = value` pairs.
fn settings_summary(settings: &std::collections::BTreeMap<String, ParamValue>) -> String {
    if settings.is_empty() {
        return "none set (the camera's own)".to_owned();
    }
    settings
        .iter()
        .map(|(name, value)| match value {
            ParamValue::Number(number) => format!("{name} = {number}"),
            ParamValue::Integer(integer) => format!("{name} = {integer}"),
            ParamValue::Bool(flag) => format!("{name} = {flag}"),
            ParamValue::Text(text) | ParamValue::Choice(text) => format!("{name} = {text}"),
            _ => format!("{name} = ..."),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A number the user drags or types, named for screen readers. Returns whether it changed.
fn number(ui: &mut Ui, value: &mut f64, name: &str, speed: f64) -> bool {
    let response = ui.add(
        egui::DragValue::new(value)
            .speed(speed)
            .prefix(format!("{name} ")),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, name.to_owned()));
    response.changed()
}

/// The two coordinates of a point on one line.
fn point_row(ui: &mut Ui, point: &mut tool_api::Point, name: &str) -> bool {
    ui.horizontal(|ui| {
        let x = number(ui, &mut point.x, &format!("{name} x"), 1.0);
        let y = number(ui, &mut point.y, &format!("{name} y"), 1.0);
        x || y
    })
    .inner
}

/// The shape of a region and its numbers. Returns whether anything changed.
fn region_editor(ui: &mut Ui, region: &mut Region) -> bool {
    let mut changed = false;
    let name = |region: &Region| match region {
        Region::Rect(_) => "Rectangle",
        Region::Ellipse(_) => "Ellipse",
        Region::Ring { .. } => "Ring",
    };
    let shape = egui::ComboBox::from_id_salt("region-shape")
        .selected_text(name(region))
        .show_ui(ui, |ui| {
            for wanted in ["Rectangle", "Ellipse", "Ring"] {
                if ui
                    .selectable_label(name(region) == wanted, wanted)
                    .clicked()
                    && name(region) != wanted
                {
                    *region = reshape(region, wanted);
                    changed = true;
                }
            }
        });
    shape.response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Region shape".to_owned())
    });
    match region {
        Region::Rect(rect) => {
            changed |= point_row(ui, &mut rect.center, "center");
            changed |= number(ui, &mut rect.width, "width", 1.0);
            changed |= number(ui, &mut rect.height, "height", 1.0);
            changed |= number(ui, &mut rect.angle_deg, "angle", 0.5);
            rect.width = rect.width.max(1.0);
            rect.height = rect.height.max(1.0);
        }
        Region::Ellipse(ellipse) => {
            changed |= point_row(ui, &mut ellipse.center, "center");
            changed |= number(ui, &mut ellipse.radius_x, "radius x", 1.0);
            changed |= number(ui, &mut ellipse.radius_y, "radius y", 1.0);
            changed |= number(ui, &mut ellipse.angle_deg, "angle", 0.5);
            ellipse.radius_x = ellipse.radius_x.max(1.0);
            ellipse.radius_y = ellipse.radius_y.max(1.0);
        }
        Region::Ring {
            center,
            inner_radius,
            outer_radius,
        } => {
            changed |= point_row(ui, center, "center");
            changed |= number(ui, inner_radius, "inner radius", 1.0);
            changed |= number(ui, outer_radius, "outer radius", 1.0);
            *inner_radius = inner_radius.max(0.0);
            *outer_radius = outer_radius.max(*inner_radius + 1.0);
        }
    }
    changed
}

/// The region of another shape with the same center and about the same size.
fn reshape(region: &Region, wanted: &str) -> Region {
    let (center, half_w, half_h, angle) = match region {
        Region::Rect(rect) => (
            rect.center,
            rect.width / 2.0,
            rect.height / 2.0,
            rect.angle_deg,
        ),
        Region::Ellipse(ellipse) => (
            ellipse.center,
            ellipse.radius_x,
            ellipse.radius_y,
            ellipse.angle_deg,
        ),
        Region::Ring {
            center,
            outer_radius,
            ..
        } => (*center, *outer_radius, *outer_radius, 0.0),
    };
    match wanted {
        "Ellipse" => Region::Ellipse(tool_api::Ellipse {
            center,
            radius_x: half_w,
            radius_y: half_h,
            angle_deg: angle,
        }),
        "Ring" => {
            let outer = half_w.max(half_h).max(2.0);
            Region::Ring {
                center,
                inner_radius: outer / 2.0,
                outer_radius: outer,
            }
        }
        _ => Region::Rect(tool_api::Rect {
            center,
            width: half_w * 2.0,
            height: half_h * 2.0,
            angle_deg: angle,
        }),
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn empty_settings_read_as_the_cameras_own() {
        assert_eq!(
            settings_summary(&BTreeMap::new()),
            "none set (the camera's own)"
        );
    }

    #[test]
    fn settings_read_as_name_value_pairs() {
        let settings = BTreeMap::from([
            ("gain".to_owned(), ParamValue::Number(2.5)),
            ("gray".to_owned(), ParamValue::Bool(true)),
        ]);
        assert_eq!(settings_summary(&settings), "gain = 2.5, gray = true");
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    /// Every built-in tool, added with its defaults and selected, shows a Properties pane that
    /// names the tool and its category and passes the accessibility check of the test harness
    /// (every control has a name). This is the part of "tried by hand in the studio" that a test
    /// can do: it reads the parameters, not how they feel.
    #[test]
    fn every_tool_shows_a_properties_pane_with_named_controls()
    -> Result<(), Box<dyn std::error::Error>> {
        let tools = crate::builtin_tools();
        let descriptors: Vec<tool_api::Descriptor> = tools.descriptors().cloned().collect();
        assert!(descriptors.len() > 30, "{} tools", descriptors.len());
        let mut failures = Vec::new();
        for descriptor in descriptors {
            let mut project = Project::new(tools.clone());
            let id = project.add_tool(&descriptor.id)?;
            let timings = crate::Timings::default();
            let mut breakpoints = std::collections::BTreeSet::new();
            let devices = crate::devices_pane::DevicesEditor::default();
            let name = descriptor.name.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut harness = Harness::builder()
                    .with_size(egui::Vec2::new(420.0, 900.0))
                    .build_ui(|ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            show(
                                ui,
                                &mut project,
                                Some(id),
                                &timings,
                                &mut breakpoints,
                                &devices,
                                None,
                            );
                        });
                    });
                harness.run();
                assert!(harness.get_all_by_label(&name).next().is_some());
            }));
            if result.is_err() {
                failures.push(descriptor.id);
            }
        }
        assert!(
            failures.is_empty(),
            "no usable Properties pane for {failures:?}"
        );
        Ok(())
    }
}

#[cfg(test)]
mod training_tests {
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
        assert!(train_segment_from_library(&library).is_err_and(|e| e.contains("no picture")));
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
        let (text, result) = train_segment_from_library(&library)?;
        assert!(result.contains("Too few"), "{result}");
        assert!(edge_segment::Model::from_text(&text).is_ok());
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
        let (font, result) = learn_font_from_library(&library, false, 128)?;
        assert!(result.contains("reads back right"), "{result}");
        assert!(font.contains("\"I\"") && font.contains("\"O\""), "{font}");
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
                .is_err_and(|e| e.contains("3 characters"))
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
        let (text, result) =
            train_from_library(&library, &["plain".to_owned(), "barred".to_owned()])?;
        // Two pictures a class are too few to hold any out, and the message says so.
        assert!(result.contains("Too few pictures"), "{result}");
        let model = edge_classify::Model::from_text(&text)?;
        assert_eq!(model.classes.len(), 2);
        assert!(model.classes.iter().all(|class| class.lineage.len() == 2));
        // One class is not enough.
        assert!(train_from_library(&library, &["plain".to_owned()]).is_err());
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }
}
