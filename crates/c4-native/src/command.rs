//! Bounded native command input. Parameter type names are the SDK's real text,
//! never invented numeric enum tags. Numeric values use the SDK's own typed
//! addParam overloads so its text conversion remains authoritative.
use crate::NativeError;
use serde::{Deserialize, Serialize};

pub const MAX_COMMAND_PARAMETERS: usize = 4096;
pub const MAX_COMMAND_FIELD_BYTES: usize = 65536;
pub const MAX_COMMAND_VALUE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
pub enum NativeCommandValue {
    Text(Vec<u8>),
    Integer(i32),
    Unsigned(u32),
    Boolean(bool),
    Double(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeCommandParameter {
    pub name: Vec<u8>,
    pub type_name: Vec<u8>,
    pub value: NativeCommandValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeCommand {
    pub name: Vec<u8>,
    pub owner_id: u32,

    pub context_word: u32,
    pub parameters: Vec<NativeCommandParameter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeCommandReport {
    /// Actual machine return from the native callback. In the supplied base
    /// implementation this is0 even when no dispatcher handler matches.
    pub native_result: i32,
    /// Exact bytes stored by the CR_String contract. Empty output
    /// does not distinguish an empty returned string from no assigned value.
    pub return_bytes: Vec<u8>,
}

impl NativeCommand {
    /// Validate all field/count limits and the standard one MiB frame limit
    /// without allocating an encoded frame or interacting with the worker.
    pub fn validate(&self) -> Result<(), NativeError> {
        self.encoded_len().map(|_| ())
    }

    /// Exact bounded IPC size for admission accounting before queue insertion.
    pub fn encoded_len(&self) -> Result<usize, NativeError> {
        self.checked_encoded_len(crate::MAX_PAYLOAD)
    }

    fn checked_encoded_len(&self, max_frame: usize) -> Result<usize, NativeError> {
        if self.name.len() > MAX_COMMAND_FIELD_BYTES
            || self.parameters.len() > MAX_COMMAND_PARAMETERS
        {
            return Err(NativeError::Operation("native command input limit".into()));
        }
        let mut size = 16usize.checked_add(self.name.len());
        for parameter in &self.parameters {
            let value_len = match &parameter.value {
                NativeCommandValue::Text(value) => value.len(),
                NativeCommandValue::Integer(_) | NativeCommandValue::Unsigned(_) => 4,
                NativeCommandValue::Boolean(_) => 1,
                NativeCommandValue::Double(_) => 8,
            };
            if parameter.name.len() > MAX_COMMAND_FIELD_BYTES
                || parameter.type_name.len() > MAX_COMMAND_FIELD_BYTES
                || value_len > MAX_COMMAND_VALUE_BYTES
            {
                return Err(NativeError::Operation(
                    "native command parameter limit".into(),
                ));
            }
            size = size
                .and_then(|n| n.checked_add(13))
                .and_then(|n| n.checked_add(parameter.name.len()))
                .and_then(|n| n.checked_add(parameter.type_name.len()))
                .and_then(|n| n.checked_add(value_len));
        }
        size.filter(|n| *n <= max_frame)
            .ok_or_else(|| NativeError::Operation("native command frame limit".into()))
    }

    pub(crate) fn encode(&self, max_frame: usize) -> Result<Vec<u8>, NativeError> {
        let size = self.checked_encoded_len(max_frame)?;
        let mut bytes = Vec::with_capacity(size);
        bytes.extend_from_slice(&self.owner_id.to_be_bytes());
        bytes.extend_from_slice(&self.context_word.to_be_bytes());
        bytes.extend_from_slice(&(self.name.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&(self.parameters.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&self.name);
        for parameter in &self.parameters {
            let (kind, value) = match &parameter.value {
                NativeCommandValue::Text(value) => (1, value.clone()),
                NativeCommandValue::Integer(value) => (2, value.to_be_bytes().to_vec()),
                NativeCommandValue::Unsigned(value) => (3, value.to_be_bytes().to_vec()),
                NativeCommandValue::Boolean(value) => (4, vec![u8::from(*value)]),
                NativeCommandValue::Double(value) => (5, value.to_bits().to_be_bytes().to_vec()),
            };
            bytes.extend_from_slice(&(parameter.name.len() as u32).to_be_bytes());
            bytes.extend_from_slice(&(parameter.type_name.len() as u32).to_be_bytes());
            bytes.push(kind);
            bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
            bytes.extend_from_slice(&parameter.name);
            bytes.extend_from_slice(&parameter.type_name);
            bytes.extend_from_slice(&value);
        }
        debug_assert_eq!(bytes.len(), size);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command() -> NativeCommand {
        NativeCommand {
            name: vec![b'X', 0, 255],
            owner_id: 0x12345678,
            context_word: 0x87654321,
            parameters: vec![NativeCommandParameter {
                name: vec![255, 0, b'K'],
                type_name: b"STRING".to_vec(),
                value: NativeCommandValue::Text(vec![0, 128, 255]),
            }],
        }
    }

    #[test]
    fn binary_names_types_and_values_survive_exactly() {
        let encoded = command().encode(1024).unwrap();
        assert_eq!(
            encoded,
            [
                &[0x12, 0x34, 0x56, 0x78, 0x87, 0x65, 0x43, 0x21][..],
                &[0, 0, 0, 3, 0, 0, 0, 1],
                &[b'X', 0, 255],
                &[0, 0, 0, 3, 0, 0, 0, 6, 1, 0, 0, 0, 3],
                &[255, 0, b'K'],
                b"STRING",
                &[0, 128, 255],
            ]
            .concat()
        );
        assert!(command().encode(encoded.len() - 1).is_err());
        assert_eq!(command().encode(encoded.len()).unwrap(), encoded);
    }

    #[test]
    fn typed_values_preserve_original_machine_bits() {
        for (value, kind, bytes) in [
            (NativeCommandValue::Integer(i32::MIN), 2, vec![128, 0, 0, 0]),
            (NativeCommandValue::Unsigned(u32::MAX), 3, vec![255; 4]),
            (NativeCommandValue::Boolean(true), 4, vec![1]),
            (
                NativeCommandValue::Double(-0.0),
                5,
                (-0.0f64).to_bits().to_be_bytes().to_vec(),
            ),
            (
                NativeCommandValue::Double(f64::from_bits(0x7ff8000000000042)),
                5,
                0x7ff8000000000042u64.to_be_bytes().to_vec(),
            ),
        ] {
            let mut cmd = command();
            cmd.name.clear();
            cmd.parameters[0].name.clear();
            cmd.parameters[0].type_name.clear();
            cmd.parameters[0].value = value;
            let encoded = cmd.encode(1024).unwrap();
            assert_eq!(encoded[24], kind);
            assert_eq!(&encoded[29..], bytes);
        }
    }

    #[test]
    fn input_limits_are_checked_before_frame_allocation() {
        let mut cmd = command();
        cmd.name.resize(MAX_COMMAND_FIELD_BYTES + 1, 0);
        assert!(cmd.encode(usize::MAX).is_err());
        cmd = command();
        cmd.parameters[0].value = NativeCommandValue::Text(vec![0; MAX_COMMAND_VALUE_BYTES + 1]);
        assert!(cmd.encode(usize::MAX).is_err());
        cmd = command();
        cmd.parameters
            .resize(MAX_COMMAND_PARAMETERS + 1, cmd.parameters[0].clone());
        assert!(cmd.encode(usize::MAX).is_err());
    }
}
