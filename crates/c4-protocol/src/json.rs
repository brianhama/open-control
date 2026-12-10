use crate::{Message, MessageError, Parameter, ValueType};
use serde_json::Value;

pub(crate) fn parse(bytes: &[u8], limit: usize) -> Result<Message, MessageError> {
    if bytes.len() > limit {
        return Err(MessageError::TooLarge(limit));
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| MessageError::Syntax(e.to_string()))?;
    let (name, body) = match &value {
        Value::Object(map) if map.len() == 1 => map
            .iter()
            .next()
            .map(|(k, v)| (k.clone(), v))
            .expect("one member"),
        Value::Array(values) if values.len() == 1 => ("0".into(), &values[0]),
        _ => {
            return Err(MessageError::Syntax(
                "JSON envelope must have exactly one root member".into(),
            ));
        }
    };
    let mut message = Message {
        message_type: name,
        metadata: Default::default(),
        parameters: vec![],
    };
    match body {
        Value::Object(map) => {
            for (key, value) in map {
                if key == "params" {
                    parameters(value, &mut message, 0)?;
                } else if !matches!(value, Value::Array(_) | Value::Object(_))
                    && message.metadata(key).is_none()
                {
                    if value.is_null() {
                        return Err(MessageError::Syntax("null JSON metadata".into()));
                    }
                    message.metadata.insert(key.clone(), scalar(value)?);
                }
            }
        }
        _ => {
            return Err(MessageError::Syntax(
                "JSON root body is not an object".into(),
            ));
        }
    }
    Ok(message)
}

fn scalar(value: &Value) -> Result<String, MessageError> {
    Ok(match value {
        Value::Null => String::new(),
        Value::Bool(v) => v.to_string(),
        Value::Number(v) => number(v),
        Value::String(v) => v.clone(),
        _ => return Err(MessageError::Syntax("JSON value is not scalar".into())),
    })
}

fn number(value: &serde_json::Number) -> String {
    if value.is_i64() || value.is_u64() {
        return value.to_string();
    }
    let value = value.as_f64().expect("finite JSON number");
    let scientific = format!("{value:.16e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("scientific number");
    let exponent: i32 = exponent.parse().expect("exponent");
    let mut output = if !(-4..17).contains(&exponent) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        format!("{mantissa}e{exponent:+03}")
    } else {
        let fixed = format!(
            "{value:.precision$}",
            precision = (16 - exponent).max(0) as usize
        );
        if fixed.contains('.') {
            fixed
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        } else {
            fixed
        }
    };
    if !output.contains(['.', 'e']) {
        output.push_str(".0");
    }
    output
}

fn insert(message: &mut Message, name: String, value_type: ValueType, value: String) {
    if message.parameter(&name).is_none() {
        message.parameters.push(Parameter {
            name,
            value_type,
            value,
        });
    }
}
fn explicit(
    value: &serde_json::Map<String, Value>,
    message: &mut Message,
) -> Result<(), MessageError> {
    let name = scalar(value.get("name").unwrap_or(&Value::Null))?;
    let type_name = scalar(value.get("type").unwrap_or(&Value::String("string".into())))?;
    let value_type = match ValueType::from_legacy(&type_name) {
        ValueType::String if !type_name.eq_ignore_ascii_case("string") => ValueType::Invalid,
        value => value,
    };
    let Some(raw) = value.get("value").filter(|v| !v.is_null()) else {
        return Ok(());
    };
    if matches!(raw, Value::Array(_) | Value::Object(_)) {
        return parameters(raw, message, 1);
    }
    let raw = scalar(raw)?;
    insert(message, name, value_type, raw);
    Ok(())
}
fn named(
    name: String,
    value: &Value,
    message: &mut Message,
    depth: usize,
) -> Result<(), MessageError> {
    match value {
        Value::Null => {}
        Value::Object(map) if map.contains_key("name") => explicit(map, message)?,
        Value::Object(_) | Value::Array(_) => parameters(value, message, depth + 1)?,
        Value::String(v) => insert(message, name, ValueType::String, v.clone()),
        Value::Bool(v) => insert(message, name, ValueType::Bool, v.to_string()),
        Value::Number(v) => insert(
            message,
            name,
            if v.is_i64() {
                ValueType::Int64
            } else if v.is_u64() {
                ValueType::Uint64
            } else {
                ValueType::Double
            },
            number(v),
        ),
    }
    Ok(())
}
fn parameters(value: &Value, message: &mut Message, depth: usize) -> Result<(), MessageError> {
    if depth > 64 {
        return Err(MessageError::TooDeep(64));
    }
    if message.parameters.len() > 100_000 {
        return Err(MessageError::Syntax("JSON parameter limit exceeded".into()));
    }
    match value {
        Value::Object(map) if map.contains_key("name") => explicit(map, message)?,
        Value::Object(map) => {
            for (key, value) in map {
                named(key.clone(), value, message, depth)?;
            }
        }
        Value::Array(array) => {
            for (index, value) in array.iter().enumerate() {
                named(index.to_string(), value, message, depth)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_and_flattened_parameters_follow_original_shapes() {
        let m=parse(br#"{"c4soap":{"name":"Ping","params":{"a":[1,2],"b":true,"x":null,"z":{"name":"id","type":"int","value":42}}}}"#,4096).unwrap();
        assert_eq!(m.method(), Some("Ping"));
        assert_eq!(m.parameter("0").unwrap().value, "1");
        assert_eq!(m.parameter("b").unwrap().value_type, ValueType::Bool);
        assert!(m.parameter("x").is_none());
        assert_eq!(m.parameter("id").unwrap().value_type, ValueType::Int);
        assert_eq!(m.int("id"), 42);
    }
    #[test]
    fn array_envelope_and_flat_invalid_envelope_are_distinct() {
        assert_eq!(
            parse(br#"[{"name":"Ping"}]"#, 1024).unwrap().method(),
            Some("Ping")
        );
        assert!(parse(br#"{"name":"Ping","seq":"1"}"#, 1024).is_err());
        assert!(parse(b"{}", 1024).is_err());
    }
}
