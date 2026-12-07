use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;
use uuid::Uuid;

/// Marks the ids of nodes.
pub enum NodeMark {}
/// Marks the ids of tags.
pub enum TagMark {}
/// Marks the ids of function blocks.
pub enum BlockMark {}
/// Marks the ids of data types.
pub enum DataTypeMark {}
/// Marks the ids of HMI screens.
pub enum ScreenMark {}

/// Marks the ids of tag folders.
pub enum FolderMark {}

/// The id of a node.
pub type NodeId = Id<NodeMark>;
/// The id of a tag.
pub type TagId = Id<TagMark>;
/// The id of a function block.
pub type BlockId = Id<BlockMark>;
/// The id of a tag folder.
pub type FolderId = Id<FolderMark>;
/// The id of a user-defined data type.
pub type DataTypeId = Id<DataTypeMark>;
/// The id of an HMI screen.
pub type ScreenId = Id<ScreenMark>;

/// A permanent generated id.
///
/// The program, wires and screens refer to things by id and the name is only a label,
/// so renaming never breaks a reference. The type parameter stops a tag id from being
/// used where a node id is expected.
pub struct Id<Mark> {
    uuid: Uuid,
    mark: PhantomData<fn() -> Mark>,
}

/// An id that could not be read from text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("'{0}' is not a valid id")]
pub struct IdError(String);

impl<Mark> Id<Mark> {
    /// A new random id.
    pub fn new() -> Self {
        Self::from_uuid(Uuid::new_v4())
    }

    /// An id with a fixed value, for things every job has, such as the System tags.
    pub const fn from_u128(value: u128) -> Self {
        Self::from_uuid(Uuid::from_u128(value))
    }

    const fn from_uuid(uuid: Uuid) -> Self {
        Self {
            uuid,
            mark: PhantomData,
        }
    }
}

impl<Mark> Default for Id<Mark> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Mark> Clone for Id<Mark> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Mark> Copy for Id<Mark> {}

impl<Mark> PartialEq for Id<Mark> {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
    }
}

impl<Mark> Eq for Id<Mark> {}

impl<Mark> PartialOrd for Id<Mark> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<Mark> Ord for Id<Mark> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.uuid.cmp(&other.uuid)
    }
}

impl<Mark> Hash for Id<Mark> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.uuid.hash(state);
    }
}

impl<Mark> fmt::Display for Id<Mark> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.uuid.hyphenated())
    }
}

impl<Mark> fmt::Debug for Id<Mark> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Id({self})")
    }
}

impl<Mark> FromStr for Id<Mark> {
    type Err = IdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(text)
            .map(Self::from_uuid)
            .map_err(|_| IdError(text.to_owned()))
    }
}

impl<Mark> Serialize for Id<Mark> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de, Mark> Deserialize<'de> for Id<Mark> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_round_trip_through_text() -> Result<(), IdError> {
        let first = NodeId::new();
        let second = NodeId::new();
        assert_ne!(first, second);
        assert_eq!(first.to_string().parse::<NodeId>()?, first);
        Ok(())
    }

    #[test]
    fn bad_text_is_an_error() {
        assert!("not-an-id".parse::<TagId>().is_err());
    }

    #[test]
    fn ids_round_trip_through_json() -> Result<(), serde_json::Error> {
        let id = BlockId::new();
        let json = serde_json::to_string(&id)?;
        assert_eq!(serde_json::from_str::<BlockId>(&json)?, id);
        Ok(())
    }
}
