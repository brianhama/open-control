//! Lua device-command conversion and same-instance dispatch.
use mlua::{ChunkMode, Lua, LuaSerdeExt, Table, Value};
use std::collections::BTreeMap;

fn scalar(lua: &Lua, value: Value) -> mlua::Result<Option<String>> {
    let text = match value {
        Value::Boolean(value) => if value { "True" } else { "False" }.to_owned(),
        Value::String(value) => value.to_str()?.to_owned(),
        Value::Integer(_) | Value::Number(_) => lua
            .coerce_string(value)?
            .expect("numeric coercion")
            .to_str()?
            .to_owned(),
        Value::Nil | Value::Table(_) => return Ok(None),
        _ => {
            return Err(mlua::Error::RuntimeError(
                "unsupported device parameter type".into(),
            ));
        }
    };
    // The XmlNode text setter consumes a C string. It preserves XML
    // whitespace, but truncates at the first NUL and omits an empty parameter.
    let text = text.split('\0').next().unwrap_or_default();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

pub(crate) fn parameters(lua: &Lua, table: Table) -> mlua::Result<BTreeMap<String, String>> {
    let mut parameters = BTreeMap::new();
    for pair in table.pairs::<Value, Value>() {
        let (key, value) = pair?;
        if !matches!(key, Value::String(_) | Value::Integer(_) | Value::Number(_)) {
            return Err(mlua::Error::RuntimeError(
                "unsupported device parameter name type".into(),
            ));
        }
        let Some(name) = scalar(lua, key)? else {
            continue;
        };
        let value = if let Value::Table(children) = value {
            // Direct nested values replace the XmlNode's text in traversal
            // order. Deeper elements do not become a static scalar value.
            let mut text = None;
            for child in children.pairs::<Value, Value>() {
                text = scalar(lua, child?.1)?;
            }
            text
        } else {
            scalar(lua, value)?
        };
        if let Some(value) = value {
            parameters.entry(name).or_insert(value);
        }
    }
    Ok(parameters)
}

/// Nested delivery shares its caller's instruction budget. Resetting it here
/// would let recursive SendToDevice bypass the outer operation's finite limit.
pub(crate) fn execute(
    lua: &Lua,
    command: &str,
    params: &BTreeMap<String, String>,
    allow_execute: bool,
    source_limit: usize,
) -> mlua::Result<bool> {
    if command == "LUA_COMMANDS" {
        let source = params
            .get("COMMANDS")
            .map(String::as_str)
            .unwrap_or_default();
        if !allow_execute || source.is_empty() {
            return Ok(false);
        }
        if source.len() > source_limit {
            return Err(mlua::Error::RuntimeError(
                "Lua command source byte limit exceeded".into(),
            ));
        }
        lua.load(source)
            .set_name("C4Commands")
            .set_mode(ChunkMode::Text)
            .exec()?;
        return Ok(true);
    }
    match lua.globals().get::<Value>("ExecuteCommand")? {
        Value::Nil => Ok(false),
        Value::Function(function) => {
            function.call::<()>((command, lua.to_value(params)?))?;
            Ok(true)
        }
        _ => Err(mlua::Error::RuntimeError(
            "ExecuteCommand is not a function".into(),
        )),
    }
}
