//! The generic snapshot preserves unfamiliar columns, SQLite value types, and
//! non-UTF-8 text. Typed project views are deliberately limited to observed
//! schema version 4; numeric type tags remain opaque until behavior is verified.
//! Database sources stay read-only. Explicit ControllerStore handles operate
//! on caller-provisioned writable working copies.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde::Serialize;
use thiserror::Error;

pub mod bundle;
pub mod composer;
pub mod driver_state;
pub mod execution;
pub mod initialize;
pub mod items;
pub mod maintenance;
pub mod native_index;
pub mod native_project;
pub mod native_project_items;
pub mod native_xml;
pub mod native_xml_export;
pub mod programming;
pub mod registry;
pub mod store;
pub use driver_state::{
    DriverStateStore, StateEntry, StateListLimits, StateMutation, StateRead, StateReadLimits,
};
pub use items::{
    FolderKind, ItemChange, ItemDataField, ItemDataValue, ItemView, ProjectSetting, ProjectTree,
};
pub use native_index::{NativeProjectIndex, NativeProjectNode};
pub use native_project::NativeProjectStore;
pub use native_project_items::{NativeProjectItemMetadata, NativeProjectItems};
pub use programming::{
    ProgrammingAudit, ProgrammingDiagnostic, ProgrammingDiagnosticKind, ProgrammingEntry,
    ProgrammingForm, ProgrammingLimits,
};
pub use registry::{
    DEFAULT_REGISTRY_IMPORT_PATH, DEFAULT_REGISTRY_PATH, Registry, RegistryEntry, RegistryImport,
};
pub use store::{
    ControllerStore, NewUserVariable, NewVariable, Variable, VariableChange, VariableEvent,
    VariableFeedback, VariableFilter, VariableKey, VariableMutation, VariableType,
};

#[derive(Debug, Error)]
pub enum Error {
    #[error("database operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("snapshot exceeds {kind} limit ({limit})")]
    Limit { kind: &'static str, limit: usize },
    #[error("project schema version {0} has no verified typed reader; use generic snapshot")]
    UnsupportedVersion(i64),
    #[error("invalid project schema/data: {0}")]
    Invalid(String),
    #[error("state schema version {0} has no verified native persistence reader")]
    UnsupportedStateVersion(i64),
    #[error("state identity is ambiguous")]
    AmbiguousState,
    #[error("state value has unverified SQLite storage type: {storage_type}")]
    StateValueType { storage_type: String },
    #[error("variable does not exist")]
    VariableNotFound,
    #[error("variable identity is ambiguous")]
    AmbiguousVariable,
    #[error("variable changed since it was read")]
    StaleVariable,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Total rows across all tables, not a per-table allowance.
    pub max_rows: usize,
    /// Schema/column bytes, logical cell payload, and row/cell storage.
    /// This is conservative accounting, not a process RSS limit.
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_rows: 1_000_000,
            max_bytes: 256 * 1024 * 1024,
        }
    }
}

/// TEXT is kept as bytes because SQLite does not require it to be valid UTF-8.
#[derive(Clone, Debug, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

impl Serialize for SqlValue {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer
            .serialize_struct("SqlValue", if matches!(self, Self::Null) { 1 } else { 2 })?;
        match self {
            Self::Null => state.serialize_field("type", "null")?,
            Self::Integer(value) => {
                state.serialize_field("type", "integer")?;
                state.serialize_field("value", value)?;
            }
            Self::Real(value) if value.is_finite() => {
                state.serialize_field("type", "real")?;
                state.serialize_field("value", value)?;
            }
            // JSON has no Infinity or NaN token. Bits retain the exact IEEE754
            // payload instead of silently serializing a nonfinite REAL as null.
            Self::Real(value) => {
                state.serialize_field("type", "real_bits")?;
                state.serialize_field("value", &value.to_bits())?;
            }
            Self::Text(value) => {
                state.serialize_field("type", "text")?;
                state.serialize_field("value", value)?;
            }
            Self::Blob(value) => {
                state.serialize_field("type", "blob")?;
                state.serialize_field("value", value)?;
            }
        }
        state.end()
    }
}

impl SqlValue {
    fn payload_len(&self) -> usize {
        match self {
            Self::Null => 0,
            Self::Integer(_) | Self::Real(_) => 8,
            Self::Text(v) | Self::Blob(v) => v.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SchemaObject {
    pub kind: String,
    pub name: String,
    pub table_name: String,
    pub sql: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TableSummary {
    pub name: String,
    pub row_count: u64,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DatabaseSummary {
    pub user_version: i64,
    pub application_id: i64,
    pub schema: Vec<SchemaObject>,
    pub tables: Vec<TableSummary>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TableSnapshot {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<SqlValue>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DatabaseSnapshot {
    pub user_version: i64,
    pub application_id: i64,
    pub schema: Vec<SchemaObject>,
    pub tables: BTreeMap<String, TableSnapshot>,
}

pub struct Database {
    connection: Connection,
}

impl Database {
    /// Missing files are errors; opening never creates a database or executes
    /// project triggers, driver code, or SQL supplied by a caller.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")?;
        Ok(Self { connection })
    }

    /// Counts and schema are read within one SQLite read transaction.
    pub fn inspect(&self) -> Result<DatabaseSummary> {
        let transaction = self.connection.unchecked_transaction()?;
        let (user_version, application_id, schema) = metadata(&transaction)?;
        let mut tables = Vec::new();
        for object in schema.iter().filter(|object| object.kind == "table") {
            reject_virtual_table(&transaction, &object.name)?;
            let quoted = quote_identifier(&object.name);
            let statement = transaction.prepare(&format!("SELECT * FROM {quoted} LIMIT 0"))?;
            let columns = statement
                .column_names()
                .into_iter()
                .map(str::to_owned)
                .collect();
            let row_count: i64 =
                transaction.query_row(&format!("SELECT count(*) FROM {quoted}"), [], |row| {
                    row.get(0)
                })?;
            tables.push(TableSummary {
                name: object.name.clone(),
                row_count: row_count as u64,
                columns,
            });
        }
        transaction.commit()?;
        Ok(DatabaseSummary {
            user_version,
            application_id,
            schema,
            tables,
        })
    }

    /// Retains all ordinary SQLite tables and schema objects without selecting
    /// a familiar subset of columns. Limits fail explicitly without returning a
    /// deceptively complete partial snapshot. Virtual tables are rejected:
    /// their module code is not part of the observed controller schema.
    pub fn snapshot(&self, limits: Limits) -> Result<DatabaseSnapshot> {
        let transaction = self.connection.unchecked_transaction()?;
        let (user_version, application_id, schema) = metadata(&transaction)?;
        let mut budget = Budget {
            limits,
            rows: 0,
            bytes: 0,
        };
        for object in &schema {
            budget.bytes(
                object.kind.len()
                    + object.name.len()
                    + object.table_name.len()
                    + object.sql.as_ref().map_or(0, String::len),
            )?;
        }
        let mut tables = BTreeMap::new();
        for object in schema.iter().filter(|object| object.kind == "table") {
            reject_virtual_table(&transaction, &object.name)?;
            let mut statement = transaction
                .prepare(&format!("SELECT * FROM {}", quote_identifier(&object.name)))?;
            let columns: Vec<String> = statement
                .column_names()
                .into_iter()
                .map(str::to_owned)
                .collect();
            for column in &columns {
                budget.bytes(column.len())?;
            }
            let mut cursor = statement.query([])?;
            let mut rows = Vec::new();
            while let Some(row) = cursor.next()? {
                budget.row()?;
                let storage = columns
                    .len()
                    .checked_mul(std::mem::size_of::<SqlValue>())
                    .and_then(|cells| cells.checked_add(std::mem::size_of::<Vec<SqlValue>>()))
                    .ok_or(Error::Limit {
                        kind: "bytes",
                        limit: limits.max_bytes,
                    })?;
                budget.bytes(storage)?;
                let mut values = Vec::with_capacity(columns.len());
                for index in 0..columns.len() {
                    let value = match row.get_ref(index)? {
                        ValueRef::Null => SqlValue::Null,
                        ValueRef::Integer(value) => SqlValue::Integer(value),
                        ValueRef::Real(value) => SqlValue::Real(value),
                        ValueRef::Text(value) => {
                            budget.bytes(value.len())?;
                            values.push(SqlValue::Text(value.to_vec()));
                            continue;
                        }
                        ValueRef::Blob(value) => {
                            budget.bytes(value.len())?;
                            values.push(SqlValue::Blob(value.to_vec()));
                            continue;
                        }
                    };
                    budget.bytes(value.payload_len())?;
                    values.push(value);
                }
                rows.push(values);
            }
            tables.insert(object.name.clone(), TableSnapshot { columns, rows });
        }
        transaction.commit()?;
        Ok(DatabaseSnapshot {
            user_version,
            application_id,
            schema,
            tables,
        })
    }

    /// Exports a consistent SQLite backup, including unknown tables, indices,
    /// triggers, and opaque state. The destination must not already exist.
    /// SQLite's backup API includes committed WAL contents when present; a raw
    /// filesystem copy of a live main database would not provide that guarantee.
    pub fn export_copy(&self, destination: impl AsRef<Path>) -> Result<()> {
        let destination = destination.as_ref();
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temporary = tempfile::NamedTempFile::new_in(parent)?;
        self.connection
            .backup(rusqlite::MAIN_DB, temporary.path(), None)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist_noclobber(destination)
            .map_err(|failure| Error::Io(failure.error))?;
        Ok(())
    }
}

fn metadata(connection: &Connection) -> Result<(i64, i64, Vec<SchemaObject>)> {
    let user_version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let application_id = connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let mut statement = connection
        .prepare("SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name")?;
    let schema = statement
        .query_map([], |row| {
            Ok(SchemaObject {
                kind: row.get(0)?,
                name: row.get(1)?,
                table_name: row.get(2)?,
                sql: row.get(3)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok((user_version, application_id, schema))
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn reject_virtual_table(connection: &Connection, name: &str) -> Result<()> {
    // Ask SQLite for its parsed table kind instead of guessing from SQL text,
    // where comments and whitespace can split CREATE and VIRTUAL keywords.
    let kind: String = connection.query_row(
        "SELECT type FROM pragma_table_list WHERE schema='main' AND name=?1",
        [name],
        |row| row.get(0),
    )?;
    if kind == "virtual" {
        return Err(Error::Invalid(format!(
            "virtual table {name} requires a verified module"
        )));
    }
    Ok(())
}

struct Budget {
    limits: Limits,
    rows: usize,
    bytes: usize,
}

impl Budget {
    fn bytes(&mut self, additional: usize) -> Result<()> {
        self.bytes = self.bytes.checked_add(additional).ok_or(Error::Limit {
            kind: "bytes",
            limit: self.limits.max_bytes,
        })?;
        if self.bytes > self.limits.max_bytes {
            return Err(Error::Limit {
                kind: "bytes",
                limit: self.limits.max_bytes,
            });
        }
        Ok(())
    }
    fn row(&mut self) -> Result<()> {
        self.rows = self.rows.checked_add(1).ok_or(Error::Limit {
            kind: "rows",
            limit: self.limits.max_rows,
        })?;
        if self.rows > self.limits.max_rows {
            return Err(Error::Limit {
                kind: "rows",
                limit: self.limits.max_rows,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: i64,
    pub parent_id: i64,
    pub name: String,
    /// Observed numeric tag, not a guessed device-category enum.
    pub item_type: i64,
    pub position: i64,
    pub driver_file: Option<String>,
    pub enabled: Option<i64>,
    pub created_datetime: Option<String>,
    pub modified_datetime: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Binding {
    pub id: i64,
    pub item_id: i64,
    pub binding_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    pub id: i64,
    pub item_id: i64,
    pub event_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeItem {
    pub id: i64,
    pub code_item_id: i64,
    pub event_id: i64,
    pub parent_id: i64,
    pub position: i64,
    pub item_id: i64,
    pub code_type: i64,
    pub display: Option<String>,
    /// Preserved command/condition XML; execution semantics are not inferred.
    pub cmdcond: Option<String>,
    pub creator: Option<i64>,
    pub creator_state: Option<String>,
    pub enabled: Option<i64>,
    pub expr_rank: Option<i64>,
}

/// Typed views are accompanied by the complete raw snapshot, so unfamiliar
/// fields, tables, numeric tags, and disabled programming are not discarded.
#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub items: Vec<Item>,
    pub bindings: Vec<Binding>,
    pub events: Vec<Event>,
    pub code_items: Vec<CodeItem>,
    pub snapshot: DatabaseSnapshot,
}

impl Project {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_snapshot(Database::open_read_only(path)?.snapshot(Limits::default())?)
    }

    pub fn from_snapshot(snapshot: DatabaseSnapshot) -> Result<Self> {
        if snapshot.user_version != 4 {
            return Err(Error::UnsupportedVersion(snapshot.user_version));
        }
        // Every observed table is required, even ones without a typed view.
        for (name, required) in [
            (
                "items",
                &[
                    "id",
                    "parent_id",
                    "name",
                    "type",
                    "position",
                    "driver_file",
                    "enabled",
                    "created_datetime",
                    "modified_datetime",
                ][..],
            ),
            ("bindings", &["id", "item_id", "binding_id"][..]),
            (
                "bound_consumers",
                &[
                    "id",
                    "item_id",
                    "binding_id",
                    "name",
                    "bound_classes",
                    "parent_id",
                ][..],
            ),
            ("events", &["id", "item_id", "event_id"][..]),
            (
                "code_items",
                &[
                    "id",
                    "code_item_id",
                    "event_id",
                    "parent_id",
                    "position",
                    "item_id",
                    "type",
                    "display",
                    "cmdcond",
                    "creator",
                    "creator_state",
                    "enabled",
                    "expr_rank",
                ][..],
            ),
            ("item_properties", &["id", "item_id", "name", "value"][..]),
            (
                "network_bindings",
                &[
                    "id",
                    "item_id",
                    "binding_id",
                    "address_type",
                    "ssdp_type",
                    "uuid",
                    "address",
                ][..],
            ),
            ("project_settings", &["id", "name", "value"][..]),
            (
                "variables",
                &[
                    "id",
                    "item_id",
                    "variable_id",
                    "name",
                    "value",
                    "type",
                    "readonly",
                    "hidden",
                    "description",
                ][..],
            ),
        ] {
            let table = snapshot
                .tables
                .get(name)
                .ok_or_else(|| Error::Invalid(format!("missing table {name}")))?;
            for column in required {
                if !table.columns.iter().any(|actual| actual == column) {
                    return Err(Error::Invalid(format!("missing column {name}.{column}")));
                }
            }
            if table
                .rows
                .iter()
                .any(|row| row.len() != table.columns.len())
            {
                return Err(Error::Invalid(format!("inconsistent row width in {name}")));
            }
        }
        let items = rows(&snapshot, "items")?
            .map(|row| {
                Ok(Item {
                    id: row.integer("id")?,
                    parent_id: row.integer("parent_id")?,
                    name: row.text("name")?,
                    item_type: row.integer("type")?,
                    position: row.integer("position")?,
                    driver_file: row.optional_text("driver_file")?,
                    enabled: row.optional_integer("enabled")?,
                    created_datetime: row.optional_text("created_datetime")?,
                    modified_datetime: row.optional_text("modified_datetime")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let bindings = rows(&snapshot, "bindings")?
            .map(|row| {
                Ok(Binding {
                    id: row.integer("id")?,
                    item_id: row.integer("item_id")?,
                    binding_id: row.integer("binding_id")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let events = rows(&snapshot, "events")?
            .map(|row| {
                Ok(Event {
                    id: row.integer("id")?,
                    item_id: row.integer("item_id")?,
                    event_id: row.integer("event_id")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let code_items = rows(&snapshot, "code_items")?
            .map(|row| {
                Ok(CodeItem {
                    id: row.integer("id")?,
                    code_item_id: row.integer("code_item_id")?,
                    event_id: row.integer("event_id")?,
                    parent_id: row.integer("parent_id")?,
                    position: row.integer("position")?,
                    item_id: row.integer("item_id")?,
                    code_type: row.integer("type")?,
                    display: row.optional_text("display")?,
                    cmdcond: row.optional_text("cmdcond")?,
                    creator: row.optional_integer("creator")?,
                    creator_state: row.optional_text("creator_state")?,
                    enabled: row.optional_integer("enabled")?,
                    expr_rank: row.optional_integer("expr_rank")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            items,
            bindings,
            events,
            code_items,
            snapshot,
        })
    }
}

struct RowView<'a> {
    table: &'a str,
    columns: &'a [String],
    values: &'a [SqlValue],
}

fn rows<'a>(
    snapshot: &'a DatabaseSnapshot,
    name: &'a str,
) -> Result<impl Iterator<Item = RowView<'a>>> {
    let table = snapshot
        .tables
        .get(name)
        .ok_or_else(|| Error::Invalid(format!("missing table {name}")))?;
    Ok(table.rows.iter().map(move |values| RowView {
        table: name,
        columns: &table.columns,
        values,
    }))
}

impl RowView<'_> {
    fn value(&self, name: &str) -> Result<&SqlValue> {
        let index = self
            .columns
            .iter()
            .position(|column| column == name)
            .ok_or_else(|| Error::Invalid(format!("missing column {}.{name}", self.table)))?;
        self.values
            .get(index)
            .ok_or_else(|| Error::Invalid(format!("short row in {}", self.table)))
    }
    fn integer(&self, name: &str) -> Result<i64> {
        match self.value(name)? {
            SqlValue::Integer(value) => Ok(*value),
            _ => Err(Error::Invalid(format!(
                "{}.{} must be INTEGER",
                self.table, name
            ))),
        }
    }
    fn optional_integer(&self, name: &str) -> Result<Option<i64>> {
        match self.value(name)? {
            SqlValue::Null => Ok(None),
            _ => self.integer(name).map(Some),
        }
    }
    fn text(&self, name: &str) -> Result<String> {
        match self.value(name)? {
            SqlValue::Text(value) => String::from_utf8(value.clone()).map_err(|_| {
                Error::Invalid(format!(
                    "{}.{} is not UTF-8; generic snapshot retains bytes",
                    self.table, name
                ))
            }),
            _ => Err(Error::Invalid(format!(
                "{}.{} must be TEXT",
                self.table, name
            ))),
        }
    }
    fn optional_text(&self, name: &str) -> Result<Option<String>> {
        match self.value(name)? {
            SqlValue::Null => Ok(None),
            _ => self.text(name).map(Some),
        }
    }
}
