use crate::HostEffect;
use mlua::{Lua, MultiValue, Table, Value};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverVariable {
    pub id: u32,
    pub name: String,
    pub value: String,
    pub kind: String,
    pub readonly: bool,
    pub hidden: bool,
}

#[derive(Default)]
pub(crate) struct VariableStore {
    pub values: BTreeMap<u32, DriverVariable>,
    next: u32,
}
pub(crate) type Sink = Rc<dyn Fn(HostEffect) -> mlua::Result<()>>;

fn identifier(value: Value) -> mlua::Result<(Option<u32>, String)> {
    match value {
        Value::String(s) => Ok((None, s.to_str()?.to_owned())),
        Value::Integer(n) if n > 0 && n <= u32::MAX as i64 => Ok((Some(n as u32), n.to_string())),
        Value::Number(n)
            if n.is_finite() && n.fract() == 0.0 && n > 0.0 && n <= u32::MAX as f64 =>
        {
            Ok((Some(n as u32), (n as u32).to_string()))
        }
        _ => Err(mlua::Error::RuntimeError(
            "variable identifier must be a name or positive integral ID".into(),
        )),
    }
}
fn lookup(store: &VariableStore, identifier: Value) -> mlua::Result<Option<u32>> {
    let (id, name) = self::identifier(identifier)?;
    Ok(id.filter(|id| store.values.contains_key(id)).or_else(|| {
        if id.is_none() {
            store.values.values().find(|v| v.name == name).map(|v| v.id)
        } else {
            None
        }
    }))
}

pub(crate) fn valid(value: &str, kind: &str) -> bool {
    match kind {
        "STRING" | "MEDIA" => true,
        "BOOL" => matches!(value, "" | "0" | "1"),
        "INT" => value.parse::<i64>().is_ok(),
        "DEVICE" | "ROOM" => value.parse::<u32>().is_ok(),
        "FLOAT" | "NUMBER" => value.parse::<f64>().is_ok_and(f64::is_finite),
        _ => false,
    }
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    device_id: u32,
    sink: Sink,
    max_bytes: usize,
    notify: Option<crate::listeners::Notify>,
) -> mlua::Result<Rc<RefCell<VariableStore>>> {
    let store = Rc::new(RefCell::new(VariableStore {
        next: 1001,
        ..VariableStore::default()
    }));
    let variables: Table = lua.globals().get("Variables")?;
    let add_store = store.clone();
    let add_table = variables.clone();
    let add_sink = sink.clone();
    c4.set(
        "AddVariable",
        lua.create_function(
            move |_,
                  (_this, input, value, kind, readonly, hidden): (
                Table,
                Value,
                String,
                String,
                Option<bool>,
                Option<bool>,
            )| {
                let (id, name) = identifier(input)?;
                let mut store = add_store.borrow_mut();
                if store.values.len() >= 4096
                    || name.len().saturating_add(value.len()) > max_bytes
                    || !valid(&value, &kind)
                    || store.values.values().any(|v| v.name == name)
                    || id.is_some_and(|id| store.values.contains_key(&id))
                {
                    return Ok(MultiValue::from_vec(vec![Value::Boolean(false)]));
                }
                let id = match id {
                    Some(id) => id,
                    None => {
                        while store.values.contains_key(&store.next) {
                            store.next = store.next.checked_add(1).ok_or_else(|| {
                                mlua::Error::RuntimeError("variable ID space exhausted".into())
                            })?;
                        }
                        let id = store.next;
                        store.next = store.next.checked_add(1).ok_or_else(|| {
                            mlua::Error::RuntimeError("variable ID space exhausted".into())
                        })?;
                        id
                    }
                };
                let variable = DriverVariable {
                    id,
                    name: name.clone(),
                    value: value.clone(),
                    kind,
                    readonly: readonly.unwrap_or(false),
                    hidden: hidden.unwrap_or(false),
                };
                add_sink(HostEffect::VariableAdded {
                    device_id,
                    variable: variable.clone(),
                })?;
                add_table.set(name, value)?;
                store.values.insert(id, variable);
                Ok(MultiValue::from_vec(vec![
                    Value::Boolean(true),
                    Value::Integer(id.into()),
                ]))
            },
        )?,
    )?;
    let set_store = store.clone();
    let set_table = variables.clone();
    let set_sink = sink.clone();
    c4.set(
        "SetVariable",
        lua.create_function(move |lua, (_this, input, value): (Table, Value, String)| {
            let mut store = set_store.borrow_mut();
            let Some(id) = lookup(&store, input)? else {
                return Ok(());
            };
            let variable = store.values.get_mut(&id).expect("looked up");
            if value.len() > max_bytes || !valid(&value, &variable.kind) {
                return Err(mlua::Error::RuntimeError(
                    "invalid driver variable value".into(),
                ));
            }
            let changed = variable.value != value;
            set_sink(HostEffect::VariableChanged {
                device_id,
                variable_id: id,
                value: value.clone(),
            })?;
            set_table.set(variable.name.as_str(), value.as_str())?;
            variable.value = value;
            drop(store);
            if changed && let Some(notify) = notify.as_ref() {
                notify(lua, id)?;
            }
            // Self writes do not invoke OnVariableChanged (documented contract).
            Ok(())
        })?,
    )?;
    let delete_store = store.clone();
    let delete_table = variables.clone();
    let delete_sink = sink;
    c4.set(
        "DeleteVariable",
        lua.create_function(move |_, (_this, input): (Table, Value)| {
            let mut store = delete_store.borrow_mut();
            if let Some(id) = lookup(&store, input)? {
                let variable = store.values.get(&id).expect("looked up");
                delete_sink(HostEffect::VariableDeleted {
                    device_id,
                    variable_id: id,
                })?;
                delete_table.set(variable.name.as_str(), Value::Nil)?;
                store.values.remove(&id);
            }
            Ok(())
        })?,
    )?;
    for name in ["GetVariable", "GetDeviceVariable"] {
        let get_store = store.clone();
        c4.set(
            name,
            lua.create_function(move |lua, (_this, owner, id): (Table, u32, u32)| {
                let store = get_store.borrow();
                let value = (owner == device_id)
                    .then(|| store.values.get(&id))
                    .flatten();
                match value {
                    Some(value) => Ok(MultiValue::from_vec(vec![Value::String(
                        lua.create_string(&value.value)?,
                    )])),
                    None if name == "GetVariable" => Ok(MultiValue::new()),
                    None => Ok(MultiValue::from_vec(vec![Value::Nil])),
                }
            })?,
        )?;
    }
    Ok(store)
}
