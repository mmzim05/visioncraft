//! The Devices pane: the cameras and protocol links of the connected runtime, edited from the
//! forms the drivers describe.
//!
//! A runtime holds its own devices, so what is edited here is a draft of the runtime's
//! configuration. Apply sends it; the runtime saves it and runs its program again with it.

use devices::{CameraConfig, DevicesConfig, ProtocolConfig};
use driver_api::{DriverDescriptor, Mapping};
use eframe::egui::{self, Ui};
use runtime_client::{DeviceState, DevicesAnswer};
use tool_api::{ParamSpec, Params, PortType};

/// What the user asked for in a frame.
pub enum Action {
    /// Send this configuration to the runtime.
    Apply(DevicesConfig),
    /// Read the runtime's devices again, dropping the draft.
    Refresh,
}

/// The draft and what the runtime said.
#[derive(Default)]
pub struct DevicesEditor {
    drivers: Vec<DriverDescriptor>,
    draft: DevicesConfig,
    answer: Option<DevicesAnswer>,
    new_camera: String,
    /// Index into the camera drivers.
    new_camera_driver: usize,
    /// Index into the protocol drivers.
    new_protocol_driver: usize,
}

/// The parameters of a driver's form with their defaults filled in.
fn resolved(params: &Params, specs: &[ParamSpec]) -> Params {
    params.resolve(specs).unwrap_or_else(|_| params.clone())
}

/// A form for `specs`, editing `params`. Returns whether anything changed.
fn form(ui: &mut Ui, id: &str, specs: &[ParamSpec], params: &mut Params) -> bool {
    let mut changed = false;
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        for spec in specs {
            let label = ui.label(&spec.label).id;
            let current = params
                .get(&spec.name)
                .cloned()
                .unwrap_or_else(|| spec.default.clone());
            if let Some(edited) = crate::properties::edit_param(ui, spec, &current, label) {
                params.insert(&spec.name, edited);
                changed = true;
            }
            ui.end_row();
        }
    });
    changed
}

fn status_line(ui: &mut Ui, state: Option<&DeviceState>) {
    match state {
        Some(DeviceState {
            connected: true, ..
        }) => {
            ui.colored_label(egui::Color32::from_rgb(0x4c, 0xd9, 0x64), "connected");
        }
        Some(DeviceState {
            connected: false,
            reason,
        }) => {
            ui.colored_label(
                egui::Color32::from_rgb(0xff, 0x5a, 0x5a),
                format!(
                    "not working: {}",
                    reason.as_deref().unwrap_or("unknown reason")
                ),
            );
        }
        None => {
            ui.weak("not applied yet");
        }
    }
}

impl DevicesEditor {
    /// Takes what the runtime said and drops the draft.
    pub fn load(&mut self, answer: DevicesAnswer, drivers: Vec<DriverDescriptor>) {
        self.draft = answer.config.clone();
        self.answer = Some(answer);
        self.drivers = drivers;
    }

    /// Whether the runtime's devices were read.
    #[must_use]
    pub const fn is_loaded(&self) -> bool {
        self.answer.is_some()
    }

    /// The configuration being edited.
    #[must_use]
    pub const fn draft(&self) -> &DevicesConfig {
        &self.draft
    }

    /// The settings a program may change on the camera `name`, as the driver of that camera in
    /// the draft describes them. `None` when the devices were not read from a runtime; empty
    /// when the runtime has no such camera or its driver has no settings.
    #[must_use]
    pub fn camera_settings(&self, name: &str) -> Option<Vec<ParamSpec>> {
        self.answer.as_ref()?;
        Some(
            self.draft
                .cameras
                .get(name)
                .and_then(|camera| self.descriptor(&camera.driver, camera.version))
                .map(|driver| driver.settings.clone())
                .unwrap_or_default(),
        )
    }

    /// Whether the draft differs from what the runtime has.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.answer
            .as_ref()
            .is_some_and(|answer| answer.config != self.draft)
    }

    fn descriptor(&self, id: &str, version: u32) -> Option<&DriverDescriptor> {
        self.drivers
            .iter()
            .find(|driver| driver.id == id && driver.version == version)
    }

    /// The drivers that are cameras (no address fields) or protocols (with address fields).
    fn drivers_of(&self, protocol: bool) -> Vec<&DriverDescriptor> {
        self.drivers
            .iter()
            .filter(|driver| driver.addresses.is_empty() != protocol)
            .collect()
    }

    /// Draws the pane. `tags` are the program's tags the mappings may name.
    pub fn show(&mut self, ui: &mut Ui, tags: &[(String, PortType)], busy: bool) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            let changed = self.changed();
            if ui
                .add_enabled(changed && !busy, egui::Button::new("Apply to the runtime"))
                .clicked()
            {
                action = Some(Action::Apply(self.draft.clone()));
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Read again"))
                .on_hover_text("Throws away the changes that are not applied.")
                .clicked()
            {
                action = Some(Action::Refresh);
            }
            if changed {
                ui.weak("Not applied yet.");
            }
        });
        if let Some(answer) = &self.answer {
            for problem in &answer.link_problems {
                ui.colored_label(egui::Color32::from_rgb(0xe0, 0xc0, 0x60), problem);
            }
        }
        ui.separator();
        self.show_cameras(ui);
        ui.separator();
        self.show_protocols(ui, tags);
        action
    }

    fn show_cameras(&mut self, ui: &mut Ui) {
        ui.heading("Cameras");
        let mut remove = None;
        let names: Vec<String> = self.draft.cameras.keys().cloned().collect();
        for name in names {
            let status = self
                .answer
                .as_ref()
                .and_then(|answer| answer.camera_status.get(&name))
                .cloned();
            let Some(camera) = self.draft.cameras.get(&name).cloned() else {
                continue;
            };
            let descriptor = self.descriptor(&camera.driver, camera.version).cloned();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(&name);
                    ui.weak(
                        descriptor
                            .as_ref()
                            .map_or(camera.driver.as_str(), |d| d.name.as_str()),
                    );
                    status_line(ui, status.as_ref());
                    if ui.button("Remove").clicked() {
                        remove = Some(name.clone());
                    }
                });
                match &descriptor {
                    Some(descriptor) => {
                        let mut config = resolved(&camera.config, &descriptor.config);
                        if form(
                            ui,
                            &format!("camera-{name}"),
                            &descriptor.config,
                            &mut config,
                        ) && let Some(found) = self.draft.cameras.get_mut(&name)
                        {
                            found.config = config;
                        }
                    }
                    None => {
                        ui.weak("This driver is not installed on the runtime.");
                    }
                }
            });
        }
        if let Some(name) = remove {
            self.draft.cameras.remove(&name);
        }
        let cameras = self.drivers_of(false);
        if cameras.is_empty() {
            ui.weak("The runtime has no camera driver installed.");
            return;
        }
        let picked = self.new_camera_driver.min(cameras.len() - 1);
        let picked_driver = cameras[picked].clone();
        let choices: Vec<String> = cameras.iter().map(|driver| driver.name.clone()).collect();
        ui.horizontal(|ui| {
            let name = ui.label("Camera name").id;
            ui.add(egui::TextEdit::singleline(&mut self.new_camera).desired_width(120.0))
                .labelled_by(name);
            let label = ui.label("Driver").id;
            let combo = egui::ComboBox::from_id_salt("new-camera-driver")
                .selected_text(&choices[picked])
                .show_ui(ui, |ui| {
                    for (index, choice) in choices.iter().enumerate() {
                        ui.selectable_value(&mut self.new_camera_driver, index, choice);
                    }
                });
            combo.response.labelled_by(label);
            let name = self.new_camera.trim().to_owned();
            let free = !name.is_empty() && !self.draft.cameras.contains_key(&name);
            if ui
                .add_enabled(free, egui::Button::new("Add camera"))
                .clicked()
            {
                self.draft.cameras.insert(
                    name,
                    CameraConfig {
                        driver: picked_driver.id.clone(),
                        version: picked_driver.version,
                        config: resolved(&Params::new(), &picked_driver.config),
                    },
                );
                self.new_camera.clear();
            }
        });
    }

    fn show_protocols(&mut self, ui: &mut Ui, tags: &[(String, PortType)]) {
        ui.heading("Protocols");
        let mut remove = None;
        for index in 0..self.draft.protocols.len() {
            let link = self.draft.protocols[index].clone();
            let status = self
                .answer
                .as_ref()
                .and_then(|answer| answer.link_status.get(index))
                .cloned();
            let descriptor = self.descriptor(&link.driver, link.version).cloned();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(
                        descriptor
                            .as_ref()
                            .map_or(link.driver.as_str(), |d| d.name.as_str()),
                    );
                    status_line(ui, status.as_ref());
                    if ui.button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                let Some(descriptor) = &descriptor else {
                    ui.weak("This driver is not installed on the runtime.");
                    return;
                };
                let mut config = resolved(&link.config, &descriptor.config);
                if form(
                    ui,
                    &format!("link-{index}"),
                    &descriptor.config,
                    &mut config,
                ) {
                    self.draft.protocols[index].config = config;
                }
                ui.label("Tags shared through this link");
                self.show_mappings(ui, index, descriptor, tags);
            });
        }
        if let Some(index) = remove {
            self.draft.protocols.remove(index);
        }
        let protocols = self.drivers_of(true);
        if protocols.is_empty() {
            ui.weak("The runtime has no protocol driver installed.");
            return;
        }
        let picked = self.new_protocol_driver.min(protocols.len() - 1);
        let picked_driver = protocols[picked].clone();
        let choices: Vec<String> = protocols.iter().map(|driver| driver.name.clone()).collect();
        ui.horizontal(|ui| {
            let label = ui.label("Protocol").id;
            let combo = egui::ComboBox::from_id_salt("new-protocol-driver")
                .selected_text(&choices[picked])
                .show_ui(ui, |ui| {
                    for (index, choice) in choices.iter().enumerate() {
                        ui.selectable_value(&mut self.new_protocol_driver, index, choice);
                    }
                });
            combo.response.labelled_by(label);
            if ui.button("Add protocol").clicked() {
                self.draft.protocols.push(ProtocolConfig {
                    driver: picked_driver.id.clone(),
                    version: picked_driver.version,
                    config: resolved(&Params::new(), &picked_driver.config),
                    mappings: Vec::new(),
                });
            }
        });
    }

    fn show_mappings(
        &mut self,
        ui: &mut Ui,
        link: usize,
        descriptor: &DriverDescriptor,
        tags: &[(String, PortType)],
    ) {
        let mut remove = None;
        for row in 0..self.draft.protocols[link].mappings.len() {
            let mapping = self.draft.protocols[link].mappings[row].clone();
            ui.horizontal(|ui| {
                let mut tag = mapping.tag.clone();
                let combo = egui::ComboBox::from_id_salt(("mapping-tag", link, row))
                    .selected_text(if tag.is_empty() {
                        "(choose a tag)"
                    } else {
                        tag.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for (path, port_type) in tags {
                            ui.selectable_value(
                                &mut tag,
                                path.clone(),
                                format!("{path}  ({port_type})"),
                            );
                        }
                    });
                combo.response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::ComboBox,
                        true,
                        format!("Tag of mapping {}", row + 1),
                    )
                });
                let mut address = resolved(&mapping.address, &descriptor.addresses);
                let moved = form(
                    ui,
                    &format!("mapping-{link}-{row}"),
                    &descriptor.addresses,
                    &mut address,
                );
                let mut writable = mapping.writable;
                let flag = ui.checkbox(&mut writable, "writable");
                flag.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        true,
                        writable,
                        format!("Mapping {} is writable", row + 1),
                    )
                });
                if tag != mapping.tag || moved || writable != mapping.writable {
                    self.draft.protocols[link].mappings[row] = Mapping {
                        tag,
                        address,
                        writable,
                    };
                }
                if ui.button("Remove").clicked() {
                    remove = Some(row);
                }
            });
        }
        if let Some(row) = remove {
            self.draft.protocols[link].mappings.remove(row);
        }
        if ui.button("Add a tag").clicked() {
            self.draft.protocols[link].mappings.push(Mapping {
                tag: String::new(),
                address: resolved(&Params::new(), &descriptor.addresses),
                writable: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(camera: &str) -> DevicesAnswer {
        let file = driver_file_camera::driver().descriptor().clone();
        let mut config = DevicesConfig::default();
        config.cameras.insert(
            camera.to_owned(),
            CameraConfig {
                driver: file.id,
                version: file.version,
                config: Params::new(),
            },
        );
        DevicesAnswer {
            config,
            camera_status: std::collections::BTreeMap::new(),
            link_status: Vec::new(),
            link_problems: Vec::new(),
        }
    }

    #[test]
    fn a_camera_has_the_settings_of_the_driver_the_runtime_uses_for_it() {
        let mut editor = DevicesEditor::default();
        assert_eq!(editor.camera_settings("cam"), None, "no runtime read yet");
        let file = driver_file_camera::driver().descriptor().clone();
        editor.load(answer("cam"), vec![file.clone()]);
        assert_eq!(editor.camera_settings("cam"), Some(file.settings));
        assert_eq!(
            editor.camera_settings("other"),
            Some(Vec::new()),
            "the runtime has no camera of that name"
        );
    }
}
