//! The registers and coils a PLC sees, and how tag values are laid out in them.
//!
//! Each mapped tag takes a fixed number of consecutive addresses in one area: a BOOL takes one
//! coil, discrete input or register; the 8 and 16 bit integers one register; REAL and the 32 bit
//! integers two; LREAL and the 64 bit integers four. Reading or writing an address no tag is
//! mapped to is an error, as it is on a real device with no such register.

use std::collections::{BTreeMap, HashMap};

use driver_api::BoundTag;
use tool_api::{IntKind, ParamValue, PortType, Value};

/// A Modbus data area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    /// Read and write bits.
    Coil,
    /// Read-only bits.
    Discrete,
    /// Read and write 16 bit registers.
    Holding,
    /// Read-only 16 bit registers.
    Input,
}

impl Area {
    /// The area named in a mapping's address.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "coil" => Some(Self::Coil),
            "discrete input" => Some(Self::Discrete),
            "holding register" => Some(Self::Holding),
            "input register" => Some(Self::Input),
            _ => None,
        }
    }

    const fn is_bits(self) -> bool {
        matches!(self, Self::Coil | Self::Discrete)
    }

    const fn is_writable(self) -> bool {
        matches!(self, Self::Coil | Self::Holding)
    }
}

/// Why a request is refused: the Modbus exceptions that matter here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No tag is mapped there, or the area is read-only for the outside.
    Address,
    /// The value does not fit the tag's type.
    Value,
}

struct Slot {
    name: String,
    area: Area,
    start: u16,
    len: u16,
    port_type: PortType,
    writable: bool,
}

/// The data areas and the tags laid out in them.
pub struct Bank {
    bits: HashMap<(Area, u16), bool>,
    words: HashMap<(Area, u16), u16>,
    slots: Vec<Slot>,
    owner: HashMap<(Area, u16), usize>,
    pending: BTreeMap<String, Value>,
    low_word_first: bool,
}

/// How many registers a type takes, or why it cannot be shared.
fn width(port_type: &PortType) -> Result<u16, String> {
    match port_type {
        PortType::Bool => Ok(1),
        PortType::Integer(IntKind::SInt | IntKind::Int | IntKind::USInt | IntKind::UInt) => Ok(1),
        PortType::Integer(IntKind::DInt | IntKind::UDInt) | PortType::Real => Ok(2),
        PortType::Integer(IntKind::LInt | IntKind::ULInt) | PortType::LReal => Ok(4),
        other => Err(format!(
            "a tag of type {other} cannot be shared over Modbus"
        )),
    }
}

impl Bank {
    /// An empty bank. `low_word_first` is the order of the words of 32 and 64 bit values.
    pub fn new(low_word_first: bool) -> Self {
        Self {
            bits: HashMap::new(),
            words: HashMap::new(),
            slots: Vec::new(),
            owner: HashMap::new(),
            pending: BTreeMap::new(),
            low_word_first,
        }
    }

    /// Lays the tags out. Returns the problems: a tag that does not fit its address is left out.
    pub fn bind(&mut self, tags: &[BoundTag]) -> Vec<String> {
        self.bits.clear();
        self.words.clear();
        self.slots.clear();
        self.owner.clear();
        self.pending.clear();
        let mut problems = Vec::new();
        for tag in tags {
            match self.place(tag) {
                Ok(slot) => {
                    let index = self.slots.len();
                    for offset in 0..slot.len {
                        self.owner.insert((slot.area, slot.start + offset), index);
                    }
                    self.slots.push(slot);
                }
                Err(problem) => problems.push(format!("'{}': {problem}", tag.mapping.tag)),
            }
        }
        problems
    }

    fn place(&self, tag: &BoundTag) -> Result<Slot, String> {
        let area = match tag.mapping.address.get("area") {
            Some(ParamValue::Choice(name) | ParamValue::Text(name)) => {
                Area::parse(name).ok_or_else(|| format!("'{name}' is not a Modbus area"))?
            }
            _ => return Err("the address has no area".to_owned()),
        };
        let start = match tag.mapping.address.get("address") {
            Some(ParamValue::Integer(number)) => u16::try_from(*number)
                .map_err(|_| format!("{number} is not an address from 0 to 65535"))?,
            _ => return Err("the address has no number".to_owned()),
        };
        let len = if area.is_bits() {
            if tag.port_type != PortType::Bool {
                return Err("a coil or a discrete input holds a BOOL only".to_owned());
            }
            1
        } else {
            width(&tag.port_type)?
        };
        if u32::from(start) + u32::from(len) > 65_536 {
            return Err("the tag runs past address 65535".to_owned());
        }
        if tag.mapping.writable && !area.is_writable() {
            return Err("the outside cannot write this area".to_owned());
        }
        for offset in 0..len {
            if let Some(other) = self.owner.get(&(area, start + offset)) {
                return Err(format!(
                    "address {} is already used by '{}'",
                    start + offset,
                    self.slots[*other].name
                ));
            }
        }
        // `owner` is filled by the caller after the slot is accepted.
        Ok(Slot {
            name: tag.mapping.tag.clone(),
            area,
            start,
            len,
            port_type: tag.port_type.clone(),
            writable: tag.mapping.writable,
        })
    }

    /// Puts the tag values into the registers. A tag the outside has written and the runtime has
    /// not taken yet keeps what the outside wrote.
    pub fn publish(&mut self, values: &BTreeMap<String, Value>) {
        for index in 0..self.slots.len() {
            let slot = &self.slots[index];
            if self.pending.contains_key(&slot.name) {
                continue;
            }
            let Some(value) = values.get(&slot.name) else {
                continue;
            };
            if let Some(words) = encode(value, &slot.port_type, self.low_word_first) {
                let (area, start) = (slot.area, slot.start);
                if area.is_bits() {
                    self.bits
                        .insert((area, start), matches!(value, Value::Bool(true)));
                } else {
                    for (offset, word) in words.into_iter().enumerate() {
                        self.words.insert((area, start + offset as u16), word);
                    }
                }
            }
        }
    }

    /// The writes the outside made, by tag path.
    pub fn take_writes(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.pending).into_iter().collect()
    }

    fn check_range(&self, area: Area, start: u16, count: u16) -> Result<(), Refusal> {
        if count == 0 || u32::from(start) + u32::from(count) > 65_536 {
            return Err(Refusal::Address);
        }
        (0..count)
            .all(|offset| self.owner.contains_key(&(area, start + offset)))
            .then_some(())
            .ok_or(Refusal::Address)
    }

    /// Reads bits from a coil or discrete input area.
    pub fn read_bits(&self, area: Area, start: u16, count: u16) -> Result<Vec<bool>, Refusal> {
        self.check_range(area, start, count)?;
        Ok((0..count)
            .map(|offset| *self.bits.get(&(area, start + offset)).unwrap_or(&false))
            .collect())
    }

    /// Reads registers from a holding or input register area.
    pub fn read_words(&self, area: Area, start: u16, count: u16) -> Result<Vec<u16>, Refusal> {
        self.check_range(area, start, count)?;
        Ok((0..count)
            .map(|offset| *self.words.get(&(area, start + offset)).unwrap_or(&0))
            .collect())
    }

    /// The outside writes coils.
    pub fn write_bits(&mut self, start: u16, bits: &[bool]) -> Result<(), Refusal> {
        let count = u16::try_from(bits.len()).map_err(|_| Refusal::Address)?;
        self.check_range(Area::Coil, start, count)?;
        for offset in 0..count {
            let index = self.owner[&(Area::Coil, start + offset)];
            if !self.slots[index].writable {
                return Err(Refusal::Address);
            }
        }
        for (offset, bit) in bits.iter().enumerate() {
            let address = start + offset as u16;
            self.bits.insert((Area::Coil, address), *bit);
            let slot = &self.slots[self.owner[&(Area::Coil, address)]];
            self.pending.insert(slot.name.clone(), Value::Bool(*bit));
        }
        Ok(())
    }

    /// The outside writes holding registers. Nothing changes unless every value fits its tag.
    pub fn write_words(&mut self, start: u16, words: &[u16]) -> Result<(), Refusal> {
        let count = u16::try_from(words.len()).map_err(|_| Refusal::Address)?;
        self.check_range(Area::Holding, start, count)?;
        let mut touched = Vec::new();
        for offset in 0..count {
            let index = self.owner[&(Area::Holding, start + offset)];
            if !self.slots[index].writable {
                return Err(Refusal::Address);
            }
            if !touched.contains(&index) {
                touched.push(index);
            }
        }
        // Decode on a copy first, so a value that does not fit changes nothing.
        let mut staged = self.words.clone();
        for (offset, word) in words.iter().enumerate() {
            staged.insert((Area::Holding, start + offset as u16), *word);
        }
        let mut decoded = Vec::new();
        for index in touched {
            let slot = &self.slots[index];
            let registers: Vec<u16> = (0..slot.len)
                .map(|offset| *staged.get(&(slot.area, slot.start + offset)).unwrap_or(&0))
                .collect();
            let value =
                decode(&registers, &slot.port_type, self.low_word_first).ok_or(Refusal::Value)?;
            decoded.push((slot.name.clone(), value));
        }
        self.words = staged;
        self.pending.extend(decoded);
        Ok(())
    }
}

/// The registers of a value, high word first unless `low_word_first`.
fn encode(value: &Value, port_type: &PortType, low_word_first: bool) -> Option<Vec<u16>> {
    let mut words: Vec<u16> = match (value, port_type) {
        (Value::Bool(flag), PortType::Bool) => vec![u16::from(*flag)],
        (Value::Integer(integer), PortType::Integer(kind)) => {
            let bits = integer.value();
            match kind {
                IntKind::SInt | IntKind::Int => vec![(bits as i16) as u16],
                IntKind::USInt | IntKind::UInt => vec![bits as u16],
                IntKind::DInt | IntKind::UDInt => split(u64::from(bits as u32), 2),
                IntKind::LInt | IntKind::ULInt => split(bits as u64, 4),
            }
        }
        (Value::Real(number), PortType::Real) => split(u64::from(number.to_bits()), 2),
        (Value::LReal(number), PortType::LReal) => split(number.to_bits(), 4),
        _ => return None,
    };
    if low_word_first {
        words.reverse();
    }
    Some(words)
}

/// A number as `count` words, the most significant first.
fn split(bits: u64, count: usize) -> Vec<u16> {
    (0..count)
        .map(|index| (bits >> (16 * (count - 1 - index))) as u16)
        .collect()
}

/// The value in registers, or `None` when it does not fit the type.
fn decode(words: &[u16], port_type: &PortType, low_word_first: bool) -> Option<Value> {
    let mut words = words.to_vec();
    if low_word_first {
        words.reverse();
    }
    let joined = words
        .iter()
        .fold(0_u64, |all, word| (all << 16) | u64::from(*word));
    match port_type {
        PortType::Bool => match words.first()? {
            0 => Some(Value::Bool(false)),
            1 => Some(Value::Bool(true)),
            _ => None,
        },
        PortType::Integer(kind) => {
            let number = match kind {
                IntKind::SInt | IntKind::Int => i128::from(joined as u16 as i16),
                IntKind::USInt | IntKind::UInt => i128::from(joined as u16),
                IntKind::DInt => i128::from(joined as u32 as i32),
                IntKind::UDInt => i128::from(joined as u32),
                IntKind::LInt => i128::from(joined as i64),
                IntKind::ULInt => i128::from(joined),
            };
            Value::integer(*kind, number).ok()
        }
        PortType::Real => {
            let number = f32::from_bits(joined as u32);
            number.is_finite().then_some(Value::Real(number))
        }
        PortType::LReal => {
            let number = f64::from_bits(joined);
            number.is_finite().then_some(Value::LReal(number))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use driver_api::Mapping;
    use tool_api::Params;

    use super::*;

    fn tag(name: &str, port_type: PortType, area: &str, address: i64, writable: bool) -> BoundTag {
        BoundTag {
            mapping: Mapping {
                tag: name.to_owned(),
                address: Params::new()
                    .with("area", ParamValue::Choice(area.to_owned()))
                    .with("address", ParamValue::Integer(address)),
                writable,
            },
            port_type,
        }
    }

    fn dint(value: i128) -> Value {
        Value::integer(IntKind::DInt, value).unwrap_or(Value::Bool(false))
    }

    #[test]
    fn values_take_the_registers_of_their_type_with_the_chosen_word_order() {
        for (low_first, expected) in [(false, vec![0x3FC0, 0x0000]), (true, vec![0x0000, 0x3FC0])] {
            let mut bank = Bank::new(low_first);
            let problems = bank.bind(&[
                tag("Ratio", PortType::Real, "holding register", 10, false),
                tag(
                    "Count",
                    PortType::Integer(IntKind::DInt),
                    "input register",
                    0,
                    false,
                ),
            ]);
            assert!(problems.is_empty(), "{problems:?}");
            bank.publish(&BTreeMap::from([
                ("Ratio".to_owned(), Value::Real(1.5)),
                ("Count".to_owned(), dint(-2)),
            ]));
            assert_eq!(bank.read_words(Area::Holding, 10, 2), Ok(expected));
            let count = bank.read_words(Area::Input, 0, 2).unwrap_or_default();
            let mut words = count.clone();
            if low_first {
                words.reverse();
            }
            assert_eq!(words, vec![0xFFFF, 0xFFFE], "-2 as two words");
        }
    }

    #[test]
    fn only_mapped_addresses_exist_and_overlaps_and_bad_types_are_refused() {
        let mut bank = Bank::new(false);
        let problems = bank.bind(&[
            tag("A", PortType::Real, "holding register", 0, false),
            tag("B", PortType::Real, "holding register", 1, false),
            tag("C", PortType::Text, "holding register", 5, false),
            tag("D", PortType::Real, "coil", 0, false),
            tag("E", PortType::Bool, "input register", 0, true),
            tag("F", PortType::Bool, "coil", 3, true),
        ]);
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].contains("already used by 'A'"));
        assert_eq!(bank.read_words(Area::Holding, 0, 2).map(|w| w.len()), Ok(2));
        // Address 2 belongs to nobody; a range reaching it is refused whole.
        assert_eq!(bank.read_words(Area::Holding, 1, 2), Err(Refusal::Address));
        assert_eq!(bank.read_words(Area::Holding, 0, 0), Err(Refusal::Address));
        assert_eq!(bank.read_bits(Area::Coil, 3, 1), Ok(vec![false]));
        assert_eq!(bank.read_bits(Area::Coil, 4, 1), Err(Refusal::Address));
    }

    #[test]
    fn a_write_reaches_the_runtime_only_for_writable_tags_and_only_when_it_fits() {
        let mut bank = Bank::new(false);
        bank.bind(&[
            tag("Go", PortType::Bool, "coil", 0, true),
            tag(
                "Limit",
                PortType::Integer(IntKind::Int),
                "holding register",
                0,
                true,
            ),
            tag(
                "Count",
                PortType::Integer(IntKind::UInt),
                "holding register",
                1,
                false,
            ),
            tag(
                "Level",
                PortType::Integer(IntKind::SInt),
                "holding register",
                2,
                true,
            ),
        ]);
        assert_eq!(bank.write_bits(0, &[true]), Ok(()));
        assert_eq!(bank.write_words(0, &[0xFFFF]), Ok(()), "-1 as an INT");
        assert_eq!(
            bank.take_writes(),
            vec![
                ("Go".to_owned(), Value::Bool(true)),
                (
                    "Limit".to_owned(),
                    Value::integer(IntKind::Int, -1).unwrap_or(Value::Bool(false))
                ),
            ]
        );
        assert!(bank.take_writes().is_empty(), "taken once");
        // A read-only tag cannot be written, and a range that touches one changes nothing.
        assert_eq!(bank.write_words(1, &[7]), Err(Refusal::Address));
        assert_eq!(bank.write_words(0, &[5, 7]), Err(Refusal::Address));
        assert_eq!(bank.read_words(Area::Holding, 0, 1), Ok(vec![0xFFFF]));
        // 300 does not fit a SINT: refused, nothing changes.
        assert_eq!(bank.write_words(2, &[300]), Err(Refusal::Value));
        assert_eq!(bank.read_words(Area::Holding, 2, 1), Ok(vec![0]));
        assert!(bank.take_writes().is_empty());
    }

    #[test]
    fn a_value_the_outside_wrote_is_not_overwritten_before_the_runtime_takes_it() {
        let mut bank = Bank::new(false);
        bank.bind(&[tag(
            "Limit",
            PortType::Integer(IntKind::Int),
            "holding register",
            0,
            true,
        )]);
        let old = BTreeMap::from([(
            "Limit".to_owned(),
            Value::integer(IntKind::Int, 1).unwrap_or(Value::Bool(false)),
        )]);
        bank.publish(&old);
        assert_eq!(bank.write_words(0, &[9]), Ok(()));
        bank.publish(&old);
        assert_eq!(bank.read_words(Area::Holding, 0, 1), Ok(vec![9]));
        let taken = bank.take_writes();
        assert_eq!(taken.len(), 1);
        // Once taken, the runtime's value is published again.
        bank.publish(&old);
        assert_eq!(bank.read_words(Area::Holding, 0, 1), Ok(vec![1]));
    }
}
