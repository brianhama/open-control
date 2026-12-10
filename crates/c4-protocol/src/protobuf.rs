//! Protobuf wire support for the C4MessagePBuf/ResponsePBuf wrappers.
//! Unknown fields and unknown response-format values remain represented.
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("protobuf message exceeds {0} bytes")]
    TooLarge(usize),
    #[error("protobuf has more than {0} fields")]
    TooManyFields(usize),
    #[error("truncated protobuf field")]
    Truncated,
    #[error("protobuf varint overflows u64")]
    VarintOverflow,
    #[error("invalid protobuf field number")]
    InvalidField,
    #[error("protobuf wire type {0} is not supported")]
    WireType(u8),
    #[error("protobuf string is not UTF-8")]
    Utf8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireValue {
    Varint(u64),
    Fixed64([u8; 8]),
    Bytes(Vec<u8>),
    Fixed32([u8; 4]),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub number: u32,
    pub value: WireValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WireMessage {
    pub fields: Vec<Field>,
}

fn read_varint(bytes: &[u8], position: &mut usize) -> Result<u64, ProtoError> {
    let mut value = 0;
    for shift in (0..70).step_by(7) {
        let b = *bytes.get(*position).ok_or(ProtoError::Truncated)?;
        *position += 1;
        if shift == 63 && b > 1 {
            return Err(ProtoError::VarintOverflow);
        }
        value |= u64::from(b & 127) << shift;
        if b < 128 {
            return Ok(value);
        }
    }
    Err(ProtoError::VarintOverflow)
}

fn write_varint(mut value: u64, output: &mut Vec<u8>) {
    while value >= 128 {
        output.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    output.push(value as u8);
}

impl WireMessage {
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, ProtoError> {
        if bytes.len() > max_bytes {
            return Err(ProtoError::TooLarge(max_bytes));
        }
        let mut position = 0;
        let mut fields = vec![];
        while position < bytes.len() {
            if fields.len() == 100_000 {
                return Err(ProtoError::TooManyFields(100_000));
            }
            let key = read_varint(bytes, &mut position)?;
            let number = key >> 3;
            if number == 0 || number > 0x1fff_ffff {
                return Err(ProtoError::InvalidField);
            }
            let value = match (key & 7) as u8 {
                0 => WireValue::Varint(read_varint(bytes, &mut position)?),
                1 => {
                    let end = position.checked_add(8).ok_or(ProtoError::Truncated)?;
                    let value = bytes.get(position..end).ok_or(ProtoError::Truncated)?;
                    position = end;
                    WireValue::Fixed64(value.try_into().expect("length is eight"))
                }
                2 => {
                    let length = usize::try_from(read_varint(bytes, &mut position)?)
                        .map_err(|_| ProtoError::Truncated)?;
                    let end = position.checked_add(length).ok_or(ProtoError::Truncated)?;
                    let value = bytes.get(position..end).ok_or(ProtoError::Truncated)?;
                    position = end;
                    WireValue::Bytes(value.into())
                }
                5 => {
                    let end = position.checked_add(4).ok_or(ProtoError::Truncated)?;
                    let value = bytes.get(position..end).ok_or(ProtoError::Truncated)?;
                    position = end;
                    WireValue::Fixed32(value.try_into().expect("length is four"))
                }
                kind => return Err(ProtoError::WireType(kind)),
            };
            fields.push(Field {
                number: number as u32,
                value,
            });
        }
        Ok(Self { fields })
    }

    pub fn encode(&self, max_bytes: usize) -> Result<Vec<u8>, ProtoError> {
        let mut bytes = Vec::new();
        for field in &self.fields {
            if field.number == 0 || field.number > 0x1fff_ffff {
                return Err(ProtoError::InvalidField);
            }
            let kind = match field.value {
                WireValue::Varint(_) => 0,
                WireValue::Fixed64(_) => 1,
                WireValue::Bytes(_) => 2,
                WireValue::Fixed32(_) => 5,
            };
            write_varint((u64::from(field.number) << 3) | kind, &mut bytes);
            match &field.value {
                WireValue::Varint(value) => write_varint(*value, &mut bytes),
                WireValue::Fixed64(value) => bytes.extend(value),
                WireValue::Fixed32(value) => bytes.extend(value),
                WireValue::Bytes(value) => {
                    if value.len() > max_bytes.saturating_sub(bytes.len()) {
                        return Err(ProtoError::TooLarge(max_bytes));
                    }
                    write_varint(value.len() as u64, &mut bytes);
                    bytes.extend(value);
                }
            }
            if bytes.len() > max_bytes {
                return Err(ProtoError::TooLarge(max_bytes));
            }
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct C4MessagePBuf {
    pub xml: String,
    pub unknown_fields: Vec<Field>,
}

impl C4MessagePBuf {
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, ProtoError> {
        let mut result = Self::default();
        for field in WireMessage::decode(bytes, max_bytes)?.fields {
            if let (1, WireValue::Bytes(value)) = (&field.number, &field.value) {
                result.xml = std::str::from_utf8(value)
                    .map_err(|_| ProtoError::Utf8)?
                    .into();
            } else {
                result.unknown_fields.push(field);
            }
        }
        Ok(result)
    }
    pub fn encode(&self, max_bytes: usize) -> Result<Vec<u8>, ProtoError> {
        let mut fields = Vec::new();
        if !self.xml.is_empty() {
            fields.push(Field {
                number: 1,
                value: WireValue::Bytes(self.xml.as_bytes().into()),
            });
        }

        fields.extend(self.unknown_fields.iter().cloned());
        WireMessage { fields }.encode(max_bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResponsePBuf {
    /// enum: XML=0, JSON=1. Other values are deliberately preserved.
    pub format: i32,
    pub xml: String,
    pub unknown_fields: Vec<Field>,
}

impl ResponsePBuf {
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, ProtoError> {
        let mut result = Self::default();
        for field in WireMessage::decode(bytes, max_bytes)?.fields {
            match (&field.number, &field.value) {
                (1, WireValue::Varint(value)) => result.format = *value as i32,
                (2, WireValue::Bytes(value)) => {
                    result.xml = std::str::from_utf8(value)
                        .map_err(|_| ProtoError::Utf8)?
                        .into()
                }
                _ => result.unknown_fields.push(field),
            }
        }
        Ok(result)
    }
    pub fn encode(&self, max_bytes: usize) -> Result<Vec<u8>, ProtoError> {
        let mut fields = Vec::new();
        if self.format != 0 {
            fields.push(Field {
                number: 1,
                value: WireValue::Varint(self.format as i64 as u64),
            });
        }
        if !self.xml.is_empty() {
            fields.push(Field {
                number: 2,
                value: WireValue::Bytes(self.xml.as_bytes().into()),
            });
        }
        fields.extend(self.unknown_fields.iter().cloned());
        WireMessage { fields }.encode(max_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapper_golden_vectors_and_proto3_defaults() {
        let m = C4MessagePBuf {
            xml: "<c4soap/>".into(),
            unknown_fields: vec![],
        };
        let bytes = b"\x0a\x09<c4soap/>";
        assert_eq!(m.encode(100).unwrap(), bytes);
        assert_eq!(C4MessagePBuf::decode(bytes, 100).unwrap(), m);
        assert_eq!(
            C4MessagePBuf::default().encode(0).unwrap(),
            Vec::<u8>::new()
        );
        let r = ResponsePBuf {
            format: 1,
            xml: "{}".into(),
            unknown_fields: vec![],
        };
        assert_eq!(r.encode(100).unwrap(), b"\x08\x01\x12\x02{}");
        assert_eq!(
            ResponsePBuf::decode(&r.encode(100).unwrap(), 100).unwrap(),
            r
        );
    }
    #[test]
    fn preserves_unknown_fields_and_enums_and_last_known_value() {
        let m = ResponsePBuf::decode(b"\x08\x5f\x12\x01a\x12\x01b\x1a\x01z", 100).unwrap();
        assert_eq!(m.format, 95);
        assert_eq!(m.xml, "b");
        assert_eq!(m.unknown_fields.len(), 1);
        assert_eq!(
            ResponsePBuf::decode(&m.encode(100).unwrap(), 100).unwrap(),
            m
        );
    }
    #[test]
    fn declared_wrapper_fields_precede_stored_unknowns() {
        let unknown = Field {
            number: 9,
            value: WireValue::Varint(150),
        };
        let message = C4MessagePBuf {
            xml: "x".into(),
            unknown_fields: vec![unknown.clone()],
        };
        assert_eq!(message.encode(100).unwrap(), b"\x0a\x01x\x48\x96\x01");
        let response = ResponsePBuf {
            format: 1,
            xml: "x".into(),
            unknown_fields: vec![unknown],
        };
        assert_eq!(
            response.encode(100).unwrap(),
            b"\x08\x01\x12\x01x\x48\x96\x01"
        );
        assert_eq!(
            C4MessagePBuf::decode(&message.encode(100).unwrap(), 100).unwrap(),
            message
        );
    }
    #[test]
    fn rejects_malformed_lengths_overflow_groups_and_field_zero() {
        assert_eq!(
            WireMessage::decode(b"\x0a\xff", 100),
            Err(ProtoError::Truncated)
        );
        assert_eq!(
            WireMessage::decode(&[8, 255, 255, 255, 255, 255, 255, 255, 255, 255, 2], 100),
            Err(ProtoError::VarintOverflow)
        );
        assert_eq!(
            WireMessage::decode(&[0], 100),
            Err(ProtoError::InvalidField)
        );
        assert_eq!(
            WireMessage::decode(&[11], 100),
            Err(ProtoError::WireType(3))
        );
        assert_eq!(
            C4MessagePBuf::decode(&[10, 1, 255], 100),
            Err(ProtoError::Utf8)
        );
    }
}
