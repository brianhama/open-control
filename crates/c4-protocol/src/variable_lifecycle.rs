use crate::variable_notification::{NotificationError, VariableNotification};
use crate::{Message, MessageError, Parameter, ValueType, commands::Format};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariableEventNotification {
    UserAdded {
        device_id: u32,
        variable_id: u32,
        name: String,
        variable_type: u32,
        value: String,
        read_only: bool,
        hidden: bool,
        description: String,
    },
    Removed {
        device_id: u32,
        variable_id: u32,
    },
    Renamed {
        device_id: u32,
        variable_id: u32,
        name: String,
    },
    Changed(VariableNotification),
}

#[derive(Serialize)]
struct Envelope<'a> {
    c4soap: Notification<'a>,
}
#[derive(Serialize)]
struct Notification<'a> {
    #[serde(rename = "async")]
    asynchronous: bool,
    name: &'static str,
    params: Vec<JsonParameter<'a>>,
    result: bool,
}
#[derive(Serialize)]
struct JsonParameter<'a> {
    name: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    value: JsonValue<'a>,
}
#[derive(Serialize)]
#[serde(untagged)]
enum JsonValue<'a> {
    Unsigned(u32),
    String(&'a str),
}

impl VariableEventNotification {
    pub fn event_id(&self) -> u32 {
        match self {
            Self::UserAdded { .. } => 35,
            Self::Removed { .. } => 36,
            Self::Renamed { .. } => 37,
            Self::Changed(_) => 38,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::UserAdded { .. } => "OnUserVariableAdded",
            Self::Removed { .. } => "OnVariableRemoved",
            Self::Renamed { .. } => "OnVariableRenamed",
            Self::Changed(_) => "OnVariableChanged",
        }
    }
    pub fn device_id(&self) -> u32 {
        match self {
            Self::UserAdded { device_id, .. }
            | Self::Removed { device_id, .. }
            | Self::Renamed { device_id, .. } => *device_id,
            Self::Changed(value) => value.device_id,
        }
    }
    pub fn variable_id(&self) -> u32 {
        match self {
            Self::UserAdded { variable_id, .. }
            | Self::Removed { variable_id, .. }
            | Self::Renamed { variable_id, .. } => *variable_id,
            Self::Changed(value) => value.variable_id,
        }
    }
    fn value_bytes(&self) -> usize {
        match self {
            Self::UserAdded {
                name,
                value,
                description,
                ..
            } => name
                .len()
                .saturating_add(value.len())
                .saturating_add(description.len()),
            Self::Renamed { name, .. } => name.len(),
            Self::Changed(value) => value.value.len(),
            Self::Removed { .. } => 0,
        }
    }
    pub fn to_message(&self) -> Message {
        let number = |name: &str, value: u32| Parameter {
            name: name.into(),
            value_type: ValueType::Ulong,
            value: value.to_string(),
        };
        let string = |name: &str, value: &str| Parameter {
            name: name.into(),
            value_type: ValueType::String,
            value: value.into(),
        };
        let boolean = |name: &str, value: bool| Parameter {
            name: name.into(),
            value_type: ValueType::Bool,
            value: u8::from(value).to_string(),
        };
        if let Self::Changed(value) = self {
            return value.to_message();
        }
        let mut parameters = vec![
            number("iddevice", self.device_id()),
            number("idvariable", self.variable_id()),
        ];
        match self {
            Self::UserAdded {
                name,
                variable_type,
                value,
                read_only,
                hidden,
                description,
                ..
            } => parameters.extend([
                string("name", name),
                number("type", *variable_type),
                string("value", value),
                boolean("readonly", *read_only),
                boolean("hidden", *hidden),
                string("description", description),
            ]),
            Self::Renamed { name, .. } => parameters.push(string("name", name)),
            Self::Removed { .. } => {}
            Self::Changed(_) => unreachable!(),
        }
        Message {
            message_type: "c4soap".into(),
            metadata: BTreeMap::from([
                ("async".into(), "1".into()),
                ("name".into(), self.name().into()),
                ("result".into(), "0".into()),
            ]),
            parameters,
        }
    }
    pub fn encode(&self, format: Format, max_bytes: usize) -> Result<String, MessageError> {
        if self.value_bytes() > max_bytes {
            return Err(MessageError::TooLarge(max_bytes));
        }
        if let Self::Changed(value) = self {
            return value.encode(format, max_bytes);
        }
        let message = self.to_message();
        match format {
            Format::Xml => {
                // Native event constructors retain their parameter insertion
                // order; ordinary Message serialization sorts request fields.
                let mut encoded = String::new();
                crate::legacy_xml::push(&mut encoded, "<c4soap async=\"1\" name=\"", max_bytes)?;
                crate::legacy_xml::push(&mut encoded, self.name(), max_bytes)?;
                crate::legacy_xml::push(&mut encoded, "\" result=\"0\">", max_bytes)?;
                for parameter in &message.parameters {
                    crate::legacy_xml::push(&mut encoded, "<param name=\"", max_bytes)?;
                    crate::legacy_xml::escaped(&parameter.name, &mut encoded, max_bytes, true)?;
                    crate::legacy_xml::push(&mut encoded, "\" type=\"", max_bytes)?;
                    crate::legacy_xml::push(
                        &mut encoded,
                        parameter.value_type.as_str(),
                        max_bytes,
                    )?;
                    crate::legacy_xml::push(&mut encoded, "\">", max_bytes)?;
                    crate::legacy_xml::escaped(&parameter.value, &mut encoded, max_bytes, false)?;
                    crate::legacy_xml::push(&mut encoded, "</param>", max_bytes)?;
                }
                crate::legacy_xml::push(&mut encoded, "</c4soap>", max_bytes)?;
                Ok(encoded)
            }
            Format::Json => {
                let params = message
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let (kind, value) = match parameter.value_type {
                            ValueType::Ulong => (
                                "ulong",
                                JsonValue::Unsigned(
                                    parameter.value.parse().expect("constructed uint32"),
                                ),
                            ),
                            ValueType::Bool => (
                                "bool",
                                JsonValue::Unsigned(u32::from(parameter.value == "1")),
                            ),
                            _ => ("string", JsonValue::String(parameter.value.as_str())),
                        };
                        JsonParameter {
                            name: &parameter.name,
                            kind,
                            value,
                        }
                    })
                    .collect();
                crate::response::encode_ascii_json(
                    &Envelope {
                        c4soap: Notification {
                            asynchronous: true,
                            name: self.name(),
                            params,
                            result: false,
                        },
                    },
                    max_bytes,
                )
            }
        }
    }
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
            || !matches!(message.metadata("async"), Some("1" | "true"))
            || !matches!(message.metadata("result"), Some("0" | "false"))
        {
            return Err(NotificationError::InvalidEnvelope);
        }
        if message.method() == Some("OnVariableChanged") {
            return Ok(Self::Changed(VariableNotification::from_message(message)?));
        }
        let parameter = |name| {
            message
                .parameter(name)
                .ok_or(NotificationError::MissingParameter(name))
        };
        let number = |name| {
            let p = parameter(name)?;
            if p.value_type != ValueType::Ulong {
                return Err(NotificationError::InvalidParameter(name));
            }
            p.value
                .parse()
                .map_err(|_| NotificationError::InvalidParameter(name))
        };
        let string = |name| {
            let p = parameter(name)?;
            if p.value_type != ValueType::String {
                return Err(NotificationError::InvalidParameter(name));
            }
            Ok(p.value.clone())
        };
        let boolean = |name| {
            let p = parameter(name)?;
            if p.value_type != ValueType::Bool {
                return Err(NotificationError::InvalidParameter(name));
            }
            match p.value.as_str() {
                "0" | "false" => Ok(false),
                "1" | "true" => Ok(true),
                _ => Err(NotificationError::InvalidParameter(name)),
            }
        };
        match message.method() {
            Some("OnUserVariableAdded") => Ok(Self::UserAdded {
                device_id: number("iddevice")?,
                variable_id: number("idvariable")?,
                name: string("name")?,
                variable_type: number("type")?,
                value: string("value")?,
                read_only: boolean("readonly")?,
                hidden: boolean("hidden")?,
                description: string("description")?,
            }),
            Some("OnVariableRemoved") => Ok(Self::Removed {
                device_id: number("iddevice")?,
                variable_id: number("idvariable")?,
            }),
            Some("OnVariableRenamed") => Ok(Self::Renamed {
                device_id: number("iddevice")?,
                variable_id: number("idvariable")?,
                name: string("name")?,
            }),
            _ => Err(NotificationError::InvalidEnvelope),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_added_renamed_removed_and_changed_frames_round_trip_exactly() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-variable-event-scope.json"
        ))
        .unwrap();
        let mut counts = BTreeMap::new();
        for operation in report["operations"].as_array().unwrap() {
            for (label, frames) in operation["events"].as_object().unwrap() {
                for frame in frames.as_array().unwrap() {
                    let bytes = frame.as_str().unwrap().as_bytes();
                    let Ok(decoded) = VariableEventNotification::decode(bytes, 8192) else {
                        continue;
                    };
                    let format = if label.ends_with("/json") {
                        Format::Json
                    } else {
                        Format::Xml
                    };
                    assert_eq!(
                        decoded.encode(format, bytes.len()).unwrap().as_bytes(),
                        bytes
                    );
                    assert!(decoded.encode(format, bytes.len() - 1).is_err());
                    *counts.entry(decoded.event_id()).or_insert(0) += 1;
                }
            }
        }
        for event in 35..=38 {
            assert!(counts[&event] >= 2, "event {event}");
        }
    }
    #[test]
    fn lifecycle_json_preserves_controls_and_numeric_boolean_shape() {
        let value = VariableEventNotification::UserAdded {
            device_id: 100001,
            variable_id: 9,
            name: "name\r\0".into(),
            variable_type: u32::MAX,
            value: "binary\n\t\0é".into(),
            read_only: true,
            hidden: false,
            description: "".into(),
        };
        let encoded = value.encode(Format::Json, 8192).unwrap();
        assert!(encoded.contains("\"name\":\"readonly\",\"type\":\"bool\",\"value\":1"));
        assert_eq!(
            VariableEventNotification::decode(encoded.as_bytes(), 8192).unwrap(),
            value
        );
        assert!(value.encode(Format::Xml, 8192).is_err());
        assert!(value.encode(Format::Json, 8).is_err());
    }
    #[test]
    fn lifecycle_decoder_requires_exact_known_parameter_types() {
        let value = VariableEventNotification::Removed {
            device_id: 1,
            variable_id: 2,
        };
        let mut message = value.to_message();
        message.parameters[0].value_type = ValueType::String;
        assert!(matches!(
            VariableEventNotification::from_message(&message),
            Err(NotificationError::InvalidParameter("iddevice"))
        ));
        let mut message = value.to_message();
        message.parameters.remove(1);
        assert!(matches!(
            VariableEventNotification::from_message(&message),
            Err(NotificationError::MissingParameter("idvariable"))
        ));
        let mut message = value.to_message();
        message
            .metadata
            .insert("name".into(), "OnVariableAdded".into());
        assert!(matches!(
            VariableEventNotification::from_message(&message),
            Err(NotificationError::InvalidEnvelope)
        ));
    }
}
