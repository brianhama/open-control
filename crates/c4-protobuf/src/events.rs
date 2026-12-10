//! Unknown-field-preserving adapters for typed event messages.

use crate::pb;
use c4_protocol::protobuf::{ProtoError, WireMessage};
use prost::Message;
use thiserror::Error;

pub use c4_protocol::protobuf::{Field, WireValue};

#[derive(Debug, Error)]
pub enum EventCodecError {
    #[error(transparent)]
    Wire(#[from] ProtoError),
    #[error("invalid variable-change protobuf: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("declared event field {0} cannot be stored in the unknown field set")]
    KnownFieldInUnknownSet(u32),
}

/// A typed variable-change event retaining unknown varint, fixed32/fixed64 and
/// byte fields. Fields with a known number but a different wire shape are also
/// retained as unknown, as generated protobuf tag dispatch requires both.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VariableChangeEvent {
    pub message: pb::OnVariableChangedDataPBuf,
    pub unknown_fields: Vec<Field>,
}

fn is_declared(field: &Field) -> bool {
    matches!(
        (&field.number, &field.value),
        (1..=4, WireValue::Varint(_)) | (5, WireValue::Bytes(_))
    )
}

impl VariableChangeEvent {
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, EventCodecError> {
        let wire = WireMessage::decode(bytes, max_bytes)?;
        let (known, unknown_fields): (Vec<_>, Vec<_>) =
            wire.fields.into_iter().partition(is_declared);
        let known_bytes = WireMessage { fields: known }.encode(max_bytes)?;
        let message = pb::OnVariableChangedDataPBuf::decode(known_bytes.as_slice())?;
        Ok(Self {
            message,
            unknown_fields,
        })
    }

    /// Declared fields are serialized first, with proto3 defaults omitted,
    /// followed by retained unknowns in their original relative order.
    pub fn encode(&self, max_bytes: usize) -> Result<Vec<u8>, EventCodecError> {
        if self.message.encoded_len() > max_bytes {
            return Err(ProtoError::TooLarge(max_bytes).into());
        }
        if let Some(field) = self.unknown_fields.iter().find(|field| is_declared(field)) {
            return Err(EventCodecError::KnownFieldInUnknownSet(field.number));
        }
        let encoded = self.message.encode_to_vec();
        let mut wire = WireMessage::decode(&encoded, max_bytes)?;
        wire.fields.extend(self.unknown_fields.iter().cloned());
        Ok(wire.encode(max_bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independently specified tags from the descriptor and native
    // serializer. Unknowns precede the known fields in this input deliberately.
    const UNKNOWNS: &[u8] = &[
        0x48, 0x96, 0x01, // tag9 varint150
        0x51, 1, 2, 3, 4, 5, 6, 7, 8, // tag10 fixed64
        0x5a, 0x02, 0xff, 0x00, // tag11 opaque bytes, not UTF-8
        0x65, 9, 10, 11, 12, // tag12 fixed32
        0x0a, 0x01, b'x', // tag1, wrong shape: unknown bytes rather than enum
    ];
    const KNOWN: &[u8] = &[
        0x08, 0x26, 0x10, 0x2a, 0x18, 0xe9, 0x07, 0x20, 0x04, 0x2a, 0x04, b'T', b'r', b'u', b'e',
    ];

    #[test]
    fn editing_a_typed_event_preserves_unknown_wire_values_after_known_fields() {
        let input = [UNKNOWNS, KNOWN].concat();
        let mut event = VariableChangeEvent::decode(&input, 256).unwrap();
        assert_eq!(event.message.id_device, 42);
        assert_eq!(event.message.id_variable, 1001);
        assert_eq!(event.message.value, "True");
        assert_eq!(event.unknown_fields.len(), 5);
        event.message.value = "False".into();
        event.message.id_device = 43;
        let mut expected = vec![
            0x08, 0x26, 0x10, 0x2b, 0x18, 0xe9, 0x07, 0x20, 0x04, 0x2a, 0x05, b'F', b'a', b'l',
            b's', b'e',
        ];
        expected.extend_from_slice(UNKNOWNS);
        let encoded = event.encode(expected.len()).unwrap();
        assert_eq!(encoded, expected);
        assert_eq!(VariableChangeEvent::decode(&encoded, 256).unwrap(), event);
        assert!(event.encode(expected.len() - 1).is_err());
    }

    #[test]
    fn rejects_invalid_known_utf8_truncation_and_size_without_dropping_unknowns() {
        assert!(matches!(
            VariableChangeEvent::decode(&[0x2a, 1, 0xff], 10),
            Err(EventCodecError::Decode(_))
        ));
        assert!(matches!(
            VariableChangeEvent::decode(&[0x2a, 2, b'x'], 10),
            Err(EventCodecError::Wire(ProtoError::Truncated))
        ));
        assert!(matches!(
            VariableChangeEvent::decode(KNOWN, KNOWN.len() - 1),
            Err(EventCodecError::Wire(ProtoError::TooLarge(_)))
        ));
        assert_eq!(
            VariableChangeEvent::default().encode(0).unwrap(),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn last_known_field_wins_and_unknowns_cannot_override_a_mutation() {
        let event = VariableChangeEvent::decode(&[0x10, 1, 0x10, 2, 0x48, 3], 10).unwrap();
        assert_eq!(event.message.id_device, 2);
        assert_eq!(event.encode(10).unwrap(), [0x10, 2, 0x48, 3]);
        let invalid = VariableChangeEvent {
            unknown_fields: vec![Field {
                number: 2,
                value: WireValue::Varint(999),
            }],
            ..event
        };
        assert!(matches!(
            invalid.encode(100),
            Err(EventCodecError::KnownFieldInUnknownSet(2))
        ));
    }
}
