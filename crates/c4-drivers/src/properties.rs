//! Stateful DriverWorks property visibility attributes. Native PUC wrapper
//! 0x87ce0 and core 0x174bb0: missing/equal values do not mutate or notify.
use mlua::{Lua, Table, Value};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub(crate) type Attributes = Rc<RefCell<BTreeMap<String, u32>>>;

fn native_integer(value: f64) -> u32 {

    let truncated = value.trunc();
    if value.is_finite() && truncated >= i32::MIN as f64 && truncated <= i32::MAX as f64 {
        truncated as i32 as u32
    } else {
        i32::MIN as u32
    }
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    metadata: &crate::DriverMetadata,
    sink: crate::variables::Sink,
    max_bytes: usize,
) -> mlua::Result<Attributes> {
    let attributes = Rc::new(RefCell::new(
        metadata
            .properties
            .iter()
            .map(|p| (p.name.clone(), 0))
            .collect::<BTreeMap<_, _>>(),
    ));
    let update = attributes.clone();
    c4.set(
        "SetPropertyAttribs",
        lua.create_function(move |lua, (_this, name, flags): (Table, Value, Value)| {
            // The native argument checker accepts Lua strings/numbers and ignores
            // other invalid argument types without synthesizing a property.
            let Some(name) = lua.coerce_string(name)? else {
                return Ok(());
            };
            let Some(flags) = lua.coerce_number(flags)? else {
                return Ok(());
            };
            let bytes = name.as_bytes();
            let bytes = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())];
            if bytes.len() > max_bytes {
                return Err(mlua::Error::RuntimeError(
                    "property attribute byte limit exceeded".into(),
                ));
            }
            let Ok(name) = std::str::from_utf8(bytes) else {
                return Ok(());
            };
            let flags = native_integer(flags);
            if update
                .borrow()
                .get(name)
                .is_none_or(|current| *current == flags)
            {
                return Ok(());
            }
            // Reserve effect capacity before changing state. This captures the
            // native property notification; it is not a Composer delivery receipt.
            sink(crate::HostEffect::PropertyAttributesChanged {
                name: name.to_owned(),
                attributes: flags,
            })?;
            update.borrow_mut().insert(name.to_owned(), flags);
            Ok(())
        })?,
    )?;
    Ok(attributes)
}
