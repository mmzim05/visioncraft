//! Log files of a runtime.
//!
//! A program logs through a node. The node names a file, and the runtime decides where it
//! goes: every file lives under the runtime's log root, so a program cannot write anywhere
//! else. A file that would grow past the size cap is renamed to `<name>.1` (replacing the older
//! one) and a new file starts, so a file takes at most twice the cap on disk.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use tool_api::ToolError;

/// The longest file name, in bytes, that a program may ask for.
const MAX_NAME: usize = 200;

/// The folder a runtime writes log files in, and how big one file may get.
#[derive(Debug)]
pub struct LogRoot {
    root: PathBuf,
    max_bytes: u64,
    /// One writer at a time, so two nodes never mix their lines or rotate a file twice.
    writing: Mutex<()>,
}

impl LogRoot {
    /// A log root at `root`. A file is rotated before it would pass `max_bytes`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            root: root.into(),
            max_bytes,
            writing: Mutex::new(()),
        }
    }

    /// The folder the files are in.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Appends `line` to `file` with the UTC time in front, then a newline. A newline inside
    /// the line becomes a space, so one call is always one line.
    ///
    /// # Errors
    ///
    /// The file name is not a relative path inside the log root, or the file cannot be written.
    pub fn append(&self, file: &str, line: &str) -> Result<(), ToolError> {
        let path = self.path_of(file)?;
        let text = format!("{} {}\n", utc_now(), one_line(line));
        let failed = |action: &str, error: std::io::Error| {
            ToolError::Failed(format!("log file '{file}': cannot {action}: {error}"))
        };
        let _writing = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| failed("create the folder", error))?;
        }
        let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        if size > 0 && size + text.len() as u64 > self.max_bytes {
            let mut older = path.clone().into_os_string();
            older.push(".1");
            std::fs::rename(&path, &older).map_err(|error| failed("start a new file", error))?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut open| open.write_all(text.as_bytes()))
            .map_err(|error| failed("write", error))
    }

    /// The full path of a file name, when the name is a plain relative path.
    fn path_of(&self, file: &str) -> Result<PathBuf, ToolError> {
        let refuse = |why: &str| {
            Err(ToolError::Failed(format!(
                "log file '{file}': {why}. Use a name such as 'line1/results.log'"
            )))
        };
        if file.is_empty() || file.len() > MAX_NAME {
            return refuse("the name is empty or too long");
        }
        let plain = file.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(['\\', '\0'])
                && !part.chars().any(char::is_control)
        });
        if !plain {
            return refuse("the name must be a relative path inside the log folder");
        }
        Ok(self.root.join(file))
    }
}

/// The text with every line break replaced by a space.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

/// The time now as `2026-12-10T09:30:05Z`.
fn utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    utc_text(seconds)
}

/// Seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ` (the days are counted with the civil calendar
/// algorithm by Howard Hinnant).
fn utc_text(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let rest = seconds % 86_400;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("vc-logs-{name}"));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn the_time_is_written_in_utc() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_text(1_796_895_005), "2026-12-10T09:30:05Z");
    }

    #[test]
    fn lines_are_appended_with_the_time_and_folders_are_made() -> Result<(), ToolError> {
        let root = folder("append");
        let logs = LogRoot::new(&root, 10_000);
        logs.append("line1/results.log", "first")?;
        logs.append("line1/results.log", "two\nlines")?;
        let text = std::fs::read_to_string(root.join("line1/results.log")).unwrap_or_default();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].ends_with("Z first"), "{text}");
        assert!(lines[1].ends_with("Z two lines"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn a_name_outside_the_log_root_is_refused() {
        let root = folder("refuse");
        let logs = LogRoot::new(&root, 10_000);
        for name in [
            "",
            "/etc/passwd",
            "../up.log",
            "a/../../up.log",
            "a//b.log",
            "./a.log",
            "back\\slash.log",
        ] {
            let error = logs.append(name, "x").err().map(|e| e.to_string());
            assert!(error.is_some(), "'{name}' was accepted");
        }
        assert!(!root.exists(), "nothing may be created for a refused name");
    }

    #[test]
    fn a_full_file_is_renamed_and_a_new_one_starts() -> Result<(), ToolError> {
        let root = folder("rotate");
        // Room for about three lines of this size.
        let logs = LogRoot::new(&root, 100);
        for number in 0..8 {
            logs.append("a.log", &format!("line number {number}"))?;
        }
        let now = std::fs::read_to_string(root.join("a.log")).unwrap_or_default();
        let before = std::fs::read_to_string(root.join("a.log.1")).unwrap_or_default();
        assert!(now.contains("line number 7"), "{now}");
        assert!(!before.is_empty());
        assert!(now.len() <= 100 && before.len() <= 100);
        // Only the file and one older file are ever kept.
        let kept = std::fs::read_dir(&root).map_or(0, Iterator::count);
        assert_eq!(kept, 2);
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }
}
