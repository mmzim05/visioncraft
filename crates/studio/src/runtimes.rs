//! The Runtimes pane: the runtimes this studio knows, trusting one by its certificate's
//! fingerprint, signing in, deploying the program and controlling the state.
//!
//! Every call to a runtime runs on its own thread so the window never waits for the network; the
//! outcome comes back through a channel the pane polls each frame. Passwords are never saved.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use runtime_client::{
    AccountsAnswer, Client, ClientError, CrashReport, DevicesAnswer, ScanAnswer, Status, TagEntry,
    fetch_fingerprint,
};
use serde::{Deserialize, Serialize};
use visioncore::Job;

/// A runtime the studio knows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownRuntime {
    /// The name the user gave it.
    pub name: String,
    /// `host:port`.
    pub address: String,
    /// The fingerprint the user confirmed. Without it the studio does not talk to the runtime.
    pub fingerprint: Option<String>,
}

/// The result of a call that ran on another thread.
enum Outcome {
    Fingerprint(String),
    SignedIn(Arc<Client>, Probe),
    Status(Probe),
    Deployed(String, Probe),
    Acknowledged(usize, Probe),
    Accounts(AccountsAnswer),
    Packages(runtime_client::Packages),
    RolledBack(String, Probe, runtime_client::Packages),
    AccountsChanged(String, AccountsAnswer),
    Scanned(ScanAnswer, Box<Option<RemoteFrame>>),
    Devices(DevicesAnswer, Vec<driver_api::DriverDescriptor>),
    DevicesApplied(DevicesAnswer, Vec<driver_api::DriverDescriptor>),
    Upgraded,
    Failed(String),
}

/// What a scan on a runtime left: its image with the overlay, and the tag values.
pub struct RemoteFrame {
    /// The scan that made the image.
    pub scan: u64,
    /// Width and height.
    pub size: [usize; 2],
    /// 8-bit RGB.
    pub rgb: Vec<u8>,
    /// What the tools drew over it.
    pub overlay: Vec<tool_api::OverlayItem>,
    /// The tag values as of the end of the scan.
    pub tags: Vec<TagEntry>,
    /// How each node did.
    pub scan_answer: ScanAnswer,
}

/// What the studio asks a runtime for after each change.
struct Probe {
    status: Status,
    /// The devices, when the role may see them: what the review before a deploy needs.
    devices: Option<DevicesAnswer>,
    /// The crash reports nobody has acknowledged.
    crashes: Vec<CrashReport>,
}

fn probe(client: &Client) -> Result<Probe, ClientError> {
    Ok(Probe {
        status: client.status()?,
        devices: client.devices().ok(),
        crashes: client.crashes().unwrap_or_default(),
    })
}

/// Fetches what a scan left: the image, its overlay and the tags. Anything the role may not see
/// is left out; the scan itself already ran.
fn fetch_frame(client: &Client, scan_answer: &ScanAnswer) -> Option<RemoteFrame> {
    let (scan, png) = client.last_image().ok()?;
    let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()?;
    let rgb = decoded.to_rgb8();
    let overlay = client
        .last_overlay()
        .map(|(_, overlay)| overlay)
        .unwrap_or_default();
    Some(RemoteFrame {
        scan,
        size: [rgb.width() as usize, rgb.height() as usize],
        rgb: rgb.into_raw(),
        overlay,
        tags: client.tag_list().unwrap_or_default(),
        scan_answer: scan_answer.clone(),
    })
}

struct Task {
    what: &'static str,
    done: Receiver<Outcome>,
}

/// The pane's state.
#[derive(Default)]
pub struct Runtimes {
    known: Vec<KnownRuntime>,
    file: Option<PathBuf>,
    selected: Option<usize>,
    new_name: String,
    new_address: String,
    seen: Option<String>,
    user: String,
    password: String,
    connected: Option<(usize, Arc<Client>, Status)>,
    deploy_while_activated: bool,
    devices: crate::devices_pane::DevicesEditor,
    devices_failed: bool,
    /// The runtime's devices as of the last status check, for the review before a deploy. `None`
    /// when the role may not see them.
    checked_devices: Option<DevicesAnswer>,
    /// The crash reports the runtime has not had acknowledged.
    crashes: Vec<CrashReport>,
    accounts: crate::accounts_pane::AccountsEditor,
    accounts_failed: bool,
    /// The packages the runtime keeps, read when "Earlier programs" is opened.
    packages: Option<runtime_client::Packages>,
    packages_failed: bool,
    deploy_despite_warnings: bool,
    /// The new runtime program the Upgrade button sends.
    upgrade_file: String,
    task: Option<Task>,
    messages: Vec<String>,
    frame: Option<RemoteFrame>,
    /// A search of the local network that is running.
    searching: Option<std::sync::mpsc::Receiver<Result<Vec<discovery::Found>, String>>>,
    /// What the last search found.
    found: Vec<discovery::Found>,
}

impl Runtimes {
    /// The pane with the runtimes saved in `file`, which is also where changes are saved.
    #[must_use]
    pub fn load(file: PathBuf) -> Self {
        let known = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            known,
            file: Some(file),
            ..Self::default()
        }
    }

    /// The runtimes the studio knows.
    #[must_use]
    pub fn known(&self) -> &[KnownRuntime] {
        &self.known
    }

    /// How many crash reports the connected runtime has not had acknowledged.
    #[must_use]
    pub const fn crash_count(&self) -> usize {
        self.crashes.len()
    }

    /// What the last connection reported, if one is open.
    #[must_use]
    pub fn status(&self) -> Option<&Status> {
        self.connected.as_ref().map(|(_, _, status)| status)
    }

    /// The fingerprint a runtime showed that the user has not confirmed yet.
    #[must_use]
    pub fn seen(&self) -> Option<&str> {
        self.seen.as_deref()
    }

    /// Takes the image, overlay and tags of the last scan on a runtime, once.
    pub fn take_frame(&mut self) -> Option<RemoteFrame> {
        self.frame.take()
    }

    /// Takes the lines for the log.
    pub fn take_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }

    fn save(&mut self) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let result = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                serde_json::to_string_pretty(&self.known)
                    .map_err(std::io::Error::other)
                    .and_then(|text| std::fs::write(&file, text))
            });
        if let Err(error) = result {
            self.messages.push(format!(
                "Cannot save the runtimes to {}: {error}",
                file.display()
            ));
        }
    }

    /// Adds a runtime. It is not trusted until the user confirms its fingerprint.
    pub fn add(&mut self, name: &str, address: &str) {
        let (name, address) = (name.trim(), address.trim());
        if name.is_empty() || address.is_empty() {
            self.messages
                .push("A runtime needs a name and an address (host:port).".to_owned());
            return;
        }
        self.known.push(KnownRuntime {
            name: name.to_owned(),
            address: address.to_owned(),
            fingerprint: None,
        });
        self.selected = Some(self.known.len() - 1);
        self.save();
    }

    /// Looks for runtimes on the local network for a few seconds, in the background.
    pub fn search_network(&mut self, wait: std::time::Duration) {
        if self.searching.is_some() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(discovery::browse(wait).map_err(|error| error.to_string()));
        });
        self.searching = Some(receive);
    }

    /// What the last search of the network found.
    #[must_use]
    pub fn found_on_network(&self) -> &[discovery::Found] {
        &self.found
    }

    /// Whether a search of the network is still running.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        self.searching.is_some()
    }

    /// Takes in the answer of a search of the network when it is ready. The pane does this on
    /// every frame.
    pub fn poll_search(&mut self) {
        let Some(receive) = &self.searching else {
            return;
        };
        match receive.try_recv() {
            Ok(Ok(found)) => {
                self.found = found;
                self.searching = None;
            }
            Ok(Err(message)) => {
                self.messages.push(message);
                self.searching = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.searching = None,
        }
    }

    fn select(&mut self, index: usize) {
        if self.selected != Some(index) {
            self.selected = Some(index);
            self.seen = None;
            self.connected = None;
            self.devices = crate::devices_pane::DevicesEditor::default();
            self.devices_failed = false;
            self.password.clear();
        }
    }

    fn spawn(
        &mut self,
        ctx: &egui::Context,
        what: &'static str,
        work: impl FnOnce() -> Result<Outcome, ClientError> + Send + 'static,
    ) {
        let (send, done) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = work().unwrap_or_else(|error| Outcome::Failed(error.to_string()));
            // The pane may be gone by the time the call ends, and nobody then waits for the answer.
            let _ = send.send(outcome);
            ctx.request_repaint();
        });
        self.task = Some(Task { what, done });
    }

    /// Whether a call is still running.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// Applies the outcome of a finished call.
    fn poll(&mut self) {
        let Some(task) = &self.task else { return };
        let Ok(outcome) = task.done.try_recv() else {
            return;
        };
        let what = task.what;
        self.task = None;
        let name = self
            .selected
            .and_then(|index| self.known.get(index))
            .map_or_else(String::new, |runtime| runtime.name.clone());
        match outcome {
            Outcome::Fingerprint(fingerprint) => self.seen = Some(fingerprint),
            Outcome::SignedIn(
                client,
                Probe {
                    status,
                    devices,
                    crashes,
                },
            ) => {
                self.password.clear();
                self.packages = None;
                self.packages_failed = false;
                self.checked_devices = devices;
                self.crashes = crashes;
                self.messages.push(format!("Signed in to {name}."));
                if let Some(index) = self.selected {
                    self.connected = Some((index, client, status));
                }
            }
            Outcome::Status(Probe {
                status,
                devices,
                crashes,
            }) => {
                self.checked_devices = devices;
                self.crashes = crashes;
                if let Some((_, _, current)) = &mut self.connected {
                    *current = status;
                }
            }
            Outcome::Acknowledged(
                count,
                Probe {
                    status,
                    devices,
                    crashes,
                },
            ) => {
                self.checked_devices = devices;
                self.crashes = crashes;
                self.messages
                    .push(format!("{name}: {count} crash report(s) acknowledged."));
                if let Some((_, _, current)) = &mut self.connected {
                    *current = status;
                }
            }
            Outcome::Deployed(
                id,
                Probe {
                    status,
                    devices,
                    crashes,
                },
            ) => {
                self.checked_devices = devices;
                self.crashes = crashes;
                self.packages = None;
                self.messages.push(format!(
                    "Deployed to {name}: package {}.",
                    &id[..id.len().min(12)]
                ));
                if let Some((_, _, current)) = &mut self.connected {
                    *current = status;
                }
            }
            Outcome::Scanned(scan, frame) => {
                self.frame = *frame;
                let mut line = format!(
                    "{name}: scan {}: {:.1} ms, {} node(s) failed",
                    scan.number, scan.duration_ms, scan.failed_nodes
                );
                if let Some((node, message)) = scan.first_failure {
                    line.push_str(&format!(" ({node}: {message})"));
                }
                self.messages.push(line);
            }
            Outcome::Devices(answer, drivers) => {
                self.checked_devices = Some(answer.clone());
                self.devices.load(answer, drivers);
            }
            Outcome::DevicesApplied(answer, drivers) => {
                self.messages.push(format!("Devices applied to {name}."));
                self.checked_devices = Some(answer.clone());
                self.devices.load(answer, drivers);
            }
            Outcome::Packages(packages) => self.packages = Some(packages),
            Outcome::RolledBack(
                id,
                Probe {
                    status,
                    devices,
                    crashes,
                },
                packages,
            ) => {
                self.checked_devices = devices;
                self.crashes = crashes;
                self.packages = Some(packages);
                self.messages.push(format!(
                    "{name}: rolled back to package {}.",
                    &id[..id.len().min(12)]
                ));
                if let Some((_, _, current)) = &mut self.connected {
                    *current = status;
                }
            }
            Outcome::Accounts(answer) => self.accounts.load(answer),
            Outcome::AccountsChanged(message, answer) => {
                self.messages.push(format!("{name}: {message}."));
                self.accounts.load(answer);
            }
            Outcome::Upgraded => {
                self.connected = None;
                self.messages.push(format!(
                    "{name}: the runtime replaced its program and stopped. Start it again (the \
                     service manager does this for a service), then sign in."
                ));
            }
            Outcome::Failed(error) => {
                if what.starts_with("Reading the devices") {
                    self.devices_failed = true;
                }
                if what.starts_with("Reading the accounts") {
                    self.accounts_failed = true;
                }
                if what.starts_with("Reading the packages") {
                    self.packages_failed = true;
                }
                self.messages.push(format!("{what} failed: {error}"));
            }
        }
    }

    /// Draws the Devices pane for the runtime the Runtimes pane is signed in to. `tags` are the
    /// program's tags that a protocol mapping may name.
    pub fn show_devices(&mut self, ui: &mut egui::Ui, tags: &[(String, tool_api::PortType)]) {
        self.poll();
        let ctx = ui.ctx().clone();
        let Some((_, client, _)) = self.connected.clone() else {
            ui.weak("Sign in to a runtime in the Runtimes tab to see and change its devices.");
            return;
        };
        if !self.devices.is_loaded() {
            if self.devices_failed {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "The devices could not be read: see the log.",
                );
                if ui.button("Try again").clicked() {
                    self.devices_failed = false;
                }
            } else if self.task.is_none() {
                self.load_devices(&ctx, &client);
            }
            if let Some(task) = &self.task {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("{}...", task.what));
                });
            }
            return;
        }
        let busy = self.task.is_some();
        let action = self.devices.show(ui, tags, busy);
        match action {
            Some(crate::devices_pane::Action::Apply(config)) => {
                self.spawn(&ctx, "Applying the devices", move || {
                    client.set_devices(&config)?;
                    Ok(Outcome::DevicesApplied(
                        client.devices()?,
                        client.drivers()?,
                    ))
                });
            }
            Some(crate::devices_pane::Action::Refresh) => self.load_devices(&ctx, &client),
            None => {}
        }
        if let Some(task) = &self.task {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{}...", task.what));
            });
        }
    }

    fn load_devices(&mut self, ctx: &egui::Context, client: &Arc<Client>) {
        let client = Arc::clone(client);
        self.spawn(ctx, "Reading the devices", move || {
            Ok(Outcome::Devices(client.devices()?, client.drivers()?))
        });
    }

    /// The devices being edited.
    #[must_use]
    pub const fn devices(&self) -> &crate::devices_pane::DevicesEditor {
        &self.devices
    }

    /// Draws the pane. `job` is what Deploy sends.
    pub fn show(&mut self, ui: &mut egui::Ui, job: &Job) {
        self.poll();
        self.poll_search();
        let ctx = ui.ctx().clone();
        let idle = self.task.is_none();
        ui.horizontal(|ui| {
            let name = ui.label("Name").id;
            ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(120.0))
                .labelled_by(name);
            let address = ui.label("Address").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.new_address)
                    .hint_text("host:port")
                    .desired_width(160.0),
            )
            .labelled_by(address);
            if ui.button("Add runtime").clicked() {
                let (name, address) = (self.new_name.clone(), self.new_address.clone());
                self.add(&name, &address);
                self.new_name.clear();
                self.new_address.clear();
            }
        });
        ui.horizontal(|ui| {
            let searching = self.searching.is_some();
            if ui
                .add_enabled(!searching, egui::Button::new("Find on the network"))
                .clicked()
            {
                self.search_network(std::time::Duration::from_secs(3));
            }
            if searching {
                ui.spinner();
                ui.weak("Looking...");
            }
        });
        let mut to_add = None;
        for runtime in &self.found {
            let Some(url) = runtime.url() else { continue };
            let address = url.trim_start_matches("https://").to_owned();
            if self.known.iter().any(|known| known.address == address) {
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(format!("{} at {address}", runtime.name));
                if ui.button(format!("Add {}", runtime.name)).clicked() {
                    to_add = Some((runtime.name.clone(), address.clone()));
                }
            });
        }
        if let Some((name, address)) = to_add {
            self.add(&name, &address);
        }
        ui.separator();
        let mut clicked = None;
        for (index, runtime) in self.known.iter().enumerate() {
            let trust = if runtime.fingerprint.is_some() {
                "trusted"
            } else {
                "not trusted yet"
            };
            let text = format!("{}  {}  ({trust})", runtime.name, runtime.address);
            if ui
                .selectable_label(self.selected == Some(index), text)
                .clicked()
            {
                clicked = Some(index);
            }
        }
        if let Some(index) = clicked {
            self.select(index);
        }
        let Some(index) = self.selected.filter(|index| *index < self.known.len()) else {
            if self.known.is_empty() {
                ui.weak("No runtime yet. Add one with its address.");
            }
            return;
        };
        ui.separator();
        let runtime = self.known[index].clone();
        match &runtime.fingerprint {
            None => self.show_trust(ui, &ctx, index, &runtime, idle),
            Some(pin) => self.show_connection(ui, &ctx, index, &runtime, pin, job, idle),
        }
        if ui
            .add_enabled(idle, egui::Button::new("Remove this runtime"))
            .clicked()
        {
            self.known.remove(index);
            self.selected = None;
            self.connected = None;
            self.devices = crate::devices_pane::DevicesEditor::default();
            self.save();
        }
        if let Some(task) = &self.task {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{}...", task.what));
            });
        }
    }

    fn show_trust(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        index: usize,
        runtime: &KnownRuntime,
        idle: bool,
    ) {
        ui.label(
            "This runtime makes its own certificate. Fetch its fingerprint and compare it with the \
             one the runtime printed when it started. Trust it only when they are the same.",
        );
        if ui
            .add_enabled(idle, egui::Button::new("Fetch fingerprint"))
            .clicked()
        {
            let address = runtime.address.clone();
            self.spawn(ctx, "Fetching the fingerprint", move || {
                fetch_fingerprint(&address).map(Outcome::Fingerprint)
            });
        }
        if let Some(seen) = self.seen.clone() {
            ui.monospace(&seen);
            if ui.button("Trust this fingerprint").clicked() {
                self.known[index].fingerprint = Some(seen);
                self.seen = None;
                self.save();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_connection(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        index: usize,
        runtime: &KnownRuntime,
        pin: &str,
        job: &Job,
        idle: bool,
    ) {
        let connected = self
            .connected
            .as_ref()
            .filter(|(connected, _, _)| *connected == index)
            .map(|(_, client, status)| (Arc::clone(client), status.clone()));
        let Some((client, status)) = connected else {
            self.show_sign_in(ui, ctx, runtime, pin, idle);
            return;
        };
        ui.label(format!(
            "{}, program {}, GPU {}, version {}",
            status.state,
            status
                .program
                .as_deref()
                .map_or("none", |id| &id[..id.len().min(12)]),
            status.gpu,
            status.version
        ));
        if let Some(fault) = &status.fault {
            ui.colored_label(egui::Color32::LIGHT_RED, format!("Fault: {fault}"));
        }
        self.show_crashes(ui, ctx, &client, idle);
        egui::CollapsingHeader::new("Earlier programs")
            .id_salt("packages")
            .show(ui, |ui| self.show_packages(ui, ctx, &client, idle));
        egui::CollapsingHeader::new("Accounts")
            .id_salt("accounts")
            .show(ui, |ui| self.show_accounts(ui, ctx, &client));
        let activated = status.state == "activated";
        // Another version is a hard stop, not a warning: deploy and scans wait until the studio
        // and the runtime are the same version.
        let same_version = status.version == env!("CARGO_PKG_VERSION");
        if !same_version {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!(
                    "The runtime is version {} and this studio is version {}. Deploying and \
                     scanning are blocked until both have the same version.",
                    status.version,
                    env!("CARGO_PKG_VERSION")
                ),
            );
        }
        if activated {
            ui.checkbox(
                &mut self.deploy_while_activated,
                "I know the runtime is activated: deploy anyway",
            );
        }
        // The review: things that will not work on this runtime. They are shown, and the user
        // confirms; they never stop a deploy by themselves.
        let warnings = studio_core::review::review(
            job,
            env!("CARGO_PKG_VERSION"),
            &status,
            self.checked_devices.as_ref(),
        );
        if !warnings.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(0xe0, 0xc0, 0x60),
                "Check before deploying:",
            );
            for warning in &warnings {
                ui.colored_label(egui::Color32::from_rgb(0xe0, 0xc0, 0x60), warning);
            }
            ui.checkbox(
                &mut self.deploy_despite_warnings,
                "Deploy despite these warnings",
            );
        }
        egui::CollapsingHeader::new("Upgrade the runtime program")
            .id_salt("upgrade")
            .show(ui, |ui| {
                ui.weak(
                    "Sends a new visioncraft-runtime file. The runtime must be deactivated; it \
                     replaces its program and stops.",
                );
                let label = ui.label("New runtime program file");
                ui.text_edit_singleline(&mut self.upgrade_file)
                    .labelled_by(label.id);
                if ui
                    .add_enabled(
                        idle && !activated && !self.upgrade_file.trim().is_empty(),
                        egui::Button::new("Upgrade runtime"),
                    )
                    .clicked()
                {
                    let (client, file) = (Arc::clone(&client), self.upgrade_file.trim().to_owned());
                    self.spawn(ctx, "Upgrading the runtime", move || {
                        let program = std::fs::read(&file)
                            .map_err(|error| ClientError::Answer(format!("{file}: {error}")))?;
                        client.upgrade(&program)?;
                        Ok(Outcome::Upgraded)
                    });
                }
            });
        ui.horizontal(|ui| {
            let may_deploy = idle
                && same_version
                && (!activated || self.deploy_while_activated)
                && (warnings.is_empty() || self.deploy_despite_warnings);
            if ui
                .add_enabled(may_deploy, egui::Button::new("Deploy program"))
                .clicked()
            {
                let (client, job, confirm) = (
                    Arc::clone(&client),
                    job.clone(),
                    self.deploy_while_activated,
                );
                self.spawn(ctx, "Deploying", move || {
                    // Compiling the kernels happens here, in the studio, never on the runtime.
                    let (manifest, objects) = crate::deploy::package(&job)
                        .map_err(|error| ClientError::Answer(error.to_string()))?;
                    let id = client.deploy(&manifest, &objects, confirm)?;
                    Ok(Outcome::Deployed(id, probe(&client)?))
                });
            }
            let toggle = if activated { "Deactivate" } else { "Activate" };
            if ui.add_enabled(idle, egui::Button::new(toggle)).clicked() {
                let client = Arc::clone(&client);
                self.spawn(ctx, "Changing the state", move || {
                    client.set_state(!activated)?;
                    Ok(Outcome::Status(probe(&client)?))
                });
            }
            if ui
                .add_enabled(idle && same_version, egui::Button::new("Scan now"))
                .clicked()
            {
                let client = Arc::clone(&client);
                self.spawn(ctx, "Running a scan", move || {
                    let scan = client.scan()?;
                    let frame = fetch_frame(&client, &scan);
                    Ok(Outcome::Scanned(scan, Box::new(frame)))
                });
            }
            if ui.add_enabled(idle, egui::Button::new("Refresh")).clicked() {
                let client = Arc::clone(&client);
                self.spawn(ctx, "Refreshing", move || {
                    Ok(Outcome::Status(probe(&client)?))
                });
            }
        });
    }

    /// The programs the runtime keeps, newest first, each with a button that makes it the active
    /// one again. Read when the section is opened.
    fn show_packages(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        client: &Arc<Client>,
        idle: bool,
    ) {
        let Some(packages) = self.packages.clone() else {
            if self.packages_failed {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "The packages could not be read: see the log.",
                );
                if ui.button("Try again").clicked() {
                    self.packages_failed = false;
                }
            } else if self.task.is_none() {
                let client = Arc::clone(client);
                self.spawn(ctx, "Reading the packages", move || {
                    Ok(Outcome::Packages(client.packages()?))
                });
            }
            return;
        };
        if packages.history.is_empty() {
            ui.label("The runtime keeps no program yet.");
        }
        for id in packages.history.iter().rev() {
            let short = &id[..id.len().min(12)];
            ui.horizontal(|ui| {
                if packages.active.as_deref() == Some(id.as_str()) {
                    ui.label(format!("{short} (active)"));
                } else {
                    ui.label(short);
                    if ui
                        .add_enabled(idle, egui::Button::new("Roll back"))
                        .on_hover_text("Make this program the active one again")
                        .clicked()
                    {
                        let (client, id) = (Arc::clone(client), id.clone());
                        self.spawn(ctx, "Rolling back", move || {
                            client.rollback(&id)?;
                            Ok(Outcome::RolledBack(id, probe(&client)?, client.packages()?))
                        });
                    }
                }
            });
        }
    }

    /// The accounts of the runtime: read when the section is opened, changed through the runtime.
    fn show_accounts(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, client: &Arc<Client>) {
        if !self.accounts.is_loaded() {
            if self.accounts_failed {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "The accounts could not be read: see the log. This role may not manage \
                     accounts.",
                );
                if ui.button("Try again").clicked() {
                    self.accounts_failed = false;
                }
            } else if self.task.is_none() {
                let client = Arc::clone(client);
                self.spawn(ctx, "Reading the accounts", move || {
                    Ok(Outcome::Accounts(client.accounts()?))
                });
            }
            return;
        }
        let busy = self.task.is_some();
        let client = Arc::clone(client);
        match self.accounts.show(ui, busy) {
            Some(crate::accounts_pane::Action::Add {
                name,
                password,
                role,
            }) => self.spawn(ctx, "Adding the account", move || {
                client.add_account(&name, &password, &role)?;
                Ok(Outcome::AccountsChanged(
                    format!("account {name} added"),
                    client.accounts()?,
                ))
            }),
            Some(crate::accounts_pane::Action::Remove(name)) => {
                self.spawn(ctx, "Removing the account", move || {
                    client.remove_account(&name)?;
                    Ok(Outcome::AccountsChanged(
                        format!("account {name} removed"),
                        client.accounts()?,
                    ))
                });
            }
            Some(crate::accounts_pane::Action::Reset { name, password }) => {
                self.spawn(ctx, "Resetting the password", move || {
                    client.reset_password(&name, &password)?;
                    Ok(Outcome::AccountsChanged(
                        format!("new password for {name}"),
                        client.accounts()?,
                    ))
                });
            }
            Some(crate::accounts_pane::Action::ChangeOwn { current, new }) => {
                self.spawn(ctx, "Changing the password", move || {
                    client.change_password(&current, &new)?;
                    Ok(Outcome::AccountsChanged(
                        "your password was changed".to_owned(),
                        client.accounts()?,
                    ))
                });
            }
            Some(crate::accounts_pane::Action::DefineRole { name, permissions }) => {
                self.spawn(ctx, "Saving the role", move || {
                    client.define_role(&name, &permissions)?;
                    Ok(Outcome::AccountsChanged(
                        format!("role {name} saved"),
                        client.accounts()?,
                    ))
                });
            }
            Some(crate::accounts_pane::Action::Refresh) => {
                self.spawn(ctx, "Reading the accounts", move || {
                    Ok(Outcome::Accounts(client.accounts()?))
                });
            }
            None => {}
        }
    }

    /// The packages the runtime keeps, if they were read.
    #[must_use]
    pub const fn packages(&self) -> Option<&runtime_client::Packages> {
        self.packages.as_ref()
    }

    /// The accounts the runtime reported, if they were read.
    #[must_use]
    pub const fn accounts(&self) -> &crate::accounts_pane::AccountsEditor {
        &self.accounts
    }

    /// The crash reports the runtime has not had acknowledged: the text of each, and the button
    /// that tells the runtime they were read.
    fn show_crashes(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        client: &Arc<Client>,
        idle: bool,
    ) {
        if self.crashes.is_empty() {
            return;
        }
        let red = egui::Color32::LIGHT_RED;
        ui.colored_label(
            red,
            format!(
                "The runtime crashed {} time(s) since the last acknowledgement.",
                self.crashes.len()
            ),
        );
        for report in &self.crashes {
            let title = report.name.as_deref().unwrap_or("crash report");
            egui::CollapsingHeader::new(title)
                .id_salt(title)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&report.text).monospace())
                                    .selectable(true),
                            );
                        });
                });
        }
        if ui
            .add_enabled(idle, egui::Button::new("Acknowledge the crash reports"))
            .on_hover_text("The runtime then starts in its boot state again after a restart")
            .clicked()
        {
            let client = Arc::clone(client);
            self.spawn(ctx, "Acknowledging the crash reports", move || {
                let count = client.acknowledge_crashes()?;
                Ok(Outcome::Acknowledged(count, probe(&client)?))
            });
        }
    }

    fn show_sign_in(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        runtime: &KnownRuntime,
        pin: &str,
        idle: bool,
    ) {
        let name = ui.label("Account").id;
        ui.add(egui::TextEdit::singleline(&mut self.user).desired_width(160.0))
            .labelled_by(name);
        let password = ui.label("Password").id;
        ui.add(
            egui::TextEdit::singleline(&mut self.password)
                .password(true)
                .desired_width(160.0),
        )
        .labelled_by(password);
        ui.horizontal(|ui| {
            let ready = idle && !self.user.is_empty() && !self.password.is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Sign in"))
                .clicked()
            {
                let (address, pin) = (runtime.address.clone(), pin.to_owned());
                let (user, password) = (self.user.clone(), self.password.clone());
                self.spawn(ctx, "Signing in", move || {
                    let mut client = Client::connect(&address, &pin)?;
                    client.login(&user, &password)?;
                    let probed = probe(&client)?;
                    Ok(Outcome::SignedIn(Arc::new(client), probed))
                });
            }
            if ui
                .add_enabled(ready, egui::Button::new("Create the first account"))
                .on_hover_text("Only works on a runtime that has no account yet.")
                .clicked()
            {
                let (address, pin) = (runtime.address.clone(), pin.to_owned());
                let (user, password) = (self.user.clone(), self.password.clone());
                self.spawn(ctx, "Creating the account", move || {
                    let mut client = Client::connect(&address, &pin)?;
                    client.setup(&user, &password)?;
                    client.login(&user, &password)?;
                    let probed = probe(&client)?;
                    Ok(Outcome::SignedIn(Arc::new(client), probed))
                });
            }
        });
    }
}
