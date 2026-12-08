use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tool_api::{IntKind, PortType, Value};

use crate::executor::{ScanSummary, TagSnapshot};
use crate::id::{FolderId, TagId};
use crate::types::{DataType, TypeError, UserTypes};

/// A folder in the tag table. Folders can nest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagFolder {
    /// Permanent id.
    pub id: FolderId,
    /// Label.
    pub name: String,
    /// The folder this one sits in, `None` for the top level.
    pub parent: Option<FolderId>,
}

/// A named, typed value shared by the whole program.
///
/// The program refers to a tag by its id, so renaming a tag breaks nothing inside the
/// program. A runtime's address mappings are keyed by name, so the program stays portable.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    /// Permanent id.
    pub id: TagId,
    /// Label.
    pub name: String,
    /// The folder the tag sits in, `None` for the top level.
    pub folder: Option<FolderId>,
    /// The type of the value.
    pub data_type: DataType,
    /// Whether the value survives a restart or a new deploy.
    pub retentive: bool,
    /// The starting value. The type's default is used when this is empty.
    pub initial: Option<Value>,
    /// A note for readers.
    pub comment: String,
}

/// The tags of a job.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TagTable {
    /// The user's folders.
    pub folders: BTreeMap<FolderId, TagFolder>,
    /// The user's tags. The System tags are built in and not listed here.
    pub tags: BTreeMap<TagId, Tag>,
}

/// The built-in System tags. They exist in every job with these fixed ids.
pub mod system {
    use crate::id::{FolderId, TagId};

    /// The built-in folder that holds the System tags.
    pub const FOLDER: FolderId = FolderId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0000);
    /// BOOL: flips about once a second, on a timer of its own and not with the scans, so a PLC can
    /// see that the runtime is alive even when scans are far apart.
    pub const HEARTBEAT: TagId = TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0001);
    /// BOOL: the last scan had a failed node.
    pub const FAULT: TagId = TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0002);
    /// UDINT: the number of scans in which a node failed.
    pub const FAILED_SCANS: TagId = TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0003);
    /// STRING: the name of the first node that failed in the last scan.
    pub const FIRST_FAILED_NODE: TagId =
        TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0004);
    /// STRING: the message of that failure.
    pub const FIRST_FAILED_MESSAGE: TagId =
        TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0005);
    /// UDINT: triggers that arrived while a scan was running and were dropped.
    pub const MISSED_TRIGGERS: TagId = TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0006);
    /// STRING: a PLC, a script or the studio writes a program name here to switch programs.
    pub const PROGRAM_REQUEST: TagId = TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0007);
}

fn system_tags() -> &'static BTreeMap<TagId, Tag> {
    static TAGS: OnceLock<BTreeMap<TagId, Tag>> = OnceLock::new();
    TAGS.get_or_init(|| {
        let make = |id: TagId, name: &str, port_type: PortType, comment: &str| Tag {
            id,
            name: name.to_owned(),
            folder: Some(system::FOLDER),
            data_type: DataType::Scalar(port_type),
            retentive: false,
            initial: None,
            comment: comment.to_owned(),
        };
        let udint = PortType::Integer(IntKind::UDInt);
        [
            make(
                system::HEARTBEAT,
                "Heartbeat",
                PortType::Bool,
                "Flips about once a second, independent of the scans.",
            ),
            make(
                system::FAULT,
                "Fault",
                PortType::Bool,
                "The last scan had a failed node.",
            ),
            make(
                system::FAILED_SCANS,
                "FailedScans",
                udint.clone(),
                "Scans with a failed node.",
            ),
            make(
                system::FIRST_FAILED_NODE,
                "FirstFailedNode",
                PortType::Text,
                "Name of the first failed node.",
            ),
            make(
                system::FIRST_FAILED_MESSAGE,
                "FirstFailedMessage",
                PortType::Text,
                "Message of that failure.",
            ),
            make(
                system::MISSED_TRIGGERS,
                "MissedTriggers",
                udint,
                "Triggers dropped during a scan.",
            ),
            make(
                system::PROGRAM_REQUEST,
                "ProgramRequest",
                PortType::Text,
                "Write a program name to switch programs.",
            ),
        ]
        .into_iter()
        .map(|tag| (tag.id, tag))
        .collect()
    })
}

impl TagTable {
    /// The tag with this id: a user tag, or one of the System tags.
    pub fn get(&self, id: &TagId) -> Option<&Tag> {
        self.tags.get(id).or_else(|| system_tags().get(id))
    }

    /// Every tag, the user's first and the System tags after.
    pub fn all(&self) -> impl Iterator<Item = &Tag> {
        self.tags.values().chain(system_tags().values())
    }

    /// The tag's path, such as `Cell/Station1/Count`.
    pub fn path(&self, tag: &Tag) -> String {
        let mut names = vec![tag.name.as_str()];
        let mut folder = tag.folder;
        let mut guard = 0;
        while let Some(id) = folder {
            guard += 1;
            let name = if id == system::FOLDER {
                Some(("System", None))
            } else {
                self.folders
                    .get(&id)
                    .map(|found| (found.name.as_str(), found.parent))
            };
            let Some((name, parent)) = name else { break };
            names.push(name);
            folder = parent;
            if guard > 64 {
                break;
            }
        }
        names.reverse();
        names.join("/")
    }

    /// Checks the table itself: names, folders and the types and starting values of tags.
    pub fn problems(&self, types: &UserTypes) -> Vec<String> {
        let mut problems = Vec::new();
        for (id, folder) in &self.folders {
            if folder.name.is_empty() || folder.name == "System" && folder.parent.is_none() {
                problems.push(format!("folder name '{}' is not allowed", folder.name));
            }
            if folder
                .parent
                .is_some_and(|parent| !self.folders.contains_key(&parent))
            {
                problems.push(format!(
                    "folder '{}' sits in a folder that does not exist",
                    folder.name
                ));
            }
            let mut seen = BTreeSet::from([*id]);
            let mut next = folder.parent;
            while let Some(parent) = next {
                if !seen.insert(parent) {
                    problems.push(format!("folder '{}' is inside itself", folder.name));
                    break;
                }
                next = self.folders.get(&parent).and_then(|found| found.parent);
            }
        }
        let mut names = BTreeSet::new();
        for tag in self.tags.values() {
            if tag.name.is_empty() {
                problems.push("a tag has no name".to_owned());
            }
            if tag
                .folder
                .is_some_and(|folder| !self.folders.contains_key(&folder))
            {
                problems.push(format!(
                    "tag '{}' sits in a folder that does not exist",
                    tag.name
                ));
            }
            if !names.insert((tag.folder, tag.name.as_str())) {
                problems.push(format!(
                    "tag '{}' is defined twice in one folder",
                    self.path(tag)
                ));
            }
            if let Err(error) = tag.data_type.port_type(types) {
                problems.push(format!("tag '{}': {error}", self.path(tag)));
            } else if let Some(initial) = &tag.initial
                && let Err(error) = tag.data_type.check(initial, types)
            {
                problems.push(format!("tag '{}' starting value: {error}", self.path(tag)));
            }
        }
        problems
    }
}

/// A tag value that could not be stored.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    /// No tag has this id.
    #[error("no tag {0}")]
    UnknownTag(TagId),
    /// The value does not fit the tag's type.
    #[error("tag {0}: {1}")]
    Type(TagId, TypeError),
}

/// The live values of a job's tags.
///
/// A scan reads a snapshot at its start. Its writes are applied together at its end, as
/// in a PLC scan cycle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagStore {
    values: TagSnapshot,
}

impl TagStore {
    /// A store with every tag at its starting value.
    pub fn new(table: &TagTable, types: &UserTypes) -> Self {
        let mut values = TagSnapshot::new();
        for tag in table.all() {
            let start = match &tag.initial {
                Some(value) => Ok(value.clone()),
                None => tag.data_type.default_value(types),
            };
            if let Ok(value) = start {
                values.insert(tag.id, value);
            }
        }
        Self { values }
    }

    /// The values a scan reads.
    pub const fn snapshot(&self) -> &TagSnapshot {
        &self.values
    }

    /// The value of one tag.
    pub fn get(&self, id: &TagId) -> Option<&Value> {
        self.values.get(id)
    }

    /// Sets a tag. Fails when the tag does not exist or the value does not fit its type.
    pub fn set(
        &mut self,
        table: &TagTable,
        types: &UserTypes,
        id: TagId,
        value: Value,
    ) -> Result<(), StoreError> {
        let tag = table.get(&id).ok_or(StoreError::UnknownTag(id))?;
        tag.data_type
            .check(&value, types)
            .map_err(|error| StoreError::Type(id, error))?;
        self.values.insert(id, value);
        Ok(())
    }

    /// Puts back values that survived a restart or a deploy (see [`carry_over`]).
    pub fn restore(&mut self, kept: TagSnapshot) {
        self.values.extend(kept);
    }

    /// The values of the retentive tags, to save across a restart.
    pub fn retentive_values(&self, table: &TagTable) -> TagSnapshot {
        table
            .all()
            .filter(|tag| tag.retentive)
            .filter_map(|tag| {
                self.values
                    .get(&tag.id)
                    .map(|value| (tag.id, value.clone()))
            })
            .collect()
    }

    /// Publishes the end of a scan: applies the tag writes together and updates the
    /// System tags. Returns the writes that were refused.
    pub fn end_scan(
        &mut self,
        table: &TagTable,
        types: &UserTypes,
        summary: &ScanSummary,
    ) -> Vec<StoreError> {
        let refused: Vec<StoreError> = summary
            .writes
            .iter()
            .filter_map(|(id, value)| self.set(table, types, *id, value.clone()).err())
            .collect();
        let failed = summary.failed_nodes > 0;
        self.values.insert(system::FAULT, Value::Bool(failed));
        let (name, message) = summary.first_failure.clone().unwrap_or_default();
        self.values
            .insert(system::FIRST_FAILED_NODE, Value::Text(name));
        self.values
            .insert(system::FIRST_FAILED_MESSAGE, Value::Text(message));
        if failed {
            self.count_up(system::FAILED_SCANS);
        }
        refused
    }

    /// Flips the heartbeat. The runtime calls this about once a second, on its own timer, so a
    /// PLC sees that the runtime is alive even when scans are far apart.
    pub fn beat(&mut self) {
        let beat = matches!(self.values.get(&system::HEARTBEAT), Some(Value::Bool(true)));
        self.values.insert(system::HEARTBEAT, Value::Bool(!beat));
    }

    /// Counts a trigger that arrived during a scan and was dropped.
    pub fn count_missed_trigger(&mut self) {
        self.count_up(system::MISSED_TRIGGERS);
    }

    fn count_up(&mut self, id: TagId) {
        let next = match self.values.get(&id) {
            Some(Value::Integer(integer)) => integer.value().saturating_add(1),
            _ => 1,
        };
        if let Ok(value) = Value::integer(IntKind::UDInt, next) {
            self.values.insert(id, value);
        }
    }
}

/// Finds the retentive values to keep when a new version of a job is deployed.
///
/// A value is kept by tag id. A tag whose id is new falls back to the old tag with the
/// same path and the same type, so a program that was rebuilt keeps its counters.
pub fn carry_over(
    old_table: &TagTable,
    old_types: &UserTypes,
    old_values: &TagSnapshot,
    new_table: &TagTable,
    new_types: &UserTypes,
) -> TagSnapshot {
    let mut kept = TagSnapshot::new();
    for tag in new_table.tags.values().filter(|tag| tag.retentive) {
        let Ok(new_type) = tag.data_type.port_type(new_types) else {
            continue;
        };
        let by_id = old_table.get(&tag.id);
        let by_name = || {
            let path = new_table.path(tag);
            old_table
                .tags
                .values()
                .find(|old| old.retentive && old_table.path(old) == path)
        };
        let Some(old) = by_id.or_else(by_name) else {
            continue;
        };
        if old.data_type.port_type(old_types).as_ref() != Ok(&new_type) {
            continue;
        }
        if let Some(value) = old_values.get(&old.id) {
            kept.insert(tag.id, value.clone());
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str, data_type: DataType, retentive: bool) -> Tag {
        Tag {
            id: TagId::new(),
            name: name.to_owned(),
            folder: None,
            data_type,
            retentive,
            initial: None,
            comment: String::new(),
        }
    }

    fn table_with(tags: Vec<Tag>) -> TagTable {
        let mut table = TagTable::default();
        for tag in tags {
            table.tags.insert(tag.id, tag);
        }
        table
    }

    #[test]
    fn system_tags_exist_with_fixed_ids() {
        let table = TagTable::default();
        let heartbeat = table.get(&system::HEARTBEAT);
        assert_eq!(
            heartbeat.map(|tag| table.path(tag)),
            Some("System/Heartbeat".to_owned())
        );
        assert!(table.all().count() >= 7);
        assert_eq!(
            system::HEARTBEAT,
            TagId::from_u128(0x5359_5354_454d_0000_0000_0000_0000_0001)
        );
    }

    #[test]
    fn the_store_starts_with_defaults_and_checks_types() {
        let count = tag("Count", DataType::integer(IntKind::DInt), false);
        let id = count.id;
        let table = table_with(vec![count]);
        let types = UserTypes::new();
        let mut store = TagStore::new(&table, &types);
        assert_eq!(
            store.get(&id),
            Value::integer(IntKind::DInt, 0).ok().as_ref()
        );
        assert!(store.set(&table, &types, id, Value::Bool(true)).is_err());
        assert!(
            store
                .set(&table, &types, TagId::new(), Value::Bool(true))
                .is_err()
        );
        assert!(
            Value::integer(IntKind::DInt, 7)
                .is_ok_and(|seven| store.set(&table, &types, id, seven).is_ok())
        );
    }

    #[test]
    fn table_problems_are_reported() {
        let mut first = tag("A", DataType::integer(IntKind::DInt), false);
        first.initial = Some(Value::Bool(true));
        let second = tag("A", DataType::Scalar(PortType::Image), false);
        let mut third = tag("B", DataType::integer(IntKind::Int), false);
        third.folder = Some(FolderId::new());
        let table = table_with(vec![first, second, third]);
        let problems = table.problems(&UserTypes::new());
        assert!(
            problems.iter().any(|p| p.contains("defined twice")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("starting value")),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("folder that does not exist")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("cannot be used")),
            "{problems:?}"
        );
    }

    #[test]
    fn retentive_values_carry_over_by_id_then_by_path() {
        let types = UserTypes::new();
        let kept = tag("Count", DataType::integer(IntKind::DInt), true);
        let rebuilt_old = tag("Total", DataType::integer(IntKind::DInt), true);
        let not_retentive = tag("Temp", DataType::integer(IntKind::DInt), false);
        let old_table = table_with(vec![
            kept.clone(),
            rebuilt_old.clone(),
            not_retentive.clone(),
        ]);
        let mut old_values = TagStore::new(&old_table, &types);
        for (id, number) in [(kept.id, 5), (rebuilt_old.id, 9), (not_retentive.id, 3)] {
            let value = Value::integer(IntKind::DInt, number);
            assert!(value.is_ok_and(|value| old_values.set(&old_table, &types, id, value).is_ok()));
        }
        // The new table keeps `Count` by id, recreates `Total` with a new id, and changes
        // the type of a tag that used to be a counter.
        let mut renamed_total = tag("Total", DataType::integer(IntKind::DInt), true);
        renamed_total.id = TagId::new();
        let new_table = table_with(vec![
            kept.clone(),
            renamed_total.clone(),
            not_retentive.clone(),
        ]);
        let saved = old_values.retentive_values(&old_table);
        let carried = carry_over(&old_table, &types, &saved, &new_table, &types);
        assert_eq!(
            carried.get(&kept.id),
            Value::integer(IntKind::DInt, 5).ok().as_ref()
        );
        assert_eq!(
            carried.get(&renamed_total.id),
            Value::integer(IntKind::DInt, 9).ok().as_ref()
        );
        assert!(!carried.contains_key(&not_retentive.id));

        let mut changed = kept;
        changed.data_type = DataType::Scalar(PortType::LReal);
        let retyped = table_with(vec![changed.clone()]);
        assert!(carry_over(&old_table, &types, &saved, &retyped, &types).is_empty());
    }
}
