//! Tag values as OPC UA variants and back.

use opcua::types::{DataTypeId, Variant};
use tool_api::{IntKind, PortType, Value};

/// The OPC UA data type of a tag type and a starting value, or `None` when the type cannot be
/// shared.
pub fn start_of(port_type: &PortType) -> Option<(DataTypeId, Variant)> {
    Some(match port_type {
        PortType::Bool => (DataTypeId::Boolean, Variant::from(false)),
        PortType::Integer(IntKind::SInt) => (DataTypeId::SByte, Variant::from(0_i8)),
        PortType::Integer(IntKind::Int) => (DataTypeId::Int16, Variant::from(0_i16)),
        PortType::Integer(IntKind::DInt) => (DataTypeId::Int32, Variant::from(0_i32)),
        PortType::Integer(IntKind::LInt) => (DataTypeId::Int64, Variant::from(0_i64)),
        PortType::Integer(IntKind::USInt) => (DataTypeId::Byte, Variant::from(0_u8)),
        PortType::Integer(IntKind::UInt) => (DataTypeId::UInt16, Variant::from(0_u16)),
        PortType::Integer(IntKind::UDInt) => (DataTypeId::UInt32, Variant::from(0_u32)),
        PortType::Integer(IntKind::ULInt) => (DataTypeId::UInt64, Variant::from(0_u64)),
        PortType::Real => (DataTypeId::Float, Variant::from(0.0_f32)),
        PortType::LReal => (DataTypeId::Double, Variant::from(0.0_f64)),
        PortType::Text => (DataTypeId::String, Variant::from("")),
        _ => return None,
    })
}

/// A tag value as a variant.
pub fn to_variant(value: &Value) -> Variant {
    match value {
        Value::Bool(flag) => Variant::from(*flag),
        Value::Real(number) => Variant::from(*number),
        Value::LReal(number) => Variant::from(*number),
        Value::Text(text) => Variant::from(text.as_str()),
        Value::Integer(integer) => {
            let number = integer.value();
            match integer.kind() {
                IntKind::SInt => Variant::from(number as i8),
                IntKind::Int => Variant::from(number as i16),
                IntKind::DInt => Variant::from(number as i32),
                IntKind::LInt => Variant::from(number as i64),
                IntKind::USInt => Variant::from(number as u8),
                IntKind::UInt => Variant::from(number as u16),
                IntKind::UDInt => Variant::from(number as u32),
                IntKind::ULInt => Variant::from(number as u64),
            }
        }
        _ => Variant::Empty,
    }
}

/// A variant a client wrote as a tag value, or `None` when it is not of the tag's type.
pub fn from_variant(variant: &Variant, port_type: &PortType) -> Option<Value> {
    let integer = |kind: IntKind, number: i128| Value::integer(kind, number).ok();
    match (variant, port_type) {
        (Variant::Boolean(flag), PortType::Bool) => Some(Value::Bool(*flag)),
        (Variant::SByte(n), PortType::Integer(IntKind::SInt)) => {
            integer(IntKind::SInt, i128::from(*n))
        }
        (Variant::Int16(n), PortType::Integer(IntKind::Int)) => {
            integer(IntKind::Int, i128::from(*n))
        }
        (Variant::Int32(n), PortType::Integer(IntKind::DInt)) => {
            integer(IntKind::DInt, i128::from(*n))
        }
        (Variant::Int64(n), PortType::Integer(IntKind::LInt)) => {
            integer(IntKind::LInt, i128::from(*n))
        }
        (Variant::Byte(n), PortType::Integer(IntKind::USInt)) => {
            integer(IntKind::USInt, i128::from(*n))
        }
        (Variant::UInt16(n), PortType::Integer(IntKind::UInt)) => {
            integer(IntKind::UInt, i128::from(*n))
        }
        (Variant::UInt32(n), PortType::Integer(IntKind::UDInt)) => {
            integer(IntKind::UDInt, i128::from(*n))
        }
        (Variant::UInt64(n), PortType::Integer(IntKind::ULInt)) => {
            integer(IntKind::ULInt, i128::from(*n))
        }
        (Variant::Float(n), PortType::Real) if n.is_finite() => Some(Value::Real(*n)),
        (Variant::Double(n), PortType::LReal) if n.is_finite() => Some(Value::LReal(*n)),
        (Variant::String(text), PortType::Text) => Some(Value::Text(text.as_ref().to_owned())),
        _ => None,
    }
}
