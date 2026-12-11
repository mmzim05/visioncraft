//! Reading and writing the small JSON files the studio keeps its settings in.

use std::path::Path;

use serde::{Serialize, de::DeserializeOwned};

/// What `file` holds; the default when there is no file or it cannot be read.
pub(crate) fn load<T: DeserializeOwned + Default>(file: &Path) -> T {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes `value` to `file`, making its folder.
pub(crate) fn save<T: Serialize>(file: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    std::fs::write(file, text)
}
