use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tool_api::{
    Blob, Circle, Edge, Ellipse, IntKind, Integer, Line, Point, PortType, Rect, Region, Transform,
    Value,
};

use crate::id::DataTypeId;

/// What is wrong with a data type or a value of one.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TypeError {
    /// The type cannot be used for a tag, an array element or a member.
    #[error("{0} cannot be used as a data type here")]
    NotADataType(String),
    /// A user data type is not defined.
    #[error("the data type {0} is not defined")]
    UnknownType(DataTypeId),
    /// A user data type contains itself.
    #[error("the data type {0} contains itself")]
    Recursive(DataTypeId),
    /// An array has no elements or its bounds are the wrong way round.
    #[error("array bounds {lower}..{upper} are not valid")]
    ArrayBounds {
        /// First index.
        lower: i32,
        /// Last index.
        upper: i32,
    },
    /// A value does not fit the type.
    #[error("expected {expected} but got {got}")]
    WrongValue {
        /// The type that was expected.
        expected: String,
        /// The type of the value.
        got: String,
    },
    /// An array value has the wrong number of elements.
    #[error("the array needs {expected} elements, got {got}")]
    ArrayLength {
        /// Elements the bounds ask for.
        expected: usize,
        /// Elements the value has.
        got: usize,
    },
}

/// The type of a tag or of a member of a user data type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataType {
    /// An IEC elementary type (BOOL, the integers, REAL, LREAL, STRING) or one of the
    /// predefined vision types (point, line, circle, ellipse, region, transform, blob,
    /// edge).
    Scalar(PortType),
    /// An array, for example `ARRAY[0..9] OF REAL`.
    Array {
        /// The element type.
        element: Box<DataType>,
        /// First index.
        lower: i32,
        /// Last index.
        upper: i32,
    },
    /// A user-defined data type.
    Udt(DataTypeId),
}

/// One member of a user-defined data type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    /// Name of the member.
    pub name: String,
    /// Type of the member.
    pub data_type: DataType,
    /// Default value. The type's own default is used when this is empty.
    pub default: Option<Value>,
    /// A note for readers.
    pub comment: String,
}

/// A user-defined data type: a table of members, as in a Siemens PLC. It holds data only,
/// with no methods and no inheritance, and members may be arrays or other data types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserDataType {
    /// Permanent id.
    pub id: DataTypeId,
    /// Label.
    pub name: String,
    /// The members, in table order.
    pub members: Vec<Member>,
}

/// The user-defined data types of a job.
pub type UserTypes = BTreeMap<DataTypeId, UserDataType>;

fn scalar_default(port_type: &PortType) -> Option<Value> {
    let origin = Point::new(0.0, 0.0);
    let empty = Rect::axis_aligned(0.0, 0.0, 0.0, 0.0);
    Some(match port_type {
        PortType::Bool => Value::Bool(false),
        PortType::Text => Value::Text(String::new()),
        PortType::Real => Value::Real(0.0),
        PortType::LReal => Value::LReal(0.0),
        PortType::Integer(kind) => Value::Integer(Integer::new(*kind, 0).ok()?),
        PortType::Point => Value::Point(origin),
        PortType::Line => Value::Line(Line {
            a: origin,
            b: origin,
        }),
        PortType::Circle => Value::Circle(Circle {
            center: origin,
            radius: 0.0,
        }),
        PortType::Ellipse => Value::Ellipse(Ellipse {
            center: origin,
            radius_x: 0.0,
            radius_y: 0.0,
            angle_deg: 0.0,
        }),
        PortType::Region => Value::Region(Region::Rect(empty)),
        PortType::Transform => Value::Transform(Transform::identity()),
        PortType::Blob => Value::Blob(Blob {
            area: 0.0,
            center: origin,
            bounding_box: empty,
            perimeter: 0.0,
        }),
        PortType::Edge => Value::Edge(Edge {
            position: origin,
            strength: 0.0,
            rising: false,
        }),
        PortType::Overlay => Value::Overlay(Vec::new()),
        PortType::Image | PortType::List(_) | PortType::Record(_) => return None,
    })
}

impl DataType {
    /// A DINT, for example.
    pub const fn integer(kind: IntKind) -> Self {
        Self::Scalar(PortType::Integer(kind))
    }

    /// An array of `element` with the inclusive bounds `lower..=upper`.
    pub fn array(element: Self, lower: i32, upper: i32) -> Self {
        Self::Array {
            element: Box::new(element),
            lower,
            upper,
        }
    }

    fn visit(
        &self,
        types: &UserTypes,
        open: &mut BTreeSet<DataTypeId>,
    ) -> Result<PortType, TypeError> {
        match self {
            Self::Scalar(port_type) => {
                if scalar_default(port_type).is_some() {
                    Ok(port_type.clone())
                } else {
                    Err(TypeError::NotADataType(port_type.to_string()))
                }
            }
            Self::Array {
                element,
                lower,
                upper,
            } => {
                if lower > upper {
                    return Err(TypeError::ArrayBounds {
                        lower: *lower,
                        upper: *upper,
                    });
                }
                Ok(PortType::List(Box::new(element.visit(types, open)?)))
            }
            Self::Udt(id) => {
                let definition = types.get(id).ok_or(TypeError::UnknownType(*id))?;
                if !open.insert(*id) {
                    return Err(TypeError::Recursive(*id));
                }
                let mut members = BTreeMap::new();
                for member in &definition.members {
                    members.insert(member.name.clone(), member.data_type.visit(types, open)?);
                }
                open.remove(id);
                Ok(PortType::Record(members))
            }
        }
    }

    /// The type that wires and tool ports see for this data type: arrays are lists and
    /// user data types are records. Fails for types that are not allowed or not defined.
    pub fn port_type(&self, types: &UserTypes) -> Result<PortType, TypeError> {
        self.visit(types, &mut BTreeSet::new())
    }

    /// The value a tag or member of this type starts with.
    pub fn default_value(&self, types: &UserTypes) -> Result<Value, TypeError> {
        let port_type = self.port_type(types)?;
        match self {
            Self::Scalar(scalar) => {
                scalar_default(scalar).ok_or(TypeError::NotADataType(port_type.to_string()))
            }
            Self::Array {
                element,
                lower,
                upper,
            } => {
                let item = element.default_value(types)?;
                let count = usize::try_from(i64::from(*upper) - i64::from(*lower) + 1).unwrap_or(0);
                let PortType::List(item_type) = port_type else {
                    return Err(TypeError::NotADataType("array".to_owned()));
                };
                Ok(Value::list(*item_type, vec![item; count]))
            }
            Self::Udt(id) => {
                let definition = types.get(id).ok_or(TypeError::UnknownType(*id))?;
                let mut members = BTreeMap::new();
                for member in &definition.members {
                    let value = match &member.default {
                        Some(value) => value.clone(),
                        None => member.data_type.default_value(types)?,
                    };
                    members.insert(member.name.clone(), value);
                }
                Ok(Value::Record(members))
            }
        }
    }

    /// Checks that a value fits this type, including the length of arrays.
    pub fn check(&self, value: &Value, types: &UserTypes) -> Result<(), TypeError> {
        let expected = self.port_type(types)?;
        let got = value.port_type();
        if expected != got {
            return Err(TypeError::WrongValue {
                expected: expected.to_string(),
                got: got.to_string(),
            });
        }
        if let (
            Self::Array {
                lower,
                upper,
                element,
            },
            Value::List { items, .. },
        ) = (self, value)
        {
            let wanted = usize::try_from(i64::from(*upper) - i64::from(*lower) + 1).unwrap_or(0);
            if items.len() != wanted {
                return Err(TypeError::ArrayLength {
                    expected: wanted,
                    got: items.len(),
                });
            }
            for item in items {
                element.check(item, types)?;
            }
        }
        if let (Self::Udt(id), Value::Record(members)) = (self, value)
            && let Some(definition) = types.get(id)
        {
            for member in &definition.members {
                if let Some(found) = members.get(&member.name) {
                    member.data_type.check(found, types)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dint() -> DataType {
        DataType::integer(IntKind::DInt)
    }

    #[test]
    fn scalars_and_arrays_have_port_types_and_defaults() -> Result<(), TypeError> {
        let types = UserTypes::new();
        assert_eq!(dint().port_type(&types)?, PortType::Integer(IntKind::DInt));
        let array = DataType::array(DataType::Scalar(PortType::Real), 0, 9);
        assert_eq!(
            array.port_type(&types)?,
            PortType::List(Box::new(PortType::Real))
        );
        let Value::List { items, .. } = array.default_value(&types)? else {
            return Err(TypeError::NotADataType("list".to_owned()));
        };
        assert_eq!(items.len(), 10);
        Ok(())
    }

    #[test]
    fn images_and_bad_bounds_are_not_data_types() {
        let types = UserTypes::new();
        assert!(DataType::Scalar(PortType::Image).port_type(&types).is_err());
        assert!(DataType::array(dint(), 5, 1).port_type(&types).is_err());
    }

    #[test]
    fn check_catches_wrong_types_and_lengths() -> Result<(), TypeError> {
        let types = UserTypes::new();
        let array = DataType::array(DataType::Scalar(PortType::Bool), 1, 3);
        let good = array.default_value(&types)?;
        assert!(array.check(&good, &types).is_ok());
        let short = Value::list(PortType::Bool, vec![Value::Bool(true)]);
        assert!(matches!(
            array.check(&short, &types),
            Err(TypeError::ArrayLength { .. })
        ));
        assert!(matches!(
            array.check(&Value::Bool(true), &types),
            Err(TypeError::WrongValue { .. })
        ));
        Ok(())
    }

    #[test]
    fn user_types_nest_and_become_records() -> Result<(), TypeError> {
        let inner = UserDataType {
            id: DataTypeId::new(),
            name: "Limits".to_owned(),
            members: vec![Member {
                name: "low".to_owned(),
                data_type: DataType::Scalar(PortType::Real),
                default: Some(Value::Real(1.5)),
                comment: String::new(),
            }],
        };
        let outer = UserDataType {
            id: DataTypeId::new(),
            name: "Recipe".to_owned(),
            members: vec![
                Member {
                    name: "limits".to_owned(),
                    data_type: DataType::Udt(inner.id),
                    default: None,
                    comment: String::new(),
                },
                Member {
                    name: "count".to_owned(),
                    data_type: dint(),
                    default: None,
                    comment: String::new(),
                },
            ],
        };
        let outer_id = outer.id;
        let types = UserTypes::from([(inner.id, inner), (outer.id, outer)]);
        let recipe = DataType::Udt(outer_id);
        assert_eq!(
            recipe.port_type(&types)?.to_string(),
            "record{count: DINT, limits: record{low: REAL}}"
        );
        let value = recipe.default_value(&types)?;
        assert!(recipe.check(&value, &types).is_ok());
        let Value::Record(members) = &value else {
            return Err(TypeError::NotADataType("record".to_owned()));
        };
        assert_eq!(
            members
                .get("limits")
                .map(Value::port_type)
                .map(|t| t.to_string()),
            Some("record{low: REAL}".to_owned())
        );
        Ok(())
    }

    #[test]
    fn a_type_that_contains_itself_is_an_error() {
        let id = DataTypeId::new();
        let looped = UserDataType {
            id,
            name: "Loop".to_owned(),
            members: vec![Member {
                name: "again".to_owned(),
                data_type: DataType::Udt(id),
                default: None,
                comment: String::new(),
            }],
        };
        let types = UserTypes::from([(id, looped)]);
        assert_eq!(
            DataType::Udt(id).port_type(&types),
            Err(TypeError::Recursive(id))
        );
        assert!(DataType::Udt(DataTypeId::new()).port_type(&types).is_err());
    }
}
