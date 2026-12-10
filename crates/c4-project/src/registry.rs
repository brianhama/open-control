//! The SQLite key/value registry observed in `libc4persist.so`.

//!
//! Paths are always explicit. The native default paths below are descriptive
//! constants, never implicit writable destinations. Creating a new file refuses
//! an existing destination; opening an existing registry does not migrate it.
//! Atomic imports, deterministic list ordering and explicit missing-key results
//! are local API policies rather than native transaction/CLI behavior.

use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use std::{path::Path, time::Duration};

pub const DEFAULT_REGISTRY_PATH: &str = "/opt/control4/etc/registry.db";
pub const DEFAULT_REGISTRY_IMPORT_PATH: &str = "/etc/url_vault.xml";

/// The native schema, including its nullable value column.
pub const REGISTRY_SCHEMA: &str = "CREATE TABLE registry (\
    id INTEGER NOT NULL PRIMARY KEY UNIQUE, \
    key TEXT NOT NULL UNIQUE, \
    value TEXT);";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RegistryEntry {
    pub id: i64,
    pub key: String,
    /// Existing SQLite NULL values remain distinct from empty strings.
    pub value: Option<String>,
}

/// Counts are returned only after the whole import has committed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RegistryImport {
    pub inserted: usize,
    pub skipped_existing: usize,
    pub skipped_empty: usize,
}

/// Ordered decisions from a successfully committed XML merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum RegistryImportEvent {
    Imported { key: String, value: String },
    SkippedExisting { key: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RegistryImportReport {
    pub summary: RegistryImport,
    pub events: Vec<RegistryImportEvent>,
}

pub struct Registry {
    connection: Connection,
    read_only: bool,
}

impl Registry {
    /// Create the schema in a new file at a caller-selected path.
    /// Publication refuses an existing destination, including a symbolic link.
    /// Missing parent directories are created, as in native initialization.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let path = file_path(path.as_ref())?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let staged = tempfile::NamedTempFile::new_in(parent)?;
        {
            let connection = open_connection(staged.path(), false)?;
            connection.execute_batch(REGISTRY_SCHEMA)?;
        }
        staged
            .persist_noclobber(path)
            .map_err(|error| Error::Io(error.error))?;
        Self::open_existing(path)
    }

    /// Open an explicitly selected writable registry; missing files are errors.
    /// Existing rows, ids, extra columns, tables and constraints are preserved.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(path.as_ref(), false)
    }

    /// Inspect a registry without creating a file, table, or journal.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(path.as_ref(), true)
    }

    fn open(path: &Path, read_only: bool) -> Result<Self> {
        let connection = open_connection(file_path(path)?, read_only)?;
        validate_schema(&connection)?;
        Ok(Self {
            connection,
            read_only,
        })
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Missing keys and existing SQL NULL values both return None. Use entry()
    /// when the distinction matters. No native empty-string fallback is guessed.
    pub fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.entry(key)?.and_then(|entry| entry.value))
    }

    pub fn entry(&self, key: &str) -> Result<Option<RegistryEntry>> {
        entry(&self.connection, key)
    }

    /// Tests key presence without decoding an existing value.
    pub fn contains(&self, key: &str) -> Result<bool> {
        contains(&self.connection, key)
    }

    /// Stable id order is a local presentation policy, not a wire ordering rule.
    pub fn list(&self) -> Result<Vec<RegistryEntry>> {
        let mut statement = self
            .connection
            .prepare("SELECT id,key,value FROM registry ORDER BY id")?;
        Ok(statement
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Update in place when a key exists, preserving row identity and unknown
    /// columns. Empty values are valid; the native setter only rejects empty keys.
    pub fn set(&mut self, key: &str, value: &str) -> Result<RegistryEntry> {
        self.require_writable()?;
        if key.is_empty() {
            return Err(Error::Invalid("registry key must not be empty".into()));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if contains(&transaction, key)? {
            transaction.execute(
                "UPDATE registry SET value=?2 WHERE key=?1 COLLATE BINARY",
                params![key, value],
            )?;
        } else {
            transaction.execute(
                "INSERT INTO registry(key,value) VALUES(?1,?2)",
                params![key, value],
            )?;
        }
        let written = entry(&transaction, key)?
            .ok_or_else(|| Error::Invalid("registry key disappeared during set".into()))?;
        transaction.commit()?;
        Ok(written)
    }

    pub fn remove(&mut self, key: &str) -> Result<bool> {
        self.require_writable()?;
        Ok(self
            .connection
            .execute("DELETE FROM registry WHERE key=?1 COLLATE BINARY", [key])?
            != 0)
    }

    /// Merge direct children of the XML document element using their first
    /// `name` and `value` child text, matching the import loop.
    /// Empty/missing names or values are skipped without trimming. Existing
    /// keys are preserved; the first occurrence of a new key wins within a file.
    ///
    /// The whole merge is one immediate transaction: any database failure rolls
    /// it back. This is an explicit local policy; native import atomicity is not
    /// established. DTDs are rejected by the XML parser's default policy.
    pub fn import_xml(&mut self, xml: &str) -> Result<RegistryImport> {
        self.import_xml_impl(xml, false)
            .map(|report| report.summary)
    }

    pub fn import_xml_report(&mut self, xml: &str) -> Result<RegistryImportReport> {
        self.import_xml_impl(xml, true)
    }

    fn import_xml_impl(&mut self, xml: &str, record_events: bool) -> Result<RegistryImportReport> {
        self.require_writable()?;
        let document = roxmltree::Document::parse(xml)
            .map_err(|error| Error::Invalid(format!("invalid registry import XML: {error}")))?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut imported = RegistryImport::default();
        let mut events = Vec::new();
        for node in document
            .root_element()
            .children()
            .filter(|node| node.is_element())
        {
            let text = |name| {
                node.children()
                    .find(|child| child.is_element() && child.tag_name().name() == name)
                    .and_then(|child| child.text())
                    .unwrap_or("")
            };
            let key = text("name");
            let value = text("value");
            if key.is_empty() || value.is_empty() {
                imported.skipped_empty += 1;
            } else if contains(&transaction, key)? {
                imported.skipped_existing += 1;
                if record_events {
                    events.push(RegistryImportEvent::SkippedExisting { key: key.into() });
                }
            } else {
                transaction.execute(
                    "INSERT INTO registry(key,value) VALUES(?1,?2)",
                    params![key, value],
                )?;
                imported.inserted += 1;
                if record_events {
                    events.push(RegistryImportEvent::Imported {
                        key: key.into(),
                        value: value.into(),
                    });
                }
            }
        }
        transaction.commit()?;
        Ok(RegistryImportReport {
            summary: imported,
            events,
        })
    }

    /// Read only the explicitly named XML file; the native default is never
    /// opened automatically. XML parsing finishes before database writes begin.
    pub fn import_xml_file(&mut self, path: impl AsRef<Path>) -> Result<RegistryImport> {
        self.require_writable()?;
        self.import_xml(&std::fs::read_to_string(path)?)
    }

    fn require_writable(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::Invalid("registry was opened read-only".into()));
        }
        Ok(())
    }
}

fn file_path(path: &Path) -> Result<&Path> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        return Err(Error::Invalid(
            "registry requires an explicit database file path".into(),
        ));
    }
    Ok(path)
}

fn open_connection(path: &Path, read_only: bool) -> Result<Connection> {
    let mode = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let connection = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")?;
    connection.execute_batch(if read_only {
        "PRAGMA query_only=ON;"
    } else {
        "PRAGMA synchronous=FULL;"
    })?;
    Ok(connection)
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RegistryEntry> {
    Ok(RegistryEntry {
        id: row.get(0)?,
        key: row.get(1)?,
        value: row.get(2)?,
    })
}

fn entry(connection: &Connection, key: &str) -> Result<Option<RegistryEntry>> {
    Ok(connection
        .query_row(
            "SELECT id,key,value FROM registry WHERE key=?1 COLLATE BINARY",
            [key],
            row,
        )
        .optional()?)
}

fn contains(connection: &Connection, key: &str) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM registry WHERE key=?1 COLLATE BINARY)",
        [key],
        |row| row.get(0),
    )?)
}

fn validate_schema(connection: &Connection) -> Result<()> {
    let kind: Option<String> = connection
        .query_row(
            "SELECT type FROM pragma_table_list WHERE schema='main' AND name='registry'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if kind.as_deref() != Some("table") {
        return Err(Error::Invalid(
            "registry must be an existing ordinary SQLite table".into(),
        ));
    }
    let mut statement = connection
        .prepare("SELECT name,type,\"notnull\",pk,hidden FROM pragma_table_xinfo('registry')")?;
    let columns = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, expected_type, not_null, primary_key) in [
        ("id", "INTEGER", true, 1),
        ("key", "TEXT", true, 0),
        ("value", "TEXT", false, 0),
    ] {
        if !columns.iter().any(|(n, t, nn, pk, hidden)| {
            n == name
                && t.eq_ignore_ascii_case(expected_type)
                && *nn == not_null
                && *pk == primary_key
                && *hidden == 0
        }) {
            return Err(Error::Invalid(format!(
                "registry column {name} differs from the recovered schema"
            )));
        }
    }
    let mut statement = connection.prepare(
        "SELECT name FROM pragma_index_list('registry') WHERE \"unique\"=1 AND partial=0",
    )?;
    let indexes = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for index in indexes {
        let mut statement = connection.prepare(
            "SELECT name,coll FROM pragma_index_xinfo(?1) WHERE \"key\"=1 ORDER BY seqno",
        )?;
        let names = statement
            .query_map([index], |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if names == [(Some("key".into()), "BINARY".into())] {
            return Ok(());
        }
    }
    Err(Error::Invalid(
        "registry key requires a non-partial unique index with BINARY collation".into(),
    ))
}
