//! Crash reports.
//!
//! When a thread of the runtime panics, the hook that the runtime program installs writes a report
//! into `<data dir>/crashes/`. A report that nobody has acknowledged makes the runtime start
//! deactivated the next time, whatever its boot state says, and say why in its fault: a program
//! that crashed the runtime must not start running again on its own. Acknowledging the reports
//! (the API's call, which needs the Activate permission) lets the boot state apply again.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the runtime knew when it crashed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashInfo {
    /// The runtime's version.
    pub version: String,
    /// Seconds since the Unix epoch.
    pub when: u64,
    /// The name of the thread that panicked.
    pub thread: String,
    /// The panic message.
    pub message: String,
    /// Where the panic happened, `file:line`.
    pub location: String,
    /// What the scan thread was doing: the program and the node that was running.
    pub context: String,
    /// The backtrace, as text.
    pub backtrace: String,
}

static CONTEXT: Mutex<String> = Mutex::new(String::new());

/// Notes what the scan thread is doing, for the report of a crash. Cheap: it replaces one string.
pub fn note(context: String) {
    if let Ok(mut current) = CONTEXT.lock() {
        *current = context;
    }
}

/// What was last noted.
#[must_use]
pub fn context() -> String {
    CONTEXT
        .lock()
        .map(|context| context.clone())
        .unwrap_or_default()
}

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("crashes")
}

/// Writes a report and returns its path.
///
/// # Errors
///
/// The folder or the file cannot be written.
pub fn write_report(data_dir: &Path, info: &CrashInfo) -> std::io::Result<PathBuf> {
    let folder = folder(data_dir);
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(format!("crash-{}.txt", info.when));
    let text = format!(
        "VisionCraft runtime {} crashed\nwhen (Unix seconds): {}\nthread: {}\nmessage: {}\n\
         location: {}\nwhile: {}\n\nbacktrace:\n{}\n",
        info.version,
        info.when,
        info.thread,
        info.message,
        info.location,
        info.context,
        info.backtrace
    );
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The reports nobody has acknowledged, oldest first.
#[must_use]
pub fn unacknowledged(data_dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder(data_dir))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .collect();
    found.sort();
    found
}

/// Marks every report as read. Returns how many there were.
///
/// # Errors
///
/// A report cannot be renamed.
pub fn acknowledge(data_dir: &Path) -> std::io::Result<usize> {
    let reports = unacknowledged(data_dir);
    for path in &reports {
        std::fs::rename(path, path.with_extension("acknowledged"))?;
    }
    Ok(reports.len())
}

/// The text of a report, for the API.
///
/// # Errors
///
/// The file cannot be read.
pub fn read(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(when: u64) -> CrashInfo {
        CrashInfo {
            version: "1.2.3".to_owned(),
            when,
            thread: "scan".to_owned(),
            message: "index out of bounds".to_owned(),
            location: "tools/blob/src/lib.rs:10".to_owned(),
            context: "program abc, node count".to_owned(),
            backtrace: "0: a\n1: b".to_owned(),
        }
    }

    #[test]
    fn a_report_says_what_happened_and_stays_until_it_is_acknowledged()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(unacknowledged(&dir).is_empty());
        let first = write_report(&dir, &info(100))?;
        write_report(&dir, &info(200))?;
        let text = read(&first)?;
        for wanted in [
            "1.2.3",
            "scan",
            "index out of bounds",
            "tools/blob/src/lib.rs:10",
            "node count",
            "0: a",
        ] {
            assert!(text.contains(wanted), "{wanted} missing from {text}");
        }
        assert_eq!(unacknowledged(&dir).len(), 2);
        assert_eq!(acknowledge(&dir)?, 2);
        assert!(unacknowledged(&dir).is_empty());
        // The acknowledged reports are kept, under another name.
        assert!(dir.join("crashes").join("crash-100.acknowledged").exists());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
