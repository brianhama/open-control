use c4_crypto::{LegacyAesCodec, LegacyAesError};
use c4_project::{DriverStateStore, StateListLimits, StateRead, StateReadLimits};
use mlua::{Lua, MultiValue, Table, Value};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use zeroize::Zeroizing;

fn error(message: &'static str) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

struct Store {
    database: DriverStateStore,
    key_path: Option<PathBuf>,
    codec: Option<LegacyAesCodec>,
    device_id: u32,
    max_bytes: usize,
}

impl Store {
    fn commit(&mut self, key: &[u8], value: &[u8]) -> mlua::Result<()> {
        let rows = Zeroizing::new(
            self.database
                .list_with_limits(
                    self.device_id,
                    StateListLimits {
                        max_entries: 4096,
                        max_total_bytes: self.max_bytes,
                    },
                )
                .map_err(|_| error("native persistence store limit exceeded"))?,
        );
        let existing = rows.iter().position(|(name, _)| name == key);
        let total = rows
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != existing)
            .fold(0usize, |total, (_, (name, bytes))| {
                total
                    .saturating_add(48)
                    .saturating_add(name.len())
                    .saturating_add(bytes.len())
            });
        if (existing.is_none() && rows.len() >= 4096)
            || total
                .saturating_add(48)
                .saturating_add(key.len())
                .saturating_add(value.len())
                > self.max_bytes
        {
            return Err(error("native persistence store limit exceeded"));
        }
        self.database
            .write(self.device_id, key, value)
            .map_err(|_| error("native persistence write failed"))
    }

    fn codec(&mut self) -> mlua::Result<&LegacyAesCodec> {
        if self.codec.is_none() {
            let path = self.key_path.as_ref().ok_or_else(|| {
                error("encrypted persistence requires an explicit legacy AES key")
            })?;
            self.codec = Some(
                LegacyAesCodec::from_key_file(path)
                    .map_err(|_| error("persistence AES credential could not be loaded"))?,
            );
        }
        Ok(self.codec.as_ref().expect("initialized codec"))
    }

    fn read(&mut self, key: &[u8], encrypted: bool) -> mlua::Result<Option<Zeroizing<Vec<u8>>>> {
        let mut bytes = match self
            .database
            .read_as_sqlite_text(self.device_id, key)
            .map_err(|_| error("native persistence read failed"))?
        {
            StateRead::Missing | StateRead::Null => return Ok(None),
            StateRead::Text(bytes) => bytes,
        };
        // Native get_field_value<std::string> constructs from SQLite's char*.
        // The storage layer remains lossless; the Lua/native adapter truncates.
        bytes.truncate(bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len()));
        if !encrypted {
            return Ok(Some(Zeroizing::new(bytes)));
        }
        let max = self.max_bytes;
        match self.codec()?.decrypt(&bytes, max) {
            Ok(value) => Ok(Some(value)),
            Err(LegacyAesError::EmptyInput | LegacyAesError::InvalidEnvelope) => Ok(None),
            Err(_) => Err(error("native persistence decryption byte limit exceeded")),
        }
    }

    fn write(&mut self, key: &[u8], bytes: &[u8], encrypted: bool) -> mlua::Result<()> {
        if encrypted {
            let max = self.max_bytes;
            let encoded = match self.codec()?.encrypt(bytes, max) {
                Ok(value) => value,
                // Native itemStateUpdate returns false; Lua discards its bool.
                Err(LegacyAesError::EmptyInput) => return Ok(()),
                Err(_) => {
                    return Err(error(
                        "native persistence encryption failed or exceeded byte limit",
                    ));
                }
            };

            self.commit(
                key,
                encoded
                    .trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{0b}' | '\u{0c}'))
                    .as_bytes(),
            )
        } else {
            self.commit(key, bytes)
        }
    }
}

fn key(value: &mlua::String, max: usize) -> mlua::Result<Vec<u8>> {
    let bytes = value.as_bytes();
    let bytes = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())];
    if bytes.len() > max.min(65536) {
        return Err(error("native persistence key byte limit exceeded"));
    }
    Ok(bytes.to_vec())
}

pub(crate) fn install(lua: &Lua, c4: &Table, config: &crate::RuntimeConfig) -> mlua::Result<()> {
    let max = config.max_effect_bytes.min(config.memory_limit_bytes);
    let path = config
        .persistence_database
        .as_ref()
        .ok_or_else(|| error("native persistence requires an explicit working database"))?;
    let database = DriverStateStore::open_working(
        path,
        StateReadLimits {
            max_key_bytes: max.min(65536),
            max_value_bytes: max,
        },
    )
    .map_err(|_| error("native persistence working database could not be opened"))?;
    let store = Rc::new(RefCell::new(Store {
        database,
        key_path: config
            .encryption
            .as_ref()
            .and_then(|c| c.legacy_aes_key_path.clone()),
        codec: None,
        device_id: config.device_id,
        max_bytes: max,
    }));

    let set_store = store.clone();
    c4.set("PersistSetValue", lua.create_function(move |_, (_this, name, value, encrypted): (Table, mlua::String, Value, Option<bool>)| {
        let name = key(&name, max)?;
        if matches!(value, Value::Nil) { return Err(error("unsupported type: nil")); }
        let bytes = Zeroizing::new(crate::utility::encode_persistence(value, max)?);
        set_store.borrow_mut().write(&name, &bytes, encrypted.unwrap_or(false))
    })?)?;
    let get_store = store.clone();
    c4.set(
        "PersistGetValue",
        lua.create_function(
            move |lua, (_this, name, encrypted): (Table, mlua::String, Option<bool>)| {
                let name = key(&name, max)?;
                let bytes = get_store
                    .borrow_mut()
                    .read(&name, encrypted.unwrap_or(false))?;
                match bytes {
                    Some(bytes) if !bytes.is_empty() => Ok(MultiValue::from_vec(vec![
                        crate::utility::decode_persistence(lua, &bytes, max)?,
                    ])),
                    _ => Ok(MultiValue::new()),
                }
            },
        )?,
    )?;
    let all_store = store.clone();
    c4.set(
        "PersistGetValues",
        lua.create_function(move |lua, _this: Table| {
            let rows = Zeroizing::new({
                let store = all_store.borrow();
                store
                    .database
                    .list_with_limits(
                        store.device_id,
                        StateListLimits {
                            max_entries: 4096,
                            max_total_bytes: max,
                        },
                    )
                    .map_err(|_| {
                        error("native persistence enumeration failed or exceeded limits")
                    })?
            });
            if rows.is_empty() {
                return Ok(MultiValue::new());
            }
            let table = lua.create_table()?;
            for (name, bytes) in rows.iter() {
                let name = &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())];
                let bytes = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())];
                table.raw_set(
                    lua.create_string(name)?,
                    crate::utility::decode_persistence(lua, bytes, max)?,
                )?;
            }
            Ok(MultiValue::from_vec(vec![Value::Table(table)]))
        })?,
    )?;
    let delete_store = store.clone();
    c4.set(
        "PersistDeleteValue",
        lua.create_function(move |_, (_this, name): (Table, mlua::String)| {
            let name = key(&name, max)?;
            let mut store = delete_store.borrow_mut();
            let id = store.device_id;
            store
                .database
                .delete(id, &name)
                .map_err(|_| error("native persistence delete failed"))
        })?,
    )?;
    c4.set(
        "PersistDeleteAll",
        lua.create_function(move |_, _this: Table| {
            let mut store = store.borrow_mut();
            let id = store.device_id;
            store
                .database
                .delete_all(id)
                .map_err(|_| error("native persistence clear failed"))
        })?,
    )?;
    Ok(())
}
