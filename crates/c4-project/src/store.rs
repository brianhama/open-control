//! Explicit mutable storage for caller-provisioned working databases.
//! Wire command authorization, project lock ownership, runtime coercion, and
//! external event delivery are separate concerns; this module never invents
//! those semantics. Mutation receipts are returned only after SQLite commit.

use crate::{Binding, Database, Error, Project, Result};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior, params};
use serde::Serialize;
use std::{path::Path, time::Duration};

pub const USER_VARIABLE_DEVICE: i64 = 100001;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct VariableType(pub i64);

impl VariableType {
    pub fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            0 => "UNKNOWN",
            1 => "STRING",
            2 => "NUMBER",
            3 => "FLOAT",
            4 => "BOOL",
            5 => "LEVEL",
            6 => "STATE",
            7 => "DATE",
            8 => "TIME",
            9 => "ROOM",
            10 => "MEDIA",
            11 => "LIST",
            12 => "ULONG",
            13 => "XML",
            14 => "DEVICE",
            15 => "COLOR",
            16 => "INT32",
            17 => "UINT32",
            18 => "INT64",
            19 => "UINT64",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct VariableKey {
    pub device_id: i64,
    pub variable_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Variable {
    pub id: i64,
    pub key: VariableKey,
    pub name: String,
    pub value: String,
    pub variable_type: VariableType,
    /// Flags retain original INTEGER values, including unfamiliar values.
    pub read_only: i64,
    pub hidden: i64,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewVariable {
    pub key: VariableKey,
    pub name: String,
    pub value: String,
    pub variable_type: VariableType,
    pub read_only: bool,
    pub hidden: bool,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUserVariable {
    pub name: String,
    pub value: String,
    pub variable_type: VariableType,
    pub read_only: bool,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VariableFilter {
    pub device_id: Option<i64>,
    pub variable_type: Option<VariableType>,
    pub user_only: bool,
}

#[derive(Clone, Debug)]
pub enum VariableMutation {
    Insert(NewVariable),
    /// Exact lexical storage. No guessed bool/numeric canonicalization occurs.
    /// An expected old value supplies optional compare-and-set protection.
    SetValue {
        key: VariableKey,
        value: String,
        expected: Option<String>,
    },
    Rename {
        key: VariableKey,
        name: String,
    },
    SetDescription {
        key: VariableKey,
        description: Option<String>,
    },
    Remove {
        key: VariableKey,
    },
}

/// Observed driver feedback for an already persisted identity. Runtime-only
/// declarations do not imply a new SQL row or a native type conversion.
#[derive(Clone, Debug)]
pub enum VariableFeedback {
    Set { key: VariableKey, value: String },
    Remove { key: VariableKey },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VariableEvent {
    Added {
        variable: Variable,
    },
    Removed {
        key: VariableKey,
    },
    Renamed {
        key: VariableKey,
        new_name: String,
    },
    Changed {
        key: VariableKey,
        variable_type: VariableType,
        value: String,
    },
}

impl VariableEvent {

    pub fn descriptor_id(&self) -> u32 {
        match self {
            Self::Added { variable } if variable.key.device_id == USER_VARIABLE_DEVICE => 35,
            Self::Added { .. } => 34,
            Self::Removed { .. } => 36,
            Self::Renamed { .. } => 37,
            Self::Changed { .. } => 38,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VariableChange {
    pub before: Option<Variable>,
    pub after: Option<Variable>,
    pub event: Option<VariableEvent>,
}

pub struct ControllerStore {
    pub(crate) connection: Connection,
}

impl ControllerStore {
    /// The caller must supply a deliberate writable working copy. This never
    /// creates a missing database or runs controller initialization/migrations.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        Project::load(path)?;
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;",
        )?;
        verify_version(&connection)?;
        Ok(Self { connection })
    }

    /// Preferred entry point when starting from the read-only backup.
    /// Export refuses an existing destination. The source stays read-only.
    pub fn create_working_copy(source: &Database, destination: impl AsRef<Path>) -> Result<Self> {
        source.export_copy(destination.as_ref())?;
        Self::open_existing(destination)
    }

    pub fn variable(&self, key: VariableKey) -> Result<Option<Variable>> {
        read_variable(&self.connection, key)
    }

    /// Reads from the observed persisted table. Native runtime-only driver
    /// variables must be supplied by the future runtime variable manager.
    pub fn variables(&self, filter: VariableFilter) -> Result<Vec<Variable>> {
        let mut statement=self.connection.prepare(
            "SELECT id,item_id,variable_id,name,value,type,readonly,hidden,description FROM variables
             WHERE (?1 IS NULL OR item_id=?1) AND (?2 IS NULL OR type=?2) AND (?3=0 OR item_id=100001)
             ORDER BY id")?;
        Ok(statement
            .query_map(
                params![
                    filter.device_id,
                    filter.variable_type.map(|t| t.0),
                    filter.user_only
                ],
                map_variable,
            )?
            .collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// All operations succeed in one BEGIN IMMEDIATE transaction or none do.
    /// Failed transactions return no receipts. No event callbacks run inside a
    /// transaction, and no receipt is released before a successful commit.
    pub fn mutate_variables(
        &mut self,
        mutations: &[VariableMutation],
    ) -> Result<Vec<VariableChange>> {
        if mutations.len() > 100_000 {
            return Err(Error::Limit {
                kind: "variable mutation count",
                limit: 100_000,
            });
        }
        let mut payload_bytes = 0usize;
        for mutation in mutations {
            let fields: Vec<&str> = match mutation {
                VariableMutation::Insert(value) => vec![
                    &value.name,
                    &value.value,
                    value.description.as_deref().unwrap_or(""),
                ],
                VariableMutation::SetValue {
                    value, expected, ..
                } => vec![value, expected.as_deref().unwrap_or("")],
                VariableMutation::Rename { name, .. } => vec![name],
                VariableMutation::SetDescription { description, .. } => {
                    vec![description.as_deref().unwrap_or("")]
                }
                VariableMutation::Remove { .. } => vec![],
            };
            for field in fields {
                payload_bytes = payload_bytes.checked_add(field.len()).ok_or(Error::Limit {
                    kind: "variable mutation bytes",
                    limit: 256 * 1024 * 1024,
                })?;
                if payload_bytes > 256 * 1024 * 1024 {
                    return Err(Error::Limit {
                        kind: "variable mutation bytes",
                        limit: 256 * 1024 * 1024,
                    });
                }
            }
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_version(&transaction)?;
        let mut changes = Vec::with_capacity(mutations.len());
        for mutation in mutations {
            changes.push(apply_variable(&transaction, mutation)?);
        }
        transaction.commit()?;
        Ok(changes)
    }

    /// Commit a bounded, ordered batch of driver feedback. Missing identities
    /// stay runtime-only; existing metadata, row IDs and unfamiliar columns are
    /// preserved. A failed statement rolls back the entire batch, including
    /// trigger effects. Receipts are released only after commit.
    pub fn apply_variable_feedback(
        &mut self,
        feedback: &[VariableFeedback],
    ) -> Result<Vec<VariableEvent>> {
        const MAX_EVENTS: usize = 65_536;
        const MAX_BYTES: usize = 32 << 20;
        if feedback.len() > MAX_EVENTS {
            return Err(Error::Limit {
                kind: "driver feedback count",
                limit: MAX_EVENTS,
            });
        }
        let mut bytes = 0usize;
        for entry in feedback {
            let key = match entry {
                VariableFeedback::Set { key, value } => {
                    bytes = bytes.saturating_add(value.len());
                    key
                }
                VariableFeedback::Remove { key } => key,
            };
            if key.device_id <= 0 || key.variable_id <= 0 {
                return Err(Error::Invalid(
                    "driver feedback identity must be positive".into(),
                ));
            }
        }
        if bytes > MAX_BYTES {
            return Err(Error::Limit {
                kind: "driver feedback bytes",
                limit: MAX_BYTES,
            });
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_version(&transaction)?;
        let mut events = Vec::new();
        for entry in feedback {
            let (key, mutation) = match entry {
                VariableFeedback::Set { key, value } => (
                    *key,
                    VariableMutation::SetValue {
                        key: *key,
                        value: value.clone(),
                        expected: None,
                    },
                ),
                VariableFeedback::Remove { key } => (*key, VariableMutation::Remove { key: *key }),
            };
            if read_variable(&transaction, key)?.is_none() {
                continue;
            }
            if let Some(event) = apply_variable(&transaction, &mutation)?.event {
                events.push(event);
            }
        }
        transaction.commit()?;
        Ok(events)
    }

    /// The observed UDS AddVariable allocates the next global item ID and
    /// persists under user-device 100001. Counter and insertion commit together.
    pub fn add_user_variable(&mut self, input: NewUserVariable) -> Result<VariableChange> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_version(&transaction)?;
        let current: String = transaction.query_row(
            "SELECT value FROM project_settings WHERE name='current_item_id'",
            [],
            |row| row.get(0),
        )?;
        let current: u32 = current.parse().map_err(|_| {
            Error::Invalid("current_item_id is not an unsigned 32-bit integer".into())
        })?;
        let next = current
            .max(200)
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("current_item_id overflow".into()))?;
        let key = VariableKey {
            device_id: USER_VARIABLE_DEVICE,
            variable_id: i64::from(next),
        };
        let collides: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE id=?1) OR EXISTS(SELECT 1 FROM variables WHERE item_id=100001 AND variable_id=?1)", [i64::from(next)], |row|row.get(0))?;
        if collides {
            return Err(Error::Invalid(
                "next global item identity is already used".into(),
            ));
        }
        let change = apply_variable(
            &transaction,
            &VariableMutation::Insert(NewVariable {
                key,
                name: input.name,
                value: input.value,
                variable_type: input.variable_type,
                read_only: input.read_only,
                hidden: false,
                description: Some(input.description),
            }),
        )?;
        transaction.execute(
            "UPDATE project_settings SET value=?1 WHERE name='current_item_id'",
            [next.to_string()],
        )?;
        transaction.commit()?;
        Ok(change)
    }

    pub fn bindings(&self, device_id: Option<i64>) -> Result<Vec<Binding>> {
        let mut statement = self.connection.prepare(
            "SELECT id,item_id,binding_id FROM bindings WHERE ?1 IS NULL OR item_id=?1 ORDER BY id",
        )?;
        Ok(statement
            .query_map([device_id], |row| {
                Ok(Binding {
                    id: row.get(0)?,
                    item_id: row.get(1)?,
                    binding_id: row.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn insert_binding(&mut self, device_id: i64, binding_id: i64) -> Result<Binding> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_version(&transaction)?;
        transaction.execute(
            "INSERT INTO bindings(item_id,binding_id) VALUES(?1,?2)",
            params![device_id, binding_id],
        )?;
        let binding = Binding {
            id: transaction.last_insert_rowid(),
            item_id: device_id,
            binding_id,
        };
        transaction.commit()?;
        Ok(binding)
    }

    pub fn remove_binding(&mut self, row_id: i64) -> Result<bool> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_version(&transaction)?;
        let removed = transaction.execute("DELETE FROM bindings WHERE id=?1", [row_id])? != 0;
        transaction.commit()?;
        Ok(removed)
    }
}

pub(crate) fn verify_version(connection: &Connection) -> Result<()> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != 4 {
        return Err(Error::UnsupportedVersion(version));
    }
    Ok(())
}

fn map_variable(row: &rusqlite::Row<'_>) -> rusqlite::Result<Variable> {
    Ok(Variable {
        id: row.get(0)?,
        key: VariableKey {
            device_id: row.get(1)?,
            variable_id: row.get(2)?,
        },
        name: row.get(3)?,
        value: row.get(4)?,
        variable_type: VariableType(row.get(5)?),
        read_only: row.get(6)?,
        hidden: row.get(7)?,
        description: row.get(8)?,
    })
}

fn read_variable(connection: &Connection, key: VariableKey) -> Result<Option<Variable>> {
    let mut statement=connection.prepare("SELECT id,item_id,variable_id,name,value,type,readonly,hidden,description FROM variables WHERE item_id=?1 AND variable_id=?2 LIMIT 2")?;
    let rows = statement
        .query_map(params![key.device_id, key.variable_id], map_variable)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if rows.len() > 1 {
        return Err(Error::AmbiguousVariable);
    }
    Ok(rows.into_iter().next())
}

fn apply_variable(
    transaction: &Transaction<'_>,
    mutation: &VariableMutation,
) -> Result<VariableChange> {
    let key = match mutation {
        VariableMutation::Insert(value) => value.key,
        VariableMutation::SetValue { key, .. }
        | VariableMutation::Rename { key, .. }
        | VariableMutation::SetDescription { key, .. }
        | VariableMutation::Remove { key } => *key,
    };
    let before = read_variable(transaction, key)?;
    let event = match mutation {
        VariableMutation::Insert(variable) => {
            if before.is_some() {
                return Err(Error::Invalid("variable identity already exists".into()));
            }
            transaction.execute("INSERT INTO variables(item_id,variable_id,name,value,type,readonly,hidden,description) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![key.device_id,key.variable_id,variable.name,variable.value,variable.variable_type.0,variable.read_only,variable.hidden,variable.description])?;
            Some(VariableEvent::Added {
                variable: read_variable(transaction, key)?.ok_or(Error::VariableNotFound)?,
            })
        }
        VariableMutation::SetValue {
            value, expected, ..
        } => {
            let current = before.as_ref().ok_or(Error::VariableNotFound)?;

            if expected.as_ref().is_some_and(|old| old != &current.value) {
                return Err(Error::StaleVariable);
            }
            if &current.value == value {
                None
            } else {
                transaction.execute(
                    "UPDATE variables SET value=?1 WHERE id=?2",
                    params![value, current.id],
                )?;
                Some(VariableEvent::Changed {
                    key,
                    variable_type: current.variable_type,
                    value: value.clone(),
                })
            }
        }
        VariableMutation::Rename { name, .. } => {
            let current = before.as_ref().ok_or(Error::VariableNotFound)?;
            if &current.name == name {
                None
            } else {
                transaction.execute(
                    "UPDATE variables SET name=?1 WHERE id=?2",
                    params![name, current.id],
                )?;
                Some(VariableEvent::Renamed {
                    key,
                    new_name: name.clone(),
                })
            }
        }
        VariableMutation::SetDescription { description, .. } => {
            let current = before.as_ref().ok_or(Error::VariableNotFound)?;
            if &current.description != description {
                transaction.execute(
                    "UPDATE variables SET description=?1 WHERE id=?2",
                    params![description, current.id],
                )?;
            }
            None
        }
        VariableMutation::Remove { .. } => {
            let current = before.as_ref().ok_or(Error::VariableNotFound)?;
            transaction.execute("DELETE FROM variables WHERE id=?1", [current.id])?;
            Some(VariableEvent::Removed { key })
        }
    };
    let after = read_variable(transaction, key)?;
    Ok(VariableChange {
        before,
        after,
        event,
    })
}
