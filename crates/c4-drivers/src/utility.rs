use base64::{
    Engine,
    engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD},
};
use mlua::{LightUserData, Lua, MultiValue, Table, Value};
use serde_json::{Map, Number, Value as Json};
use std::collections::HashSet;

fn success(value: Value) -> MultiValue {
    MultiValue::from_vec(vec![value])
}
fn failure(lua: &Lua, error: impl ToString) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![
        Value::Nil,
        Value::String(lua.create_string(error.to_string())?),
    ]))
}

fn hex_encode(bytes: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| [DIGITS[(b >> 4) as usize], DIGITS[(b & 15) as usize]])
        .collect()
}
fn hex_decode(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("HEX input must have an even length".into());
    }
    pairs
        .iter()
        .map(|pair| {
            let a = (pair[0] as char).to_digit(16).ok_or("invalid HEX digit")?;
            let b = (pair[1] as char).to_digit(16).ok_or("invalid HEX digit")?;
            Ok(((a << 4) | b) as u8)
        })
        .collect()
}

struct JsonBudget {
    nodes: usize,
    bytes: usize,
    active: HashSet<usize>,
}
fn json_value(
    value: Value,
    arrays: bool,
    symmetric: bool,
    depth: usize,
    budget: &mut JsonBudget,
) -> Result<Json, String> {
    if depth > 32 || budget.nodes == 0 {
        return Err("JSON depth/node limit exceeded".into());
    }
    budget.nodes -= 1;
    match value {
        Value::Nil => Err("nil cannot be JSON encoded".into()),
        Value::Boolean(v) => Ok(Json::Bool(v)),
        Value::Integer(v) => Ok(Json::Number(v.into())),
        Value::Number(v) if !v.is_finite() => Err("non-finite JSON number".into()),
        Value::Number(v) if v.fract() == 0.0 => {

            let value = if v < 0.0 {
                Json::Number((v as i64).into())
            } else if v >= 18_446_744_073_709_551_616.0 {
                Json::Number(0.into())
            } else {
                Json::Number((v as u64).into())
            };
            Ok(value)
        }
        Value::Number(v) => Ok(Json::Number(Number::from_f64(v).unwrap())),
        Value::LightUserData(v) if v.0.is_null() => Ok(Json::Null),
        Value::String(s) => {
            budget.bytes = budget
                .bytes
                .checked_sub(s.as_bytes().len().saturating_mul(6))
                .ok_or("JSON byte limit exceeded")?;
            Ok(Json::String(
                s.to_str().map_err(|e| e.to_string())?.to_owned(),
            ))
        }
        Value::Table(table) => {
            let pointer = table.to_pointer() as usize;
            if !budget.active.insert(pointer) {
                return Err("recursive JSON table".into());
            }
            let mut entries = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair.map_err(|e| e.to_string())?;
                if entries.len() >= 4096 {
                    return Err("JSON node limit exceeded".into());
                }
                entries.push((key, value));
            }
            let is_array = !entries.is_empty()
                && entries.iter().all(|(k, _)| match k {
                    Value::Integer(n) => *n > 0,
                    Value::Number(n) => n.is_finite() && *n > 0.0 && n.fract() == 0.0,
                    _ => false,
                });
            let result = if arrays && is_array {
                let mut indexed = Vec::new();
                for (key, value) in entries {
                    let index = match key {
                        Value::Integer(n) => n,
                        Value::Number(n) => n as i64,
                        _ => unreachable!(),
                    };
                    indexed.push((
                        index,
                        json_value(value, arrays, symmetric, depth + 1, budget)?,
                    ));
                }
                indexed.sort_by_key(|(index, _)| *index);
                Json::Array(indexed.into_iter().map(|(_, value)| value).collect())
            } else {
                let mut object = Map::new();
                for (key, value) in entries {
                    let key = match key {
                        Value::String(s) => s.to_str().map_err(|e| e.to_string())?.to_owned(),
                        Value::Integer(n) => {
                            if symmetric {
                                format!(":index:{n}")
                            } else {
                                n.to_string()
                            }
                        }
                        Value::Number(n) if n.is_finite() => {
                            if symmetric {
                                format!(":index:{n}")
                            } else {
                                n.to_string()
                            }
                        }
                        _ => return Err("unsupported JSON object key".into()),
                    };
                    budget.bytes = budget
                        .bytes
                        .checked_sub(key.len().saturating_mul(6))
                        .ok_or("JSON byte limit exceeded")?;
                    if object.contains_key(&key) {
                        return Err("JSON keys collide after conversion".into());
                    }
                    object.insert(
                        key,
                        json_value(value, arrays, symmetric, depth + 1, budget)?,
                    );
                }
                Json::Object(object)
            };
            budget.active.remove(&pointer);
            Ok(result)
        }
        Value::Function(_) => Err("unsupported type: function".into()),
        _ => Err("unsupported JSON value type".into()),
    }
}

fn json_to_lua(lua: &Lua, json: Json, decode_null: bool, depth: usize) -> mlua::Result<Value> {
    if depth > 64 {
        return Err(mlua::Error::RuntimeError(
            "JSON depth limit exceeded".into(),
        ));
    }
    Ok(match json {
        Json::Null if decode_null => Value::LightUserData(LightUserData(std::ptr::null_mut())),
        Json::Null => Value::Table(lua.create_table()?),
        Json::Bool(v) => Value::Boolean(v),
        Json::Number(v) => Value::Number(
            v.as_f64()
                .ok_or_else(|| mlua::Error::RuntimeError("JSON number out of range".into()))?,
        ),
        Json::String(v) => Value::String(lua.create_string(v)?),
        Json::Array(values) => {
            let table = lua.create_table()?;
            for (index, value) in values.into_iter().enumerate() {
                table.raw_set(index + 1, json_to_lua(lua, value, decode_null, depth + 1)?)?;
            }
            Value::Table(table)
        }
        Json::Object(mut values) => {
            if values.len() == 1 {
                for marker in [":number:", ":boolean:", ":string:"] {
                    if let Some(value) = values.remove(marker) {
                        return json_to_lua(lua, value, decode_null, depth + 1);
                    }
                }
            }
            let table = lua.create_table()?;
            for (key, value) in values {
                let value = json_to_lua(lua, value, decode_null, depth + 1)?;
                if let Some(index) = key
                    .strip_prefix(":index:")
                    .and_then(|n| n.parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                {
                    table.raw_set(index, value)?;
                } else {
                    table.raw_set(key, value)?;
                }
            }
            Value::Table(table)
        }
    })
}

fn encode_json(
    value: Value,
    formatted: bool,
    arrays: bool,
    symmetric: bool,
    max_bytes: usize,
) -> Result<String, String> {
    let marker = match value {
        Value::Boolean(_) => Some(":boolean:"),
        Value::Integer(_) | Value::Number(_) => Some(":number:"),
        Value::String(_) => Some(":string:"),
        _ => None,
    };
    let mut budget = JsonBudget {
        nodes: 4096,
        bytes: max_bytes,
        active: HashSet::new(),
    };
    let value = json_value(value, arrays, symmetric, 0, &mut budget)?;
    let value = match marker {
        Some(marker) => Json::Object(Map::from_iter([(marker.into(), value)])),
        None => value,
    };
    crate::json_writer::render(&value, formatted, max_bytes)
}

/// Native PersistSetValue bypasses JSON for strings, using a C-string
/// constructor. Other values use the same JSON encoder with symmetric keys.
pub(crate) fn encode_persistence(value: Value, max_bytes: usize) -> mlua::Result<Vec<u8>> {
    if let Value::String(value) = value {
        let bytes = value.as_bytes();
        let bytes = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())];
        if bytes.len() > max_bytes {
            return Err(mlua::Error::RuntimeError(
                "persistence byte limit exceeded".into(),
            ));
        }
        Ok(bytes.to_vec())
    } else {
        encode_json(value, false, false, true, max_bytes)
            .map(String::into_bytes)
            .map_err(mlua::Error::external)
    }
}

/// Native Persist reads attempt JSON only when the first non-whitespace byte
/// is '{' or '['. A parse/conversion failure falls back to the original bytes.
pub(crate) fn decode_persistence(lua: &Lua, bytes: &[u8], max_bytes: usize) -> mlua::Result<Value> {
    if bytes.len() > max_bytes {
        return Err(mlua::Error::RuntimeError(
            "persistence byte limit exceeded".into(),
        ));
    }
    let first = bytes
        .iter()
        .copied()
        .find(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c));
    if matches!(first, Some(b'{' | b'['))
        && let Ok(value) = serde_json::from_slice::<Json>(bytes)
        && let Ok(value) = json_to_lua(lua, value, false, 0)
    {
        return Ok(value);
    }
    Ok(Value::String(lua.create_string(bytes)?))
}

pub(crate) fn install(lua: &Lua, c4: &Table, max_bytes: usize) -> mlua::Result<()> {
    c4.set(
        "XmlEscapeString",
        lua.create_function(move |lua, (_this, input): (Table, mlua::String)| {
            if input.as_bytes().len().saturating_mul(6) > max_bytes {
                return Err(mlua::Error::RuntimeError("XML byte limit exceeded".into()));
            }
            let mut output = Vec::new();
            for byte in input.as_bytes().iter().copied().take_while(|b| *b != 0) {
                match byte {
                    b'&' => output.extend_from_slice(b"&amp;"),
                    b'<' => output.extend_from_slice(b"&lt;"),
                    b'>' => output.extend_from_slice(b"&gt;"),
                    b'"' => output.extend_from_slice(b"&quot;"),
                    b'\'' => output.extend_from_slice(b"&apos;"),
                    _ => output.push(byte),
                }
            }
            lua.create_string(output)
        })?,
    )?;
    c4.set(
        "ParseXml",
        lua.create_function(
            move |lua, (_this, source, encoding): (Table, mlua::String, Option<String>)| {
                if source.as_bytes().len() > max_bytes {
                    return Ok(Value::Nil);
                }
                if encoding.is_some_and(|s| {
                    !s.eq_ignore_ascii_case("utf8") && !s.eq_ignore_ascii_case("auto")
                }) {
                    return Ok(Value::Nil);
                }
                let text = match source.to_str() {
                    Ok(text) => text,
                    Err(_) => return Ok(Value::Nil),
                };
                match crate::xml_helper::parse(lua, &text) {
                    Ok(table) => Ok(Value::Table(table)),
                    Err(_) => Ok(Value::Nil),
                }
            },
        )?,
    )?;
    c4.set(
        "Base64Encode",
        lua.create_function(move |lua, (_this, input): (Table, mlua::String)| {
            if input.as_bytes().len().saturating_mul(4).div_ceil(3) > max_bytes {
                return Err(mlua::Error::RuntimeError(
                    "encoding byte limit exceeded".into(),
                ));
            }
            lua.create_string(STANDARD.encode(input.as_bytes()))
        })?,
    )?;
    c4.set(
        "Base64Decode",
        lua.create_function(move |lua, (_this, input): (Table, mlua::String)| {
            if input.as_bytes().len() > max_bytes {
                return Ok(Value::Nil);
            }
            // The deprecated wrapper constructs a NUL-terminated std::string,
            // removes whitespace, and always pushes the decoder's string result.
            let bytes: Vec<u8> = input
                .as_bytes()
                .iter()
                .copied()
                .take_while(|byte| *byte != 0)
                .filter(|byte| !byte.is_ascii_whitespace())
                .collect();
            let engine = GeneralPurpose::new(
                &base64::alphabet::STANDARD,
                GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
            );
            Ok(Value::String(
                lua.create_string(engine.decode(bytes).unwrap_or_default())?,
            ))
        })?,
    )?;
    for (name, decode) in [("Encode", false), ("Decode", true)] {
        c4.set(
            name,
            lua.create_function(
                move |lua, (_this, input, encoding): (Table, mlua::String, String)| {
                    if input
                        .as_bytes()
                        .len()
                        .saturating_mul(if decode { 1 } else { 2 })
                        > max_bytes
                    {
                        return failure(lua, "encoding byte limit exceeded");
                    }
                    let bytes = input.as_bytes();
                    let result = match (encoding.as_str(), decode) {
                        ("NONE", _) => Ok(bytes.to_vec()),
                        ("HEX", false) => Ok(hex_encode(&bytes)),
                        ("HEX", true) => hex_decode(&bytes),
                        ("BASE64", false) => Ok(STANDARD.encode(&bytes).into_bytes()),
                        ("BASE64", true) => STANDARD.decode(&bytes).map_err(|e| e.to_string()),
                        (_, false) => Ok(hex_encode(&bytes)),
                        _ => Err("unsupported data encoding".into()),
                    };
                    match result {
                        Ok(bytes) => Ok(MultiValue::from_vec(vec![
                            Value::String(lua.create_string(bytes)?),
                            Value::Nil,
                        ])),
                        Err(_) if matches!(encoding.as_str(), "HEX" | "BASE64") => {
                            failure(lua, "Failed to decode the data: \"Failed to decode\"")
                        }
                        Err(error) => failure(lua, error),
                    }
                },
            )?,
        )?;
    }
    let json_globals = lua.create_table()?;
    json_globals.set(
        "null",
        Value::LightUserData(LightUserData(std::ptr::null_mut())),
    )?;
    lua.globals().set("c4json", json_globals)?;
    c4.set(
        "JsonEncode",
        lua.create_function(
            move |lua,
                  (_this, value, formatted, arrays, symmetric): (
                Table,
                Value,
                Option<bool>,
                Option<bool>,
                Option<bool>,
            )| {
                let result = encode_json(
                    value,
                    formatted.unwrap_or(false),
                    arrays.unwrap_or(false),
                    symmetric.unwrap_or(false),
                    max_bytes,
                );
                match result {
                    Ok(output) => Ok(success(Value::String(lua.create_string(output)?))),
                    Err(error) => failure(lua, error),
                }
            },
        )?,
    )?;
    c4.set(
        "JsonDecode",
        lua.create_function(
            move |lua, (_this, source, decode_null): (Table, mlua::String, Option<bool>)| {
                if source.as_bytes().len() > max_bytes {
                    return failure(lua, "JSON byte limit exceeded");
                }
                match serde_json::from_slice::<Json>(&source.as_bytes()) {
                    Ok(value) => match json_to_lua(lua, value, decode_null.unwrap_or(false), 0) {
                        Ok(value) => Ok(success(value)),
                        Err(error) => failure(lua, error),
                    },
                    Err(error) => failure(lua, error),
                }
            },
        )?,
    )?;
    Ok(())
}
