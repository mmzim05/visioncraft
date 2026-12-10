//! The update check of the studio: asks GitHub for the latest release, remembers the answer, and
//! shows an update card with the release notes.
//!
//! The request goes through `curl`, so the studio carries no HTTP or TLS code for this, and it is
//! the only thing sent: no identifiers and no usage data. A failed check stays silent and tries
//! again later. The studio does not replace itself yet: the card points to the release page.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde::{Deserialize, Serialize};
use updater::release::{Release, parse_latest};
use updater::{UpdateError, Version};

/// The only place the studio asks.
const LATEST_URL: &str = "https://api.github.com/repos/mmzim05/visioncraft/releases/latest";

/// Where a release's page is, by tag.
const RELEASE_PAGE: &str = "https://github.com/mmzim05/visioncraft/releases/tag/";

/// A day, in seconds: how often the automatic check asks.
const DAY: u64 = 24 * 60 * 60;

/// An hour: how long a failed automatic check waits before it asks again.
const RETRY: u64 = 60 * 60;

/// Fetches the text of the `releases/latest` answer.
pub type Fetch = fn() -> Result<String, String>;

/// Fetches it with `curl`.
///
/// # Errors
///
/// `curl` is missing, the network is down, or GitHub answers with an error.
pub fn curl_latest() -> Result<String, String> {
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "15",
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "User-Agent: visioncraft-studio",
            LATEST_URL,
        ])
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if reason.is_empty() {
            "the request failed".to_owned()
        } else {
            reason
        });
    }
    String::from_utf8(output.stdout).map_err(|_| "the answer is not text".to_owned())
}

/// What is kept between sessions.
#[derive(Serialize, Deserialize)]
struct Saved {
    /// Whether the check runs by itself.
    #[serde(default = "yes")]
    automatic: bool,
    /// The version the user chose to skip.
    #[serde(default)]
    skipped: Option<String>,
    /// When the last successful check was, in Unix seconds.
    #[serde(default)]
    checked: u64,
    /// The last answer, so a known update shows at once and offline.
    #[serde(default)]
    release: Option<String>,
}

const fn yes() -> bool {
    true
}

impl Default for Saved {
    /// Nothing is known yet, and the check runs by itself.
    fn default() -> Self {
        Self {
            automatic: true,
            skipped: None,
            checked: 0,
            release: None,
        }
    }
}

/// How the last check ended, as the card tells it.
enum Outcome {
    /// Nothing asked yet.
    Nothing,
    /// The latest release is not newer than this studio.
    UpToDate,
    /// The check failed, with the reason.
    Failed(String),
}

/// The update check and its card.
pub struct Updater {
    file: Option<PathBuf>,
    current: Version,
    fetch: Fetch,
    /// A development build never checks by itself.
    allowed: bool,
    managed_by: Option<String>,
    saved: Saved,
    release: Option<Release>,
    outcome: Outcome,
    task: Option<Receiver<Result<String, String>>>,
    /// The check the user asked for: its answer is always shown.
    asked: bool,
    retry_at: u64,
    window: bool,
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Updater {
    /// An updater for a studio of version `current` that fetches with `fetch`. With a `file` it
    /// remembers its answer and the user's choices. A launcher that manages the installation is
    /// named in `managed_by`: the card then says to update there.
    ///
    /// # Errors
    ///
    /// `current` is not a version.
    pub fn new(
        current: &str,
        fetch: Fetch,
        file: Option<PathBuf>,
        automatic_allowed: bool,
        managed_by: Option<String>,
    ) -> Result<Self, UpdateError> {
        let current = updater::release::parse_version(current)?;
        let saved: Saved = file
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let release = saved
            .release
            .as_deref()
            .and_then(|text| parse_latest(text).ok());
        Ok(Self {
            file,
            current,
            fetch,
            allowed: automatic_allowed,
            managed_by,
            saved,
            release,
            outcome: Outcome::Nothing,
            task: None,
            asked: false,
            retry_at: 0,
            window: false,
        })
    }

    /// The release to offer: newer than this studio and not skipped.
    #[must_use]
    pub fn available(&self) -> Option<&Release> {
        self.release.as_ref().filter(|release| {
            release.is_newer_than(&self.current)
                && self.saved.skipped.as_deref() != Some(release.version.to_string().as_str())
        })
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn card_open(&self) -> bool {
        self.window
    }

    fn save(&self) {
        let Some(path) = &self.file else {
            return;
        };
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                serde_json::to_string_pretty(&self.saved)
                    .map_err(std::io::Error::other)
                    .and_then(|text| std::fs::write(path, text))
            });
        if let Err(error) = written {
            eprintln!(
                "visioncraft-studio: cannot save the update settings to {}: {error}",
                path.display()
            );
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.task.is_some() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let (fetch, ctx) = (self.fetch, ctx.clone());
        std::thread::spawn(move || {
            // The studio may be closed by the time GitHub answers, and nobody then waits.
            let _ = send.send(fetch());
            ctx.request_repaint();
        });
        self.task = Some(receive);
    }

    /// Opens the card and checks now, whatever the schedule says.
    pub fn check_now(&mut self, ctx: &egui::Context) {
        self.asked = true;
        self.window = true;
        self.start(ctx);
    }

    fn finish(&mut self, answer: Result<String, String>) {
        let now = seconds_now();
        let parsed = answer.and_then(|text| {
            parse_latest(&text)
                .map(|release| (text, release))
                .map_err(|error| error.to_string())
        });
        match parsed {
            Ok((text, release)) => {
                self.outcome = if release.is_newer_than(&self.current) {
                    Outcome::Nothing
                } else {
                    Outcome::UpToDate
                };
                self.saved.checked = now;
                self.saved.release = Some(text);
                self.release = Some(release);
                self.save();
            }
            Err(reason) => {
                self.retry_at = now + RETRY;
                self.outcome = Outcome::Failed(reason);
                // A check nobody asked for stays silent.
                if !self.asked {
                    self.outcome = Outcome::Nothing;
                }
            }
        }
        self.asked = false;
    }

    /// Collects an answer that came in, and starts the daily check when it is due.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(receive) = &self.task {
            match receive.try_recv() {
                Ok(answer) => {
                    self.task = None;
                    self.finish(answer);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.task = None;
                    self.finish(Err("the check stopped".to_owned()));
                }
            }
        }
        let now = seconds_now();
        let due = self.allowed
            && self.saved.automatic
            && self.task.is_none()
            && now >= self.retry_at
            && now.saturating_sub(self.saved.checked) >= DAY;
        if due {
            self.start(ctx);
        }
    }

    /// Draws the button that opens the card, when there is something to offer.
    pub fn badge(&mut self, ui: &mut egui::Ui) {
        let Some(version) = self.available().map(|release| release.version.clone()) else {
            return;
        };
        if ui
            .button(format!("Update {version}"))
            .on_hover_text("A new version of VisionCraft is out")
            .clicked()
        {
            self.window = true;
        }
    }

    /// Draws the card when it is open.
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.window {
            return;
        }
        let mut open = true;
        let mut skip = false;
        let mut check = false;
        let mut automatic = self.saved.automatic;
        egui::Window::new("Update")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                self.card(ui, &mut skip, &mut check);
                ui.separator();
                ui.checkbox(&mut automatic, "Check for updates automatically");
            });
        if automatic != self.saved.automatic {
            self.saved.automatic = automatic;
            self.save();
        }
        if skip && let Some(release) = self.available() {
            self.saved.skipped = Some(release.version.to_string());
            self.save();
        }
        if check {
            self.check_now(ctx);
        }
        if !open || skip {
            self.window = false;
        }
    }

    fn card(&self, ui: &mut egui::Ui, skip: &mut bool, check: &mut bool) {
        ui.label(format!("This is VisionCraft {}.", self.current));
        if self.task.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking for a new version...");
            });
        }
        if let Some(release) = self.available() {
            ui.heading(format!("Version {} is available", release.version));
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(&release.notes).selectable(true));
                });
            match &self.managed_by {
                Some(launcher) => {
                    ui.label(format!(
                        "This installation is managed by {launcher}: update it there."
                    ));
                }
                None => {
                    ui.label(
                        "Download it from the release page. \
                         The studio does not replace itself yet.",
                    );
                    ui.hyperlink_to("Release page", format!("{RELEASE_PAGE}{}", release.tag));
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Skip this version").clicked() {
                    *skip = true;
                }
                ui.label("Remind me later: close this window.");
            });
        } else {
            match &self.outcome {
                Outcome::UpToDate => {
                    ui.label("You have the latest version.");
                }
                Outcome::Failed(reason) => {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!("Could not check for updates: {reason}"),
                    );
                }
                Outcome::Nothing => {}
            }
        }
        if ui
            .add_enabled(self.task.is_none(), egui::Button::new("Check now"))
            .clicked()
        {
            *check = true;
        }
    }
}

impl crate::Studio {
    /// Turns on the check for a newer version. `fetch` asks for the latest release (the real one
    /// is [`curl_latest`]); the answer and the user's choices are kept in `file`. With `automatic`
    /// the studio checks at start and once a day, which a development build should not do. A
    /// launcher that manages this installation is named in `managed_by`.
    #[must_use]
    pub fn with_updates(
        mut self,
        file: PathBuf,
        fetch: Fetch,
        automatic: bool,
        managed_by: Option<String>,
    ) -> Self {
        match Updater::new(
            env!("CARGO_PKG_VERSION"),
            fetch,
            Some(file),
            automatic,
            managed_by,
        ) {
            Ok(updater) => self.updater = Some(updater),
            Err(error) => self
                .behavior
                .log
                .push(format!("Update checks are off: {error}")),
        }
        self
    }

    /// Whether the card with the news of a newer version is open.
    #[must_use]
    pub fn update_card_open(&self) -> bool {
        self.updater.as_ref().is_some_and(Updater::card_open)
    }
}
