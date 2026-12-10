//! Names of data types.

use super::*;

/// The name of a tag's type as the tag table shows it, with the names of user data types.
#[must_use]
pub fn type_name_in(data_type: &DataType, types: &visioncore::UserTypes) -> String {
    match data_type {
        DataType::Scalar(port) => port.to_string(),
        DataType::Array {
            element,
            lower,
            upper,
        } => format!(
            "ARRAY[{lower}..{upper}] OF {}",
            type_name_in(element, types)
        ),
        DataType::Udt(id) => types
            .get(id)
            .map_or_else(|| "unknown type".to_owned(), |found| found.name.clone()),
    }
}

/// Whether a type is, or holds in an array, the user data type `id`.
pub(super) fn mentions(data_type: &DataType, id: visioncore::DataTypeId) -> bool {
    match data_type {
        DataType::Scalar(_) => false,
        DataType::Array { element, .. } => mentions(element, id),
        DataType::Udt(other) => *other == id,
    }
}
