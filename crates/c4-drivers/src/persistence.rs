//! Documented DriverWorks persistence API on an explicitly configured OpenControl
//! database. This schema and synchronous commit policy are local choices, not
//! a reconstruction of the native state.db representation or save thread.
use std::{
    cell::RefCell, collections::HashSet, fs::OpenOptions, path::Path, rc::Rc, time::Duration,
};

use mlua::{Lua, Table, Value};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

const APPLICATION_ID: i64 = 0x4334_5053;
const MAX_VALUES: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
enum StoredValue {
    Boolean(bool),
    Number(f64),
    String(Vec<u8>),
    Table(Vec<(StoredValue, StoredValue)>),
}

struct Budget {
    bytes: usize,
    nodes: usize,
    active: HashSet<usize>,
}

impl Budget {
    fn charge(&mut self, bytes: usize, depth: usize) -> mlua::Result<()> {
        if depth > 32 || self.nodes == 0 || bytes > self.bytes {
            return Err(error("driver persistence value limit exceeded"));
        }
        self.nodes -= 1;
        self.bytes -= bytes;
        Ok(())
    }
}

fn error(message: &str) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

fn encode(value: Value, depth: usize, budget: &mut Budget) -> mlua::Result<StoredValue> {
    budget.charge(32, depth)?;
    match value {
        Value::Boolean(v) => Ok(StoredValue::Boolean(v)),
        Value::Integer(v) => Ok(StoredValue::Number(v as f64)),
        Value::Number(v) if v.is_finite() => Ok(StoredValue::Number(v)),
        Value::String(v) => {
            budget.charge(v.as_bytes().len().saturating_mul(4), depth)?;
            Ok(StoredValue::String(v.as_bytes().to_vec()))
        }
        Value::Table(table) => {
            let pointer = table.to_pointer() as usize;
            if !budget.active.insert(pointer) {
                return Err(error("recursive persistence table"));
            }
            let mut values = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                if !matches!(
                    key,
                    Value::Boolean(_) | Value::Integer(_) | Value::Number(_) | Value::String(_)
                ) {
                    return Err(error("unsupported persistence table key"));
                }
                values.push((
                    encode(key, depth + 1, budget)?,
                    encode(value, depth + 1, budget)?,
                ));
            }
            budget.active.remove(&pointer);
            Ok(StoredValue::Table(values))
        }
        _ => Err(error(
            "persistence requires finite numbers, strings, booleans or tables",
        )),
    }
}

fn decode(lua: &Lua, value: StoredValue, depth: usize, budget: &mut Budget) -> mlua::Result<Value> {
    budget.charge(32, depth)?;
    Ok(match value {
        StoredValue::Boolean(v) => Value::Boolean(v),
        StoredValue::Number(v) if v.is_finite() => Value::Number(v),
        StoredValue::Number(_) => return Err(error("non-finite persisted number")),
        StoredValue::String(v) => {
            budget.charge(v.len().saturating_mul(4), depth)?;
            Value::String(lua.create_string(v)?)
        }
        StoredValue::Table(values) => {
            let table = lua.create_table()?;
            for (key, value) in values {
                if matches!(key, StoredValue::Table(_)) {
                    return Err(error("invalid persisted table key"));
                }
                table.raw_set(
                    decode(lua, key, depth + 1, budget)?,
                    decode(lua, value, depth + 1, budget)?,
                )?;
            }
            Value::Table(table)
        }
    })
}

struct Store {
    connection: Connection,
    device_id: u32,
    max_bytes: usize,
}

impl Store {
    fn open(path: &Path, device_id: u32, max_bytes: usize) -> mlua::Result<Self> {
        if path.as_os_str().is_empty() || path == Path::new(":memory:") {
            return Err(error(
                "driver persistence requires an explicit database file path",
            ));
        }

        let created = match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(file) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    file.set_permissions(std::fs::Permissions::from_mode(0o600))
                        .map_err(mlua::Error::external)?;
                }
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata = std::fs::symlink_metadata(path).map_err(mlua::Error::external)?;
                if !metadata.is_file() || metadata.file_type().is_symlink() {
                    return Err(error("driver persistence requires a regular file"));
                }
                false
            }
            Err(e) => return Err(mlua::Error::external(e)),
        };
        // macOS exposes /var and /tmp through symlinks. Resolve configured
        // parent aliases before SQLite's no-follow check; the final path was
        // already required to be an ordinary non-symlink file above.
        let canonical = std::fs::canonicalize(path).map_err(mlua::Error::external)?;
        let connection = Connection::open_with_flags(
            canonical,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(mlua::Error::external)?;
        connection
            .busy_timeout(Duration::from_millis(100))
            .map_err(mlua::Error::external)?;
        connection
            .execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")
            .map_err(mlua::Error::external)?;
        if created {
            connection
                .execute_batch(
                    "BEGIN IMMEDIATE;
                 PRAGMA application_id=1127501907;
                 PRAGMA user_version=1;
                 CREATE TABLE driver_values (
                    device_id INTEGER NOT NULL,
                    name TEXT NOT NULL,
                    value BLOB NOT NULL,
                    PRIMARY KEY(device_id,name)
                 ) WITHOUT ROWID;
                 COMMIT;",
                )
                .map_err(mlua::Error::external)?;
        }
        let application_id: i64 = connection
            .pragma_query_value(None, "application_id", |r| r.get(0))
            .map_err(mlua::Error::external)?;
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(mlua::Error::external)?;
        if application_id != APPLICATION_ID || version != 1 {
            return Err(error("not a supported OpenControl driver persistence database"));
        }
        Ok(Self {
            connection,
            device_id,
            max_bytes,
        })
    }

    fn name(&self, name: &str) -> mlua::Result<()> {
        if name.is_empty() || name.len() > 1024 || name.contains('\0') {
            return Err(error("invalid driver persistence name"));
        }
        Ok(())
    }

    fn set(&mut self, name: &str, bytes: &[u8]) -> mlua::Result<()> {
        self.name(name)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(mlua::Error::external)?;
        let (count, total): (usize, usize) = tx.query_row(
            "SELECT COUNT(*), COALESCE(SUM(length(name)+length(value)),0) FROM driver_values WHERE device_id=?1 AND name<>?2",
            params![self.device_id, name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).map_err(mlua::Error::external)?;
        if count >= MAX_VALUES
            || total.saturating_add(name.len()).saturating_add(bytes.len())
                > self.max_bytes.saturating_mul(8)
        {
            return Err(error("driver persistence store limit exceeded"));
        }
        tx.execute(
            "INSERT INTO driver_values(device_id,name,value) VALUES (?1,?2,?3) ON CONFLICT(device_id,name) DO UPDATE SET value=excluded.value",
            params![self.device_id, name, bytes],
        ).map_err(mlua::Error::external)?;
        tx.commit().map_err(mlua::Error::external)
    }

    fn get(&self, name: &str) -> mlua::Result<Option<StoredValue>> {
        self.name(name)?;
        // Bound reads even if a private database has been edited externally.
        let record: Option<(Option<Vec<u8>>, usize)> = self
            .connection
            .query_row(
                "SELECT CASE WHEN length(value)<=?3 THEN value ELSE NULL END,length(value) FROM driver_values WHERE device_id=?1 AND name=?2",
                params![self.device_id, name, self.max_bytes],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(mlua::Error::external)?;
        let Some((bytes, length)) = record else {
            return Ok(None);
        };
        if length > self.max_bytes {
            return Err(error("driver persistence value limit exceeded"));
        }
        bytes
            .map(|bytes| serde_json::from_slice(&bytes).map_err(mlua::Error::external))
            .transpose()
    }
}

fn configured(store: &Option<RefCell<Store>>) -> mlua::Result<&RefCell<Store>> {
    store
        .as_ref()
        .ok_or_else(|| error("driver persistence requires an explicit persistence_path"))
}

fn require_plain(encrypted: Option<bool>) -> mlua::Result<()> {
    if encrypted == Some(true) {
        return Err(error("encrypted driver persistence is not implemented"));
    }
    Ok(())
}

pub(crate) fn install(lua: &Lua, c4: &Table, config: &crate::RuntimeConfig) -> mlua::Result<()> {
    let store = Rc::new(
        config
            .persistence_path
            .as_ref()
            .map(|path| {
                Store::open(path, config.device_id, config.max_effect_bytes).map(RefCell::new)
            })
            .transpose()?,
    );
    let set_store = store.clone();
    let max_bytes = config.max_effect_bytes;
    c4.set(
        "PersistSetValue",
        lua.create_function(
            move |_, (_this, name, value, encrypted): (Table, String, Value, Option<bool>)| {
                require_plain(encrypted)?;
                let store = configured(&set_store)?;
                let value = encode(
                    value,
                    0,
                    &mut Budget {
                        bytes: max_bytes,
                        nodes: 4096,
                        active: HashSet::new(),
                    },
                )?;
                let bytes = crate::worker::encode_bounded(&value, max_bytes)
                    .map_err(mlua::Error::external)?;
                store.borrow_mut().set(&name, &bytes)
            },
        )?,
    )?;
    let get_store = store.clone();
    c4.set(
        "PersistGetValue",
        lua.create_function(
            move |lua, (_this, name, encrypted): (Table, String, Option<bool>)| {
                require_plain(encrypted)?;
                let value = configured(&get_store)?.borrow().get(&name)?;
                value
                    .map(|value| {
                        decode(
                            lua,
                            value,
                            0,
                            &mut Budget {
                                bytes: max_bytes,
                                nodes: 4096,
                                active: HashSet::new(),
                            },
                        )
                    })
                    .transpose()
                    .map(|v| v.unwrap_or(Value::Nil))
            },
        )?,
    )?;
    let delete_store = store.clone();
    c4.set(
        "PersistDeleteValue",
        lua.create_function(move |_, (_this, name): (Table, String)| {
            let store = configured(&delete_store)?.borrow();
            store.name(&name)?;
            store
                .connection
                .execute(
                    "DELETE FROM driver_values WHERE device_id=?1 AND name=?2",
                    params![store.device_id, name],
                )
                .map_err(mlua::Error::external)?;
            Ok(())
        })?,
    )?;
    c4.set(
        "PersistDeleteAll",
        lua.create_function(move |_, _this: Table| {
            let store = configured(&store)?.borrow();
            store
                .connection
                .execute(
                    "DELETE FROM driver_values WHERE device_id=?1",
                    [store.device_id],
                )
                .map_err(mlua::Error::external)?;
            Ok(())
        })?,
    )?;
    Ok(())
}
