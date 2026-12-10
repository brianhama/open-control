//! Native item-state storage on explicit state.db copies.
//! Opening stays read-only unless the caller selects `open_working` explicitly.
use crate::{Database, Error, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, types::ValueRef};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Debug)]
pub struct StateReadLimits {
    pub max_key_bytes: usize,
    pub max_value_bytes: usize,
}
impl Default for StateReadLimits {
    fn default() -> Self {
        Self {
            max_key_bytes: 64 * 1024,
            max_value_bytes: 32 * 1024 * 1024,
        }
    }
}

/// Bounds for aggregate state enumeration, including the returned pair storage.
#[derive(Clone, Copy, Debug)]
pub struct StateListLimits {
    pub max_entries: usize,
    pub max_total_bytes: usize,
}
impl Default for StateListLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_total_bytes: 64 * 1024 * 1024,
        }
    }
}

pub type StateEntry = (Vec<u8>, Vec<u8>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateRead {
    Missing,
    Null,
    Text(Vec<u8>),
}

/// An explicit local atomic batch. Native queue submission timing is separate
/// from this synchronous, committed storage operation.
#[derive(Clone, Copy, Debug)]
pub enum StateMutation<'a> {
    Write {
        device_id: u32,
        key: &'a [u8],
        value: &'a [u8],
    },
    Delete {
        device_id: u32,
        key: &'a [u8],
    },
    DeleteAll {
        device_id: u32,
    },
}

/// A facade for a caller-provisioned state database. Opening never creates a
/// file or runs migrations. `open_existing` and `create_working_copy` return
/// read-only handles; `open_working` explicitly enables transactional updates.
pub struct DriverStateStore {
    connection: Connection,
    limits: StateReadLimits,
    writable: bool,
}

impl DriverStateStore {
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_existing_with_limits(path, StateReadLimits::default())
    }

    pub fn open_existing_with_limits(
        path: impl AsRef<Path>,
        limits: StateReadLimits,
    ) -> Result<Self> {
        Self::open(path.as_ref(), limits, false)
    }

    pub fn open_working(path: impl AsRef<Path>, limits: StateReadLimits) -> Result<Self> {
        Self::open(path.as_ref(), limits, true)
    }

    fn open(path: &Path, limits: StateReadLimits, writable: bool) -> Result<Self> {
        let connection = Connection::open_with_flags(
            path,
            (if writable {
                OpenFlags::SQLITE_OPEN_READ_WRITE
            } else {
                OpenFlags::SQLITE_OPEN_READ_ONLY
            }) | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA trusted_schema=OFF;")?;
        if !writable {
            connection.execute_batch("PRAGMA query_only=ON;")?;
        }
        let transaction = connection.unchecked_transaction()?;
        verify_schema(&transaction)?;
        transaction.commit()?;
        Ok(Self {
            connection,
            limits,
            writable,
        })
    }

    /// Lossless SQLite backup to a new path, retaining unknown tables, columns,
    /// indexes, triggers and committed WAL data. An existing path is refused.
    pub fn create_working_copy(source: &Database, destination: impl AsRef<Path>) -> Result<Self> {
        let transaction = source.connection.unchecked_transaction()?;
        verify_schema(&transaction)?;
        transaction.commit()?;
        source.export_copy(destination.as_ref())?;
        Self::open_existing(destination)
    }

    /// Reads observed item_state identity (item_id, name). Absence is None;
    /// present empty TEXT is Some(empty). TEXT is returned as exact SQLite
    /// bytes. Keys accept strings or raw bytes because source TEXT keys are not
    /// universally UTF-8. No UTF-8 normalization occurs. NULL and non-TEXT conversions are
    /// deliberately rejected. The caller separately rejects encrypted reads.
    pub fn read(&self, device_id: u32, key: impl AsRef<[u8]>) -> Result<Option<Vec<u8>>> {
        match self.read_impl(device_id, key.as_ref(), false)? {
            StateRead::Missing => Ok(None),
            StateRead::Null => Err(Error::StateValueType {
                storage_type: "null".into(),
            }),
            StateRead::Text(value) => Ok(Some(value)),
        }
    }

    /// Uses SQLite's own text conversion, as sqlite3_column_text does in the
    /// native SQL facade. NULL is retained separately from a missing row. Text
    /// bytes remain lossless here; native C-string truncation belongs to the ABI
    /// adapter. The strict `read` method keeps its existing storage-type policy.
    pub fn read_as_sqlite_text(&self, device_id: u32, key: impl AsRef<[u8]>) -> Result<StateRead> {
        self.read_impl(device_id, key.as_ref(), true)
    }

    fn read_impl(&self, device_id: u32, key: &[u8], convert: bool) -> Result<StateRead> {
        if key.len() > self.limits.max_key_bytes {
            return Err(Error::Limit {
                kind: "state key bytes",
                limit: self.limits.max_key_bytes,
            });
        }
        let transaction = self.connection.unchecked_transaction()?;
        verify_schema(&transaction)?;
        // Size and identity are checked in the same read snapshot as the value.
        // CAST to BLOB measures bytes after embedded NUL, unlike length(TEXT).
        let metadata = if convert {
            "SELECT count(*),typeof(cast(value AS TEXT)),length(cast(cast(value AS TEXT) AS blob)) FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY"
        } else {
            "SELECT count(*),typeof(value),length(cast(value AS blob)) FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY"
        };
        let (count, storage, bytes): (u64, String, Option<u64>) =
            transaction.query_row(metadata, (i64::from(device_id), key), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        if count == 0 {
            transaction.commit()?;
            return Ok(StateRead::Missing);
        }
        if count != 1 {
            return Err(Error::AmbiguousState);
        }
        if storage == "null" {
            transaction.commit()?;
            return Ok(StateRead::Null);
        }
        if storage != "text" {
            return Err(Error::StateValueType {
                storage_type: storage,
            });
        }
        if bytes.is_none_or(|n| n > self.limits.max_value_bytes as u64) {
            return Err(Error::Limit {
                kind: "state value bytes",
                limit: self.limits.max_value_bytes,
            });
        }
        let query = if convert {
            "SELECT cast(value AS TEXT) FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY"
        } else {
            "SELECT value FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY"
        };
        let result = transaction.query_row(query, (i64::from(device_id), key), |row| match row
            .get_ref(0)?
        {
            ValueRef::Text(bytes) => Ok(bytes.to_vec()),
            _ => Err(rusqlite::Error::InvalidColumnType(
                0,
                "value".into(),
                row.get_ref(0)?.data_type(),
            )),
        })?;
        transaction.commit()?;
        Ok(StateRead::Text(result))
    }

    pub fn write(&mut self, device_id: u32, key: &[u8], value: &[u8]) -> Result<()> {
        self.apply(&[StateMutation::Write {
            device_id,
            key,
            value,
        }])
    }

    /// Deletes one item/key identity. Missing identities are successful no-ops.
    pub fn delete(&mut self, device_id: u32, key: &[u8]) -> Result<()> {
        self.apply(&[StateMutation::Delete { device_id, key }])
    }

    /// Deletes all item state except the exact reserved key [:default:].
    pub fn delete_all(&mut self, device_id: u32) -> Result<()> {
        self.apply(&[StateMutation::DeleteAll { device_id }])
    }

    /// Commits all operations together, or rolls all of them back on failure.
    /// Limits are checked before a write lock. The native API's asynchronous
    /// submission does not imply that several native calls form a transaction.
    pub fn apply(&mut self, operations: &[StateMutation<'_>]) -> Result<()> {
        if !self.writable {
            return Err(Error::Invalid("native state store is read-only".into()));
        }
        if operations.len() > 10_000 {
            return Err(Error::Limit {
                kind: "state batch operations",
                limit: 10_000,
            });
        }
        let mut total = 0usize;
        for operation in operations {
            let (key, value) = match operation {
                StateMutation::Write { key, value, .. } => (*key, *value),
                StateMutation::Delete { key, .. } => (*key, &[][..]),
                StateMutation::DeleteAll { .. } => (&[][..], &[][..]),
            };
            check_limit(key.len(), self.limits.max_key_bytes, "state key bytes")?;
            check_limit(
                value.len(),
                self.limits.max_value_bytes,
                "state value bytes",
            )?;
            total = total
                .saturating_add(key.len())
                .saturating_add(value.len())
                .saturating_add(std::mem::size_of::<StateMutation<'_>>());
            check_limit(total, 64 * 1024 * 1024, "state batch bytes")?;
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_schema(&transaction)?;
        for operation in operations {
            match operation {
                StateMutation::Write {
                    device_id,
                    key,
                    value,
                } => {
                    let exists: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY)", (i64::from(*device_id), key), |row| row.get(0))?;
                    if exists {
                        transaction.execute("UPDATE item_state SET value=cast(?3 AS TEXT) WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY", (i64::from(*device_id), key, value))?;
                    } else {
                        transaction.execute("INSERT INTO item_state(item_id,name,value) VALUES(?1,cast(?2 AS TEXT),cast(?3 AS TEXT))", (i64::from(*device_id), key, value))?;
                    }
                }
                StateMutation::Delete { device_id, key } => {
                    transaction.execute("DELETE FROM item_state WHERE item_id=?1 AND name=cast(?2 AS TEXT) COLLATE BINARY", (i64::from(*device_id), key))?;
                }
                StateMutation::DeleteAll { device_id } => {

                    transaction.execute("DELETE FROM item_state WHERE item_id=?1 AND name != '[:default:]' COLLATE BINARY", [i64::from(*device_id)])?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Lists exact key/value TEXT bytes, including empty values and reserved
    /// keys, in stable local row-ID order. No native ordering promise is made.
    pub fn list(&self, device_id: u32) -> Result<Vec<StateEntry>> {
        self.list_with_limits(device_id, StateListLimits::default())
    }

    /// Enumerates raw TEXT names without interpreting or copying values.
    /// This supports native clear's C-string key conversion even when a row's
    /// value is NULL or an otherwise unsupported storage class. Bounds count
    /// Vec storage for every key, including an empty key, before each copy.
    pub fn list_keys_with_limits(
        &self,
        device_id: u32,
        limits: StateListLimits,
    ) -> Result<Vec<Vec<u8>>> {
        let transaction = self.connection.unchecked_transaction()?;
        verify_schema(&transaction)?;
        let mut keys = Vec::new();
        let mut total = 0usize;
        {
            let mut query =
                transaction.prepare("SELECT name FROM item_state WHERE item_id=?1 ORDER BY id")?;
            let mut rows = query.query([i64::from(device_id)])?;
            while let Some(row) = rows.next()? {
                check_limit(
                    keys.len().saturating_add(1),
                    limits.max_entries,
                    "state list entries",
                )?;
                let key = match row.get_ref(0)? {
                    ValueRef::Text(bytes) => bytes,
                    _ => return Err(Error::Invalid("unverified state key storage type".into())),
                };
                check_limit(key.len(), self.limits.max_key_bytes, "state key bytes")?;
                total = total
                    .saturating_add(std::mem::size_of::<Vec<u8>>())
                    .saturating_add(key.len());
                check_limit(total, limits.max_total_bytes, "state list bytes")?;
                keys.push(key.to_vec());
            }
        }
        transaction.commit()?;
        Ok(keys)
    }

    pub fn list_with_limits(
        &self,
        device_id: u32,
        limits: StateListLimits,
    ) -> Result<Vec<StateEntry>> {
        let transaction = self.connection.unchecked_transaction()?;
        verify_schema(&transaction)?;
        let mut entries = Vec::new();
        let mut total = 0usize;
        {
            let mut query = transaction
                .prepare("SELECT name,value FROM item_state WHERE item_id=?1 ORDER BY id")?;
            let mut rows = query.query([i64::from(device_id)])?;
            while let Some(row) = rows.next()? {
                check_limit(
                    entries.len().saturating_add(1),
                    limits.max_entries,
                    "state list entries",
                )?;
                let key = match row.get_ref(0)? {
                    ValueRef::Text(bytes) => bytes,
                    _ => return Err(Error::Invalid("unverified state key storage type".into())),
                };
                let value = match row.get_ref(1)? {
                    ValueRef::Text(bytes) => bytes,
                    other => {
                        return Err(Error::StateValueType {
                            storage_type: other.data_type().to_string().to_lowercase(),
                        });
                    }
                };
                check_limit(key.len(), self.limits.max_key_bytes, "state key bytes")?;
                check_limit(
                    value.len(),
                    self.limits.max_value_bytes,
                    "state value bytes",
                )?;
                total = total
                    .saturating_add(std::mem::size_of::<StateEntry>())
                    .saturating_add(key.len())
                    .saturating_add(value.len());
                check_limit(total, limits.max_total_bytes, "state list bytes")?;
                entries.push((key.to_vec(), value.to_vec()));
            }
        }
        transaction.commit()?;
        Ok(entries)
    }
}

fn check_limit(size: usize, limit: usize, kind: &'static str) -> Result<()> {
    if size > limit {
        Err(Error::Limit { kind, limit })
    } else {
        Ok(())
    }
}

fn verify_schema(connection: &Connection) -> Result<()> {
    let encoding: String = connection.pragma_query_value(None, "encoding", |row| row.get(0))?;
    if encoding != "UTF-8" {
        return Err(Error::Invalid(
            "unverified state database text encoding".into(),
        ));
    }
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != 0 {
        return Err(Error::UnsupportedStateVersion(version));
    }
    for (table, owner) in [("item_state", "item_id"), ("plugin_state", "plugin_name")] {
        let kinds = connection
            .prepare("SELECT type FROM pragma_table_list WHERE schema='main' AND name=?1")?
            .query_map([table], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if kinds != ["table"] {
            return Err(Error::Invalid(format!(
                "state table {table} is missing or not an ordinary table"
            )));
        }
        let columns = connection
            .prepare("SELECT name,type,\"notnull\",pk,hidden FROM pragma_table_xinfo(?1)")?
            .query_map([table], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (name, kind, not_null, primary) in [
            ("id", "INTEGER", true, 1),
            (
                owner,
                if owner == "item_id" {
                    "INTEGER"
                } else {
                    "TEXT"
                },
                true,
                0,
            ),
            ("name", "TEXT", true, 0),
            ("value", "TEXT", false, 0),
        ] {
            if !columns.iter().any(|c| {
                c.0 == name
                    && c.1.eq_ignore_ascii_case(kind)
                    && c.2 == not_null
                    && c.3 == primary
                    && c.4 == 0
            }) {
                return Err(Error::Invalid(format!(
                    "unverified state column: {table}.{name}"
                )));
            }
        }
        let indexes = connection
            .prepare("SELECT name FROM pragma_index_list(?1) WHERE \"unique\"=1 AND partial=0")?
            .query_map([table], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut identity = false;
        for index in indexes {
            let keys = connection
                .prepare("SELECT name,coll FROM pragma_index_xinfo(?1) WHERE key=1 ORDER BY seqno")?
                .query_map([index], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if keys
                == [
                    (Some(owner.into()), "BINARY".into()),
                    (Some("name".into()), "BINARY".into()),
                ]
            {
                identity = true;
            }
        }
        if !identity {
            return Err(Error::Invalid(format!(
                "state table {table} lacks verified unique BINARY identity"
            )));
        }
    }
    Ok(())
}
