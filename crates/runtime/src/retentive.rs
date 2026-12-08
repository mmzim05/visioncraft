//! Retentive tag values on disk, so they survive a restart.
//!
//! The file holds each retentive tag's id, its path and its value. A tag is found again by its
//! id, or when the program was rebuilt and ids changed, by its path.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tool_api::Value;
use visioncore::{Job, TagId};

#[derive(Serialize, Deserialize)]
struct Entry {
    id: TagId,
    path: String,
    value: Value,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    tags: Vec<Entry>,
}

/// Writes the retentive values of `job`'s tags. The file is replaced in one step, so a crash in
/// the middle leaves the old one.
pub(crate) fn save(path: &Path, job: &Job, values: &BTreeMap<TagId, Value>) -> std::io::Result<()> {
    let file = File {
        tags: job
            .tags
            .all()
            .filter(|tag| tag.retentive)
            .filter_map(|tag| {
                values.get(&tag.id).map(|value| Entry {
                    id: tag.id,
                    path: job.tags.path(tag),
                    value: value.clone(),
                })
            })
            .collect(),
    };
    let text = serde_json::to_string(&file).map_err(std::io::Error::other)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

/// The saved values that belong to retentive tags of `job`. A missing or unreadable file gives
/// none: the tags start from their initial values.
pub(crate) fn load(path: &Path, job: &Job) -> BTreeMap<TagId, Value> {
    let Ok(text) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(file) = serde_json::from_str::<File>(&text) else {
        return BTreeMap::new();
    };
    job.tags
        .all()
        .filter(|tag| tag.retentive)
        .filter_map(|tag| {
            let path = job.tags.path(tag);
            file.tags
                .iter()
                .find(|entry| entry.id == tag.id)
                .or_else(|| file.tags.iter().find(|entry| entry.path == path))
                .filter(|entry| tag.data_type.check(&entry.value, &job.types).is_ok())
                .map(|entry| (tag.id, entry.value.clone()))
        })
        .collect()
}
