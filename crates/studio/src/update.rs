//! The update check of the studio: asks GitHub for the latest release, remembers the answer, and
//! shows an update card with the release notes.
//!
//! The request goes through `curl`, so the studio carries no HTTP or TLS code for this, and it is
//! the only thing sent: no identifiers and no usage data. A failed check stays silent and tries
//! again later. "Install now" downloads the studio of this machine from the release, checks the signed
//! checksum list and the file's hash (`updater::install`), and replaces the running program file.
//! The new version runs at the next start.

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

/// Downloads a file by its address.
pub type Download = fn(&str) -> Result<Vec<u8>, String>;

/// Downloads a release file with `curl`, from this repository only.
///
/// # Errors
///
/// The address is not under this repository, `curl` is missing, or the download fails.
pub fn curl_download(url: &str) -> Result<Vec<u8>, String> {
    if !updater::release::is_trusted_url(url) {
        return Err(format!("{url} is not under the VisionCraft repository"));
    }
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "600",
            "--header",
            "User-Agent: visioncraft-studio",
            url,
        ])
        .output()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Installs a release: downloads the signed checksum list and the studio for this machine,
/// checks them against `keys`, and replaces the program file `target`.
///
/// # Errors
///
/// The release has no file for this machine, a download fails, a check fails, or the program
/// file cannot be replaced. The old program is then still in place.
pub fn install_release(
    release: &Release,
    download: Download,
    keys: &[&str],
    target: &std::path::Path,
) -> Result<(), String> {
    install_file(
        release,
        &updater::install::studio_asset_name(),
        download,
        keys,
        target,
    )
}

/// [`install_release`] for the release file called `name`.
fn install_file(
    release: &Release,
    name: &str,
    download: Download,
    keys: &[&str],
    target: &std::path::Path,
) -> Result<(), String> {
    let find = |wanted: &str| {
        release
            .asset(wanted)
            .ok_or_else(|| format!("release {} has no file {wanted}", release.tag))
    };
    let (program, sums, signature) = (
        find(name)?,
        find(updater::release::SUMS_NAME)?,
        find(updater::release::SIGNATURE_NAME)?,
    );
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).map_err(|_| "not text".to_owned());
    let sums = text(download(&sums.url)?)?;
    let signature = text(download(&signature.url)?)?;
    let bytes = download(&program.url)?;
    updater::install::check_download_with(keys, &sums, &signature, name, &bytes)
        .map_err(|error| error.to_string())?;
    updater::install::replace_program(target, &bytes).map_err(|error| error.to_string())
}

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
    /// How files are downloaded, the keys they must be signed with, and the program file to
    /// replace (this program, unless a test says otherwise).
    download: Download,
    keys: &'static [&'static str],
    target: Option<PathBuf>,
    /// The install under way, and how the last one ended.
    installing: Option<Receiver<Result<(), String>>>,
    installed: Option<Result<String, String>>,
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
            download: curl_download,
            keys: &updater::keys::TRUSTED,
            target: std::env::current_exe().ok(),
            installing: None,
            installed: None,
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

    /// Starts installing the offered release.
    fn install(&mut self, ctx: &egui::Context) {
        let (Some(release), Some(target)) = (self.available().cloned(), self.target.clone()) else {
            return;
        };
        if self.installing.is_some() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let (download, keys, ctx) = (self.download, self.keys, ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(install_release(&release, download, keys, &target));
            ctx.request_repaint();
        });
        self.installed = None;
        self.installing = Some(receive);
    }

    /// Collects an answer that came in, and starts the daily check when it is due.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(receive) = &self.installing {
            let version = self.available().map(|release| release.version.to_string());
            match receive.try_recv() {
                Ok(answer) => {
                    self.installing = None;
                    self.installed = Some(answer.map(|()| version.unwrap_or_default()));
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.installing = None;
                    self.installed = Some(Err("the install stopped".to_owned()));
                }
            }
        }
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
        let mut install = false;
        let mut automatic = self.saved.automatic;
        egui::Window::new("Update")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                self.card(ui, &mut skip, &mut check, &mut install);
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
        if install {
            self.install(ctx);
        }
        if !open || skip {
            self.window = false;
        }
    }

    fn card(&self, ui: &mut egui::Ui, skip: &mut bool, check: &mut bool, install: &mut bool) {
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
                    match &self.installed {
                        Some(Ok(version)) => {
                            ui.label(format!(
                                "Version {version} is installed. Close the studio and start it \
                                 again to use it."
                            ));
                        }
                        Some(Err(reason)) => {
                            ui.colored_label(
                                egui::Color32::LIGHT_RED,
                                format!("Could not install: {reason}"),
                            );
                        }
                        None => {}
                    }
                    if self.installing.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Downloading and checking the new version...");
                        });
                    } else if !matches!(self.installed, Some(Ok(_)))
                        && self.target.is_some()
                        && ui.button("Install now").clicked()
                    {
                        *install = true;
                    }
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

    /// Makes "Install now" download with `download`, trust only `keys`, and replace `target`
    /// instead of this program. For tests.
    #[must_use]
    pub fn with_update_install(
        mut self,
        download: Download,
        keys: &'static [&'static str],
        target: PathBuf,
    ) -> Self {
        if let Some(updater) = &mut self.updater {
            updater.download = download;
            updater.keys = keys;
            updater.target = Some(target);
        }
        self
    }

    /// Whether the card with the news of a newer version is open.
    #[must_use]
    pub fn update_card_open(&self) -> bool {
        self.updater.as_ref().is_some_and(Updater::card_open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &str = include_str!("../../updater/tests/fixtures/SHA256SUMS.txt");
    const SIGNATURE: &str = include_str!("../../updater/tests/fixtures/SHA256SUMS.txt.minisig");
    const KEY_FILE: &str = include_str!("../../updater/tests/fixtures/test.pub");
    const ARTIFACT: &[u8] = include_bytes!("../../updater/tests/fixtures/artifact.txt");

    fn release() -> Result<Release, UpdateError> {
        let base = "https://github.com/mmzim05/visioncraft/releases/download/v9.0.0";
        let asset = |name: &str| {
            format!(r#"{{"name":"{name}","browser_download_url":"{base}/{name}","size":1}}"#)
        };
        parse_latest(&format!(
            r#"{{"tag_name":"v9.0.0","draft":false,"prerelease":false,"assets":[{},{},{}]}}"#,
            asset("artifact.txt"),
            asset("SHA256SUMS.txt"),
            asset("SHA256SUMS.txt.minisig")
        ))
    }

    fn files(url: &str) -> Result<Vec<u8>, String> {
        let name = url.rsplit('/').next().unwrap_or("");
        match name {
            "artifact.txt" => Ok(ARTIFACT.to_vec()),
            "SHA256SUMS.txt" => Ok(SUMS.as_bytes().to_vec()),
            "SHA256SUMS.txt.minisig" => Ok(SIGNATURE.as_bytes().to_vec()),
            _ => Err(format!("no {name}")),
        }
    }

    fn tampered(url: &str) -> Result<Vec<u8>, String> {
        let mut bytes = files(url)?;
        if url.ends_with("artifact.txt") {
            bytes.push(b'!');
        }
        Ok(bytes)
    }

    fn key() -> String {
        KEY_FILE.lines().nth(1).unwrap_or("").trim().to_owned()
    }

    #[test]
    fn a_signed_release_replaces_the_program_and_a_tampered_one_changes_nothing()
    -> Result<(), Box<dyn std::error::Error>> {
        let release = release()?;
        let folder = std::env::temp_dir().join(format!("studio-install-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let target = folder.join("studio");
        std::fs::write(&target, b"old")?;
        let key = key();
        let keys = [key.as_str()];
        let refused = install_file(&release, "artifact.txt", tampered, &keys, &target);
        assert!(refused.is_err_and(|reason| reason.contains("checksum mismatch")));
        assert_eq!(std::fs::read(&target)?, b"old");
        // Only the built-in keys are trusted by default, and they did not sign the test list.
        let untrusted = install_file(
            &release,
            "artifact.txt",
            files,
            &updater::keys::TRUSTED,
            &target,
        );
        assert!(untrusted.is_err_and(|reason| reason.contains("trusted key")));
        assert_eq!(std::fs::read(&target)?, b"old");
        // A release without this machine's file says so.
        let missing = install_release(&release, files, &keys, &target);
        assert!(missing.is_err_and(|reason| reason.contains("has no file visioncraft-studio-")));
        install_file(&release, "artifact.txt", files, &keys, &target)?;
        assert_eq!(std::fs::read(&target)?, ARTIFACT);
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }

    #[test]
    fn only_addresses_in_this_repository_are_downloaded() {
        let refused = curl_download("https://example.com/visioncraft-studio");
        assert!(refused.is_err_and(|reason| reason.contains("not under")));
    }
}
