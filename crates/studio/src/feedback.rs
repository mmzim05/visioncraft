//! What the studio gives back to its maintainer while it is in development: sample pictures to
//! try it on, a problem report to attach to an issue, and a report when it crashes.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use crate::Studio;

/// Where problems are reported.
pub const ISSUES_URL: &str = "https://github.com/mmzim05/visioncraft/issues";

/// The test photos of the repository (all CC0, see `testdata/README.md`), so the studio has
/// pictures to run on wherever it is installed.
const SAMPLES: [(&str, &[u8]); 3] = [
    ("coins.jpg", include_bytes!("../../../testdata/coins.jpg")),
    ("pcb.jpg", include_bytes!("../../../testdata/pcb.jpg")),
    (
        "washers.jpg",
        include_bytes!("../../../testdata/washers.jpg"),
    ),
];

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Writes the sample pictures into `folder`, which is made when it is missing. A picture that is
/// there already is left alone.
///
/// # Errors
///
/// The folder or a file cannot be written.
pub fn sample_pictures(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, bytes) in SAMPLES {
        let path = folder.join(name);
        if !path.is_file() {
            std::fs::write(path, bytes)?;
        }
    }
    Ok(())
}

/// The text of a problem report: what ran, what the log said and the program.
#[must_use]
pub fn problem_report(version: &str, log: &[String], program: &str) -> String {
    format!(
        "VisionCraft studio {version} on {} {}\n\nLog:\n{}\n\nProgram:\n{program}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        if log.is_empty() {
            "(empty)".to_owned()
        } else {
            log.join("\n")
        }
    )
}

/// Writes `text` into a new file of `folder` named `<prefix>-<seconds>.txt` and gives its path.
///
/// # Errors
///
/// The folder or the file cannot be written.
pub fn write_report(folder: &Path, prefix: &str, text: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(format!("{prefix}-{}.txt", seconds_now()));
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The text of a crash report.
#[must_use]
pub fn crash_text(
    version: &str,
    thread: &str,
    message: &str,
    location: &str,
    backtrace: &str,
) -> String {
    format!(
        "VisionCraft studio {version} crashed on {} {}\nthread: {thread}\nmessage: {message}\n\
         location: {location}\n\nbacktrace:\n{backtrace}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn crash_folder(studio_dir: &Path) -> PathBuf {
    studio_dir.join("crashes")
}

/// Makes a panic in any thread of the studio write a crash report into `<studio_dir>/crashes`.
pub fn install_crash_hook(studio_dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let thread = std::thread::current();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_owned());
        let location = info.location().map_or_else(
            || "unknown".to_owned(),
            |place| format!("{}:{}", place.file(), place.line()),
        );
        let text = crash_text(
            env!("CARGO_PKG_VERSION"),
            thread.name().unwrap_or("unnamed"),
            &message,
            &location,
            &std::backtrace::Backtrace::force_capture().to_string(),
        );
        if let Err(error) = write_report(&crash_folder(&studio_dir), "crash", &text) {
            eprintln!("visioncraft-studio: cannot write the crash report: {error}");
        }
    }));
}

/// The oldest crash report nobody has been told about. It is marked as told, so a report is
/// announced once.
fn announce_crash(studio_dir: &Path) -> Option<PathBuf> {
    let mut reports: Vec<PathBuf> = std::fs::read_dir(crash_folder(studio_dir))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .collect();
    reports.sort();
    let report = reports.into_iter().next()?;
    std::fs::rename(&report, report.with_extension("told")).ok()?;
    Some(report)
}

impl Studio {
    /// Where the studio keeps what is its own: sample pictures, problem reports and crash reports.
    /// A crash report left by the last session is announced in the log, once.
    #[must_use]
    pub fn with_studio_dir(mut self, folder: PathBuf) -> Self {
        if let Some(report) = announce_crash(&folder) {
            self.behavior.log.push(format!(
                "The studio crashed last time. The report is in {}: \
                 attach it to an issue at {ISSUES_URL}.",
                report.display()
            ));
        }
        self.behavior.studio_dir = folder;
        self
    }

    /// Whether the user asked to quit.
    #[must_use]
    pub const fn wants_to_quit(&self) -> bool {
        self.chrome.quit
    }

    /// Where the last problem report was written, while its window is open.
    #[must_use]
    pub fn problem_report_path(&self) -> Option<&Path> {
        self.chrome.report.as_deref()
    }

    /// Writes a problem report (version, log, program) and opens the window that says where it is.
    pub fn write_problem_report(&mut self) {
        let program = self
            .behavior
            .project
            .job
            .to_json()
            .unwrap_or_else(|error| format!("(the program cannot be written: {error})"));
        let text = problem_report(env!("CARGO_PKG_VERSION"), &self.behavior.log, &program);
        match write_report(&self.behavior.studio_dir.join("reports"), "problem", &text) {
            Ok(path) => self.chrome.report = Some(path),
            Err(error) => self
                .behavior
                .log
                .push(format!("Cannot write the problem report: {error}")),
        }
    }

    /// Draws the About window and the problem report window, when they are open.
    pub(crate) fn show_help_windows(&mut self, ctx: &egui::Context) {
        self.chrome.help.show(ctx, &self.behavior.project.tools);
        if self.chrome.about_open {
            let mut open = true;
            egui::Window::new("About VisionCraft")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.heading("VisionCraft studio");
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.label("Build machine vision programs from tools on a canvas.");
                    ui.label("AGPL-3.0. The tool and driver interfaces are Apache-2.0.");
                    ui.label("Theme palettes: Omarchy (MIT license).");
                    ui.hyperlink_to("Source code and issues", ISSUES_URL);
                });
            self.chrome.about_open = open;
        }
        let Some(path) = self.chrome.report.clone() else {
            return;
        };
        let mut open = true;
        egui::Window::new("Problem report")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(
                    "The report holds the version, the log and the program. \
                     Read it before you share it.",
                );
                ui.add(egui::Label::new(path.display().to_string()).selectable(true));
                if ui.button("Copy the path").clicked() {
                    ctx.copy_text(path.display().to_string());
                }
                ui.hyperlink_to("Open an issue and attach the file", ISSUES_URL);
            });
        if !open {
            self.chrome.report = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("studio-feedback-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn the_sample_pictures_are_written_once_and_are_real_pictures() -> std::io::Result<()> {
        let dir = folder("samples");
        sample_pictures(&dir)?;
        for name in ["coins.jpg", "pcb.jpg", "washers.jpg"] {
            let bytes = std::fs::read(dir.join(name))?;
            assert!(bytes.starts_with(&[0xff, 0xd8]), "{name} is a JPEG");
        }
        // A picture the user changed stays as it is.
        std::fs::write(dir.join("coins.jpg"), b"mine")?;
        sample_pictures(&dir)?;
        assert_eq!(std::fs::read(dir.join("coins.jpg"))?, b"mine");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn a_problem_report_says_what_ran_what_was_logged_and_the_program() {
        let text = problem_report(
            "1.2.3",
            &["first".to_owned(), "second".to_owned()],
            "{\"a\":1}",
        );
        assert!(text.starts_with("VisionCraft studio 1.2.3 on "));
        assert!(text.contains("Log:\nfirst\nsecond\n"));
        assert!(text.contains("Program:\n{\"a\":1}"));
        assert!(problem_report("1", &[], "{}").contains("(empty)"));
    }

    #[test]
    fn a_crash_report_is_announced_once() -> std::io::Result<()> {
        let dir = folder("announce");
        assert_eq!(announce_crash(&dir), None, "nothing crashed");
        let report = write_report(&crash_folder(&dir), "crash", "boom")?;
        assert_eq!(announce_crash(&dir), Some(report.clone()));
        assert_eq!(announce_crash(&dir), None, "it was told");
        assert!(report.with_extension("told").is_file(), "and is kept");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
