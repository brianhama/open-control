//! These unsolicited envelopes use `async=1` and `result=0`, independently of
//! ordinary command response formatting. The typed adapter models the four
//! observed parameters. `Message` remains available to retain additional fields
//! from future event versions. This module does not select subscriptions or
//! claim a protobuf transport envelope.

pub use crate::variable_lifecycle::VariableEventNotification;
use crate::{Message, MessageError, Parameter, ValueType, commands::Format};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

pub const VARIABLE_CHANGED_EVENT: u32 = 38;
pub const VARIABLE_CHANGED_NAME: &str = "OnVariableChanged";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableNotification {
    pub device_id: u32,
    pub variable_id: u32,
    /// Preserve future variable type tags instead of coercing to a known enum.
    pub variable_type: u32,
    pub value: String,
}

#[derive(Debug, Error)]
pub enum NotificationError {
    #[error(transparent)]
    Message(#[from] MessageError),
    #[error("message is not an asynchronous OnVariableChanged notification")]
    InvalidEnvelope,
    #[error("variable notification is missing parameter {0}")]
    MissingParameter(&'static str),
    #[error("variable notification has an invalid type or value for {0}")]
    InvalidParameter(&'static str),
}

#[derive(Serialize)]
struct JsonEnvelope<'a> {
    c4soap: JsonNotification<'a>,
}

#[derive(Serialize)]
struct JsonNotification<'a> {
    #[serde(rename = "async")]
    asynchronous: bool,
    name: &'static str,
    params: [JsonParameter<'a>; 4],
    result: bool,
}

#[derive(Serialize)]
struct JsonParameter<'a> {
    name: &'static str,
    #[serde(rename = "type")]
    value_type: &'static str,
    value: JsonValue<'a>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum JsonValue<'a> {
    Unsigned(u32),
    String(&'a str),
}

impl VariableNotification {
    pub fn to_message(&self) -> Message {
        let numeric = |name: &str, value: u32| Parameter {
            name: name.into(),
            value_type: ValueType::Ulong,
            value: value.to_string(),
        };
        Message {
            message_type: "c4soap".into(),
            metadata: BTreeMap::from([
                ("async".into(), "1".into()),
                ("name".into(), VARIABLE_CHANGED_NAME.into()),
                ("result".into(), "0".into()),
            ]),
            parameters: vec![
                numeric("iddevice", self.device_id),
                numeric("idvariable", self.variable_id),
                numeric("type", self.variable_type),
                Parameter {
                    name: "value".into(),
                    value_type: ValueType::String,
                    value: self.value.clone(),
                },
            ],
        }
    }

    /// Encode one envelope without a transport delimiter. The caller can use
    /// `encode_frame` for the observed NUL-delimited transport.
    pub fn encode(&self, format: Format, max_bytes: usize) -> Result<String, MessageError> {
        if self.value.len() > max_bytes {
            return Err(MessageError::TooLarge(max_bytes));
        }
        match format {
            Format::Xml => {
                // Message's general serializer uses a conservative source-size
                // estimate in addition to its bounded output writer. Allow a
                // constant amount for this adapter's four field descriptors,
                // then enforce the actual requested envelope byte limit. This
                // admits exact-size native fixtures without unbounded encoding.
                let encoded = self
                    .to_message()
                    .to_xml(max_bytes.saturating_add(512))
                    .map_err(|error| match error {
                        MessageError::TooLarge(_) => MessageError::TooLarge(max_bytes),
                        error => error,
                    })?;
                if encoded.len() > max_bytes {
                    return Err(MessageError::TooLarge(max_bytes));
                }
                Ok(encoded)
            }
            Format::Json => {
                let numeric = |name, value| JsonParameter {
                    name,
                    value_type: "ulong",
                    value: JsonValue::Unsigned(value),
                };
                let envelope = JsonEnvelope {
                    c4soap: JsonNotification {
                        asynchronous: true,
                        name: VARIABLE_CHANGED_NAME,
                        params: [
                            numeric("iddevice", self.device_id),
                            numeric("idvariable", self.variable_id),
                            numeric("type", self.variable_type),
                            JsonParameter {
                                name: "value",
                                value_type: "string",
                                value: JsonValue::String(&self.value),
                            },
                        ],
                        result: false,
                    },
                };
                crate::response::encode_ascii_json(&envelope, max_bytes)
            }
        }
    }

    /// Decode the observed known fields of an unframed XML or JSON envelope.
    /// Additional metadata/parameters remain available only in `Message` and
    /// are deliberately outside this typed adapter's model. XML parsing follows
    /// XML newline normalization; JSON retains literal carriage returns.
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, NotificationError> {
        let first = bytes.iter().find(|byte| !byte.is_ascii_whitespace());
        let message = if matches!(first, Some(b'{')) {
            Message::parse_json(bytes, max_bytes)?
        } else {
            Message::parse_xml(bytes, max_bytes)?
        };
        Self::from_message(&message)
    }

    pub fn from_message(message: &Message) -> Result<Self, NotificationError> {
        if message.message_type != "c4soap"
            || message.method() != Some(VARIABLE_CHANGED_NAME)
            || !matches!(message.metadata("async"), Some("1" | "true"))
            || !matches!(message.metadata("result"), Some("0" | "false"))
        {
            return Err(NotificationError::InvalidEnvelope);
        }
        let numeric = |name| -> Result<u32, NotificationError> {
            let parameter = message
                .parameter(name)
                .ok_or(NotificationError::MissingParameter(name))?;
            if parameter.value_type != ValueType::Ulong {
                return Err(NotificationError::InvalidParameter(name));
            }
            parameter
                .value
                .parse()
                .map_err(|_| NotificationError::InvalidParameter(name))
        };
        let value = message
            .parameter("value")
            .ok_or(NotificationError::MissingParameter("value"))?;
        if value.value_type != ValueType::String {
            return Err(NotificationError::InvalidParameter("value"));
        }
        Ok(Self {
            device_id: numeric("iddevice")?,
            variable_id: numeric("idvariable")?,
            variable_type: numeric("type")?,
            value: value.value.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(value: &str) -> VariableNotification {
        VariableNotification {
            device_id: 100001,
            variable_id: 2,
            variable_type: 1,
            value: value.into(),
        }
    }

    #[test]
    fn encoding_and_decoding_match_actual_original_unsolicited_frames() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-negotiation.json"
        ))
        .unwrap();
        let mut compared = 0;
        for case in report["subscription_cases"].as_array().unwrap() {
            let Some(event) = case["event"].as_str() else {
                continue;
            };
            let bytes = event.as_bytes().strip_suffix(&[0]).unwrap();
            let format = match case["format"].as_str().unwrap() {
                "xml" => Format::Xml,
                "json" => Format::Json,
                _ => continue,
            };
            let decoded = VariableNotification::decode(bytes, 4096).unwrap();
            assert_eq!(decoded.device_id, 100001);
            assert_eq!(decoded.variable_id, 2);
            assert_eq!(decoded.variable_type, 1);
            assert_eq!(
                decoded.encode(format, bytes.len()).unwrap().as_bytes(),
                bytes
            );
            assert!(decoded.encode(format, bytes.len() - 1).is_err());
            compared += 1;
        }
        assert!(
            compared >= 2,
            "only {compared} original event frames compared"
        );
    }

    #[test]
    fn json_unicode_and_control_escapes_keep_native_typed_parameter_shape() {
        let notification = example("<&>\"é漢🙂\n\r\t\0");
        let encoded = notification.encode(Format::Json, 4096).unwrap();
        assert_eq!(
            encoded,
            "{\"c4soap\":{\"async\":true,\"name\":\"OnVariableChanged\",\"params\":[{\"name\":\"iddevice\",\"type\":\"ulong\",\"value\":100001},{\"name\":\"idvariable\",\"type\":\"ulong\",\"value\":2},{\"name\":\"type\",\"type\":\"ulong\",\"value\":1},{\"name\":\"value\",\"type\":\"string\",\"value\":\"<&>\\\"\\u00e9\\u6f22\\ud83d\\ude42\\n\\r\\t\\u0000\"}],\"result\":false}}"
        );
        assert_eq!(
            VariableNotification::decode(encoded.as_bytes(), encoded.len()).unwrap(),
            notification
        );
        assert!(notification.encode(Format::Xml, 4096).is_err());
    }

    #[test]
    fn xml_escaping_empty_values_and_future_type_tags_round_trip() {
        for value in ["", "<&>\"é漢🙂\n\t"] {
            let mut notification = example(value);
            notification.variable_type = u32::MAX;
            notification.variable_id = u32::MAX;
            for format in [Format::Xml, Format::Json] {
                let encoded = notification.encode(format, 4096).unwrap();
                assert_eq!(
                    VariableNotification::decode(encoded.as_bytes(), encoded.len()).unwrap(),
                    notification
                );
                assert!(matches!(
                    VariableNotification::decode(encoded.as_bytes(), encoded.len() - 1),
                    Err(NotificationError::Message(MessageError::TooLarge(_)))
                ));
            }
        }
    }

    #[test]
    fn typed_decoder_rejects_command_responses_missing_fields_and_wrong_types() {
        let mut message = example("value").to_message();
        message.metadata.remove("async");
        assert!(matches!(
            VariableNotification::from_message(&message),
            Err(NotificationError::InvalidEnvelope)
        ));
        let mut message = example("value").to_message();
        message.parameters.remove(1);
        assert!(matches!(
            VariableNotification::from_message(&message),
            Err(NotificationError::MissingParameter("idvariable"))
        ));
        for bad in ["-1", "4294967296", "1.5", "", "7junk"] {
            let mut message = example("value").to_message();
            message.parameters[0].value = bad.into();
            assert!(matches!(
                VariableNotification::from_message(&message),
                Err(NotificationError::InvalidParameter("iddevice"))
            ));
        }
        let mut message = example("value").to_message();
        message.parameters[2].value_type = ValueType::String;
        assert!(matches!(
            VariableNotification::from_message(&message),
            Err(NotificationError::InvalidParameter("type"))
        ));
    }

    #[test]
    fn output_bound_applies_before_large_value_allocation_or_escaping() {
        let notification = example(&"é".repeat(4096));
        for format in [Format::Xml, Format::Json] {
            assert!(matches!(
                notification.encode(format, 128),
                Err(MessageError::TooLarge(128))
            ));
        }
        let notification = example("<&");
        for format in [Format::Xml, Format::Json] {
            let encoded = notification.encode(format, 4096).unwrap();
            assert_eq!(notification.encode(format, encoded.len()).unwrap(), encoded);
            assert!(matches!(
                notification.encode(format, encoded.len() - 1),
                Err(MessageError::TooLarge(_))
            ));
        }
    }
}
