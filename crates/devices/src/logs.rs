//! Log files of a runtime.
//!
//! A program logs through a node. The node names a file, and the runtime decides where it
//! goes: every file lives under the runtime's log root, so a program cannot write anywhere
//! else. A file that would grow past the size cap is renamed to `<name>.1` (replacing the older
//! one) and a new file starts, so a file takes at most twice the cap on disk.
//!
//! The folder as a whole may have a cap too. A write that would pass it first deletes the
//! oldest rotated files (`name.1`), and fails when that is not enough: the files being written
//! are never deleted, and a program cannot fill the disk. The folder may pass the cap by up to
//! one file, because a file is rotated, not cut.

use parking_lot::Mutex;
use std::io::Write;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tool_api::ToolError;

/// The longest file name, in bytes, that a program may ask for.
const MAX_NAME: usize = 200;

/// The folder a runtime writes log files in, and how big one file may get.
#[derive(Debug)]
pub struct LogRoot {
    root: PathBuf,
    max_bytes: u64,
    /// The most the whole folder may hold, or 0 for no cap.
    folder_max_bytes: u64,
    /// Extra folders a program may write in, by the name it asks for them (`@name/file.log`).
    extra: std::collections::BTreeMap<String, PathBuf>,
    /// One writer at a time, so two nodes never mix their lines or rotate a file twice. It holds
    /// what the folder is known to weigh, or `None` when it has to be measured again.
    writing: Mutex<Option<u64>>,
}

impl LogRoot {
    /// A log root at `root`. A file is rotated before it would pass `max_bytes`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            root: root.into(),
            max_bytes,
            folder_max_bytes: 0,
            extra: std::collections::BTreeMap::new(),
            writing: Mutex::new(None),
        }
    }

    /// The same log root with a cap on the whole folder, in bytes (0 for none).
    #[must_use]
    pub fn with_folder_cap(mut self, bytes: u64) -> Self {
        self.folder_max_bytes = bytes;
        self
    }

    /// The same log root that also lets a program write in `folder`, as `@name/file.log`. The
    /// folder cap does not cover an extra folder: the size cap of a file does.
    #[must_use]
    pub fn with_extra_folder(mut self, name: &str, folder: impl Into<PathBuf>) -> Self {
        self.extra.insert(name.to_owned(), folder.into());
        self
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
        let (path, in_root) = self.path_of(file)?;
        let text = format!("{} {}\n", utc_now(), one_line(line));
        let failed = |action: &str, error: std::io::Error| {
            ToolError::Failed(format!("log file '{file}': cannot {action}: {error}"))
        };
        let mut weight = self.writing.lock();
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| failed("create the folder", error))?;
        }
        let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        if size > 0 && size + text.len() as u64 > self.max_bytes {
            let mut older = path.clone().into_os_string();
            older.push(".1");
            std::fs::rename(&path, &older).map_err(|error| failed("start a new file", error))?;
            // The rename may have replaced an older file: measure the folder again.
            *weight = None;
        }
        if in_root && self.folder_max_bytes > 0 {
            self.make_room(&mut weight, text.len() as u64)
                .map_err(|error| failed("make room", error))?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut open| open.write_all(text.as_bytes()))
            .map_err(|error| failed("write", error))?;
        if in_root && let Some(known) = weight.as_mut() {
            *known += text.len() as u64;
        }
        Ok(())
    }

    /// Makes sure `extra` more bytes fit under the folder cap: measures the folder when its
    /// weight is not known, deletes the oldest rotated files while it is over, and fails when
    /// nothing is left to delete.
    fn make_room(&self, weight: &mut Option<u64>, extra: u64) -> Result<(), std::io::Error> {
        let known = *weight;
        if known.is_some_and(|total| total + extra <= self.folder_max_bytes) {
            return Ok(());
        }
        let mut files = Vec::new();
        collect(&self.root, &mut files)?;
        let mut total: u64 = files.iter().map(|file| file.size).sum();
        // Oldest first; the name breaks a tie, so the order is the same every time.
        let mut rotated: Vec<&Found> = files.iter().filter(|file| file.rotated).collect();
        rotated.sort_by(|a, b| (a.modified, &a.path).cmp(&(b.modified, &b.path)));
        for file in rotated {
            if total + extra <= self.folder_max_bytes {
                break;
            }
            std::fs::remove_file(&file.path)?;
            total -= file.size;
        }
        if total + extra > self.folder_max_bytes {
            *weight = Some(total);
            return Err(std::io::Error::other(format!(
                "the log folder holds {total} bytes of its {} and has no older file left to \
                 delete, so nothing more can be written until files are removed",
                self.folder_max_bytes
            )));
        }
        *weight = Some(total);
        Ok(())
    }

    /// The full path of a file name, when the name is a plain relative path, and whether it is in
    /// the log root (not in an extra folder). `@name/rest` is `rest` in the extra folder `name`.
    fn path_of(&self, file: &str) -> Result<(PathBuf, bool), ToolError> {
        let refuse = |why: &str| {
            Err(ToolError::Failed(format!(
                "log file '{file}': {why}. Use a name such as 'line1/results.log'"
            )))
        };
        if file.is_empty() || file.len() > MAX_NAME {
            return refuse("the name is empty or too long");
        }
        let (base, relative, in_root) = match file.strip_prefix('@') {
            Some(named) => {
                let (name, rest) = named.split_once('/').unwrap_or((named, ""));
                match self.extra.get(name) {
                    Some(folder) => (folder.as_path(), rest, false),
                    None => {
                        return refuse(&format!(
                            "no extra log folder '{name}' is allowed on this runtime"
                        ));
                    }
                }
            }
            None => (self.root.as_path(), file, true),
        };
        let plain = relative.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(['\\', '\0'])
                && !part.chars().any(char::is_control)
        });
        if !plain {
            return refuse("the name must be a relative path inside the log folder");
        }
        Ok((base.join(relative), in_root))
    }
}

/// The facility messages are sent with: `local0`, which is for the site's own programs.
const SYSLOG_FACILITY: u8 = 16;

/// The longest syslog message sent, in bytes. A UDP datagram this size passes every network
/// path; RFC 5424 asks receivers to accept at least 480.
const SYSLOG_MAX: usize = 1024;

/// The port syslog uses when the node gives none.
const SYSLOG_PORT: u16 = 514;

/// Sends log lines to syslog servers over UDP, as RFC 5424 messages from the app `visioncraft`.
/// A server name is resolved once and its socket kept, so a scan does not wait for the name
/// service every time.
#[derive(Debug, Default)]
pub struct Syslog {
    targets: Mutex<std::collections::HashMap<String, (std::net::UdpSocket, std::net::SocketAddr)>>,
}

impl Syslog {
    /// Sends `line` to `server` (`host` or `host:port`) with a severity of 0 (emergency) to 7
    /// (debug). A line break becomes a space and a line over 1024 bytes is cut.
    ///
    /// # Errors
    ///
    /// The severity is above 7, the server does not resolve, or the datagram cannot be sent.
    pub fn send(&self, server: &str, severity: u8, line: &str) -> Result<(), ToolError> {
        use std::net::{ToSocketAddrs, UdpSocket};

        let failed = |what: &str, error: std::io::Error| {
            ToolError::Failed(format!("syslog server '{server}': cannot {what}: {error}"))
        };
        if severity > 7 {
            return Err(ToolError::Failed(format!(
                "syslog severity {severity} is above 7"
            )));
        }
        let message = syslog_message(severity, &utc_now(), line);
        let mut targets = self.targets.lock();
        if !targets.contains_key(server) {
            let name = if server
                .rsplit_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok())
            {
                server.to_owned()
            } else {
                format!("{server}:{SYSLOG_PORT}")
            };
            let address = name
                .to_socket_addrs()
                .map_err(|error| failed("find it", error))?
                .next()
                .ok_or_else(|| {
                    ToolError::Failed(format!("syslog server '{server}' has no address"))
                })?;
            let any = if address.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            };
            let socket = UdpSocket::bind(any).map_err(|error| failed("open a socket", error))?;
            targets.insert(server.to_owned(), (socket, address));
        }
        let Some((socket, address)) = targets.get(server) else {
            return Err(ToolError::Failed(
                "the syslog socket was not kept".to_owned(),
            ));
        };
        socket
            .send_to(&message, address)
            .map(|_| ())
            .map_err(|error| failed("send", error))
    }
}

/// An RFC 5424 message: priority, version 1, the time, no host name, the app `visioncraft`, no
/// process id, message id or structured data, and the text (marked as UTF-8 with a byte order
/// mark), cut to [`SYSLOG_MAX`] bytes at a character boundary.
fn syslog_message(severity: u8, time: &str, line: &str) -> Vec<u8> {
    let head = format!(
        "<{}>1 {time} - visioncraft - - - \u{feff}",
        u16::from(SYSLOG_FACILITY) * 8 + u16::from(severity)
    );
    let mut text = one_line(line);
    let room = SYSLOG_MAX.saturating_sub(head.len());
    if text.len() > room {
        let mut end = room;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    format!("{head}{text}").into_bytes()
}

/// A file of the log folder.
struct Found {
    path: PathBuf,
    size: u64,
    modified: std::time::SystemTime,
    /// Whether it is a rotated file (`name.1`), which may be deleted.
    rotated: bool,
}

/// Every file under `folder`, with its size and age.
fn collect(folder: &Path, files: &mut Vec<Found>) -> Result<(), std::io::Error> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect(&entry.path(), files)?;
        } else {
            files.push(Found {
                rotated: entry.file_name().to_string_lossy().ends_with(".1"),
                modified: meta.modified()?,
                size: meta.len(),
                path: entry.path(),
            });
        }
    }
    Ok(())
}

/// The text with every line break replaced by a space.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

/// The time now as `2026-12-10T09:30:05Z`.
fn utc_now() -> String {
    // Formatting a valid time as RFC 3339 cannot fail; the empty text would show it if it did.
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .ok()
        .and_then(|now| now.format(&Rfc3339).ok())
        .unwrap_or_default()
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
    fn the_time_is_written_in_utc_to_the_second() -> Result<(), time::error::Parse> {
        let text = utc_now();
        assert_eq!(text.len(), "2026-12-10T09:30:05Z".len(), "{text}");
        let written = OffsetDateTime::parse(&text, &Rfc3339)?;
        let behind = (OffsetDateTime::now_utc() - written).whole_seconds();
        assert!((0..=5).contains(&behind), "{text} is {behind} s behind");
        Ok(())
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

    /// A rotated file with a size and an age: `hours` old.
    fn rotated(root: &Path, name: &str, bytes: usize, hours: u64) -> Result<(), std::io::Error> {
        let path = root.join(name);
        std::fs::write(&path, vec![b'x'; bytes])?;
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600);
        std::fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(when)
    }

    #[test]
    fn a_folder_over_its_cap_loses_its_oldest_rotated_files_first()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = folder("cap");
        std::fs::create_dir_all(&root)?;
        rotated(&root, "old.log.1", 100, 5)?;
        rotated(&root, "newer.log.1", 100, 2)?;
        rotated(&root, "newest.log.1", 100, 1)?;
        // 300 bytes are there and the cap is 320: the line (21 bytes of time, a space, 14 of text
        // and a newline: 37) needs one file gone, and one is enough.
        let logs = LogRoot::new(&root, 10_000).with_folder_cap(320);
        logs.append("a.log", "a line of text")?;
        assert!(!root.join("old.log.1").exists(), "the oldest goes first");
        assert!(root.join("newer.log.1").exists());
        assert!(root.join("newest.log.1").exists());
        assert!(root.join("a.log").exists());
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn a_folder_with_nothing_left_to_delete_refuses_the_write()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = folder("full");
        // The cap holds two lines of this size and no rotated file exists to be deleted.
        let logs = LogRoot::new(&root, 10_000).with_folder_cap(60);
        logs.append("a.log", "one")?;
        logs.append("a.log", "two")?;
        let error = logs.append("a.log", "three").err().map(|e| e.to_string());
        assert!(
            error.is_some_and(|text| text.contains("no older file left to delete")),
            "a full folder must refuse"
        );
        // What was written is still there.
        let text = std::fs::read_to_string(root.join("a.log"))?;
        assert_eq!(text.lines().count(), 2, "{text}");
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn rotation_inside_a_cap_keeps_the_folder_bounded() -> Result<(), ToolError> {
        let root = folder("bounded");
        // Files of 100 bytes at most, a folder of 300: many lines never grow it past that.
        let logs = LogRoot::new(&root, 100).with_folder_cap(300);
        for number in 0..60 {
            logs.append("a.log", &format!("line number {number}"))?;
            logs.append("b.log", &format!("line number {number}"))?;
        }
        let mut files = Vec::new();
        collect(&root, &mut files).map_err(|error| ToolError::Failed(error.to_string()))?;
        let total: u64 = files.iter().map(|file| file.size).sum();
        assert!(total <= 300, "the folder holds {total} bytes");
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn a_syslog_message_has_the_priority_the_time_and_the_text() {
        let message = syslog_message(3, "2026-12-17T10:00:00Z", "part\n7 failed");
        // local0 (16) * 8 + error (3) = 131; the byte order mark comes before the text.
        assert_eq!(
            String::from_utf8_lossy(&message),
            "<131>1 2026-12-17T10:00:00Z - visioncraft - - - \u{feff}part 7 failed"
        );
    }

    #[test]
    fn a_long_syslog_message_is_cut_at_a_character() {
        let line = "é".repeat(2000);
        let message = syslog_message(6, "2026-12-17T10:00:00Z", &line);
        assert!(message.len() <= SYSLOG_MAX);
        assert!(String::from_utf8(message).is_ok(), "never half a character");
    }

    #[test]
    fn a_syslog_server_receives_the_datagram() -> Result<(), Box<dyn std::error::Error>> {
        let server = std::net::UdpSocket::bind("127.0.0.1:0")?;
        server.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let address = server.local_addr()?;
        let syslog = Syslog::default();
        syslog.send(&address.to_string(), 5, "hello from a node")?;
        let mut buffer = [0_u8; 2048];
        let (length, _) = server.recv_from(&mut buffer)?;
        let text = String::from_utf8_lossy(&buffer[..length]).into_owned();
        assert!(text.starts_with("<133>1 20"), "{text}");
        assert!(
            text.ends_with(" - visioncraft - - - \u{feff}hello from a node"),
            "{text}"
        );
        // The same server again reuses the socket.
        syslog.send(&address.to_string(), 5, "again")?;
        let (length, _) = server.recv_from(&mut buffer)?;
        assert!(String::from_utf8_lossy(&buffer[..length]).ends_with("again"));
        Ok(())
    }

    #[test]
    fn a_bad_severity_or_server_is_refused() {
        let syslog = Syslog::default();
        assert!(syslog.send("127.0.0.1:1", 8, "x").is_err());
        assert!(syslog.send("no such host.invalid", 6, "x").is_err());
    }

    #[test]
    fn an_allowed_extra_folder_is_written_in_and_any_other_name_is_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let (root, usb) = (folder("extra-root"), folder("extra-usb"));
        let logs = LogRoot::new(&root, 10_000).with_extra_folder("usb", &usb);
        logs.append("@usb/line1/out.log", "hello")?;
        let written = std::fs::read_to_string(usb.join("line1").join("out.log"))?;
        assert!(written.ends_with(" hello\n"), "{written}");
        assert!(!root.exists(), "the log root is untouched");
        for name in [
            "@other/out.log",
            "@usb",
            "@usb/",
            "@usb/../up.log",
            "@/x.log",
        ] {
            assert!(logs.append(name, "x").is_err(), "'{name}' was accepted");
        }
        // The size cap still applies in an extra folder.
        let small = LogRoot::new(&root, 60).with_extra_folder("usb", &usb);
        for _ in 0..4 {
            small.append("@usb/big.log", "0123456789")?;
        }
        assert!(usb.join("big.log.1").exists());
        std::fs::remove_dir_all(&usb)?;
        Ok(())
    }
}
