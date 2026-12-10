//! Bounded, read-only views of persisted native database records.
use rusqlite::{
    Connection, OpenFlags, params_from_iter,
    types::{Value as SqlValue, ValueRef},
};
use serde_json::{Map, Value, json};
use std::{error::Error, io, path::Path, time::Duration};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const MAX_ROWS: usize = 100_000;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Agents,
    Project,
    Bindings,
    Events,
    NetworkBindings,
    Variables,
}

#[derive(Default, Debug, Clone, clap::Args)]
pub struct Filters {
    #[arg(long, short = 'i')]
    pub item: Option<i64>,
    #[arg(long, short = 'b')]
    pub binding: Option<i64>,
    #[arg(long, short = 'd')]
    pub device: Option<i64>,
    #[arg(long, short = 'e')]
    pub event: Option<i64>,
    #[arg(long, short = 'v')]
    pub variable: Option<i64>,
    #[arg(long, short = 'n')]
    pub name: Option<String>,
    #[arg(long, short = 'f')]
    pub file: Option<String>,
    #[arg(long, short = 'p')]
    pub parent: Option<i64>,
    #[arg(long = "type", short = 't')]
    pub kind: Option<String>,
    #[arg(long)]
    pub disabled: bool,
    #[arg(long, short = 'r')]
    pub readonly: bool,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub value: Option<String>,
    #[arg(long, short='a', conflicts_with_all=["system", "user"])]
    pub all: bool,
    #[arg(long, short='s', conflicts_with_all=["all", "user"])]
    pub system: bool,
    #[arg(long, short='u', conflicts_with_all=["all", "system"])]
    pub user: bool,
}

fn invalid(message: impl Into<String>) -> Box<dyn Error> {
    io::Error::new(io::ErrorKind::InvalidInput, message.into()).into()
}

impl Filters {
    fn validate(&self, table: Table) -> Result<()> {
        use Table::*;
        for (present, allowed, name) in [
            (
                self.item.is_some(),
                matches!(table, Project | Bindings | NetworkBindings | Variables),
                "item",
            ),
            (
                self.binding.is_some(),
                matches!(table, Bindings | NetworkBindings),
                "binding",
            ),
            (self.device.is_some(), table == Events, "device"),
            (self.event.is_some(), table == Events, "event"),
            (self.variable.is_some(), table == Variables, "variable"),
            (
                self.name.is_some(),
                matches!(table, Project | Variables),
                "name",
            ),
            (self.file.is_some(), table == Project, "file"),
            (self.parent.is_some(), table == Project, "parent"),
            (
                self.kind.is_some(),
                matches!(table, Project | Variables),
                "type",
            ),
            (self.disabled, table == Project, "disabled"),
            (self.readonly, table == Variables, "readonly"),
            (
                self.description.is_some(),
                table == Variables,
                "description",
            ),
            (self.value.is_some(), table == Variables, "value"),
            (self.all, table == Variables, "all"),
            (self.system, table == Variables, "system"),
            (self.user, table == Variables, "user"),
        ] {
            if present && !allowed {
                return Err(invalid(format!(
                    "--{name} is not supported by this listing"
                )));
            }
        }
        if [self.all, self.system, self.user]
            .into_iter()
            .filter(|v| *v)
            .count()
            > 1
        {
            return Err(invalid("--all, --system and --user are mutually exclusive"));
        }
        if [
            self.item,
            self.binding,
            self.device,
            self.event,
            self.variable,
            self.parent,
        ]
        .into_iter()
        .flatten()
        .any(|v| v < 0)
        {
            return Err(invalid("identifiers must be nonnegative"));
        }
        Ok(())
    }
}

fn type_id(value: &str, table: Table) -> Result<i64> {
    if let Ok(number) = value.parse::<i64>()
        && number >= 0
    {
        return Ok(number);
    }
    let normalized = value.to_ascii_lowercase();
    if table == Table::Variables {
        let normalized = if normalized == "boolean" {
            "bool"
        } else {
            &normalized
        };
        for id in 0..=19 {
            if c4_project::VariableType(id)
                .name()
                .is_some_and(|name| name.eq_ignore_ascii_case(normalized))
            {
                return Ok(id);
            }
        }
    } else if let Some((_, id)) = [
        ("root", 1),
        ("site", 2),
        ("building", 3),
        ("floor", 4),
        ("room", 6),
        ("proxy", 7),
    ]
    .into_iter()
    .find(|(name, _)| *name == normalized)
    {
        return Ok(id);
    }
    Err(invalid(format!(
        "unrecognized type {value:?}; use a supported name or a nonnegative numeric tag"
    )))
}

/// Read committed persisted records; no live runtime state is implied.
pub fn list(path: &Path, table: Table, filters: &Filters) -> Result<Value> {
    filters.validate(table)?;
    let (select, order) = match table {
        Table::Agents => ("SELECT id,name,library FROM agents", "id"),
        Table::Project => (
            "SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items",
            "id",
        ),
        Table::Bindings => (
            "SELECT b.id,b.item_id,b.binding_id,c.item_id AS consumer_item_id,c.binding_id AS consumer_binding_id,c.name AS consumer_name,c.bound_classes FROM bindings b JOIN bound_consumers c ON c.parent_id=b.id",
            "b.id,c.id",
        ),
        Table::Events => (
            "SELECT e.item_id AS device_id,e.event_id,c.code_item_id,c.parent_id,c.position,c.item_id AS action_item_id,c.type,c.display,c.cmdcond,c.creator,c.creator_state,c.enabled,c.expr_rank FROM events e JOIN code_items c ON c.event_id=e.id",
            "e.id,c.position,c.id",
        ),
        Table::NetworkBindings => (
            "SELECT id,item_id,binding_id,address_type,ssdp_type,uuid,address FROM network_bindings",
            "id",
        ),
        Table::Variables => (
            "SELECT id,item_id,variable_id,name,value,type,readonly,hidden,description FROM variables",
            "id",
        ),
    };
    let mut clauses = Vec::<String>::new();
    let mut values = Vec::<SqlValue>::new();
    let mut add = |column: &str, value: SqlValue| {
        clauses.push(format!("{column}=?"));
        values.push(value);
    };
    if let Some(value) = filters.item {
        add(
            match table {
                Table::Project => "id",
                Table::Bindings => "b.item_id",
                _ => "item_id",
            },
            value.into(),
        );
    }
    if let Some(value) = filters.binding {
        add(
            if table == Table::Bindings {
                "b.binding_id"
            } else {
                "binding_id"
            },
            value.into(),
        );
    }
    if let Some(value) = filters.device {
        add("e.item_id", value.into());
    }
    if let Some(value) = filters.event {
        add("e.event_id", value.into());
    }
    if let Some(value) = filters.variable {
        add("variable_id", value.into());
    }
    if let Some(value) = &filters.name {
        add("name", value.clone().into());
    }
    if let Some(value) = &filters.file {
        add("driver_file", value.clone().into());
    }
    if let Some(value) = filters.parent {
        add("parent_id", value.into());
    }
    if let Some(value) = &filters.kind {
        add("type", type_id(value, table)?.into());
    }
    if let Some(value) = &filters.description {
        add("description", value.clone().into());
    }
    if let Some(value) = &filters.value {
        add("value", value.clone().into());
    }
    if filters.disabled {
        add("enabled", 0.into());
    }
    if filters.readonly {
        clauses.push("readonly<>0".into());
    }
    if table == Table::Variables && !filters.all {
        clauses.push(
            if filters.system {
                "item_id<>100001"
            } else {
                "item_id=100001"
            }
            .into(),
        );
    }
    let sql = format!(
        "{select}{} ORDER BY {order} LIMIT {}",
        if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        },
        MAX_ROWS + 1
    );
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let transaction = connection.unchecked_transaction()?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let expected = if table == Table::Agents { 0 } else { 4 };
    if version != expected {
        return Err(invalid(format!(
            "unsupported database schema version {version}; expected {expected}"
        )));
    }
    let mut statement = transaction.prepare(&sql)?;
    let columns: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut cursor = statement.query(params_from_iter(values))?;
    let mut rows = Vec::new();
    let mut output_bytes = 256usize;
    while let Some(row) = cursor.next()? {
        if rows.len() >= MAX_ROWS {
            return Err(invalid(format!("listing exceeds {MAX_ROWS} rows")));
        }
        let mut object = Map::new();
        for (index, name) in columns.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(value) => value.into(),
                ValueRef::Real(value) => serde_json::Number::from_f64(value)
                    .map(Value::Number)
                    .ok_or_else(|| {
                        invalid("nonfinite SQLite REAL cannot be represented as JSON")
                    })?,
                ValueRef::Text(value) => {
                    if value.len() > MAX_BYTES.saturating_sub(output_bytes) {
                        return Err(invalid("listing exceeds output byte limit"));
                    }
                    std::str::from_utf8(value)
                        .map_err(|_| {
                            invalid(
                                "listing text is not UTF-8; use the lossless database snapshot API",
                            )
                        })?
                        .into()
                }
                ValueRef::Blob(_) => {
                    return Err(invalid(
                        "unexpected BLOB in listing; use the lossless database snapshot API",
                    ));
                }
            };
            object.insert(name.clone(), value);
        }
        let object = Value::Object(object);
        output_bytes = output_bytes
            .checked_add(serde_json::to_vec(&object)?.len() + 1)
            .ok_or_else(|| invalid("listing size overflow"))?;
        if output_bytes > MAX_BYTES {
            return Err(invalid("listing exceeds output byte limit"));
        }
        rows.push(object);
    }
    drop(cursor);
    drop(statement);
    transaction.commit()?;
    let scope = match table {
        Table::Variables if filters.all => "all_persisted_variables",
        Table::Variables if filters.system => "persisted_system_variables",
        Table::Variables => "persisted_user_variables",
        _ => "persisted_database_records",
    };
    Ok(json!({"scope":scope,"rows":rows}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let connection = Connection::open(file.path()).unwrap();
        connection
            .execute_batch(include_str!(
                "../../c4-project/src/schema/native_3_3_3/project.sql"
            ))
            .unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON; INSERT INTO items(id,parent_id,name,type,position) VALUES(1,0,'Root',1,0),(2,1,'Consumer',7,1),(100001,1,'Fake Variable Agent',9,2); INSERT INTO bindings VALUES(11,1,100); INSERT INTO bound_consumers VALUES(12,2,200,'Consumer','AUDIO',11); INSERT INTO events VALUES(30,1,90); INSERT INTO code_items(id,code_item_id,event_id,parent_id,position,item_id,type) VALUES(40,50,30,0,1,2,1); INSERT INTO variables VALUES(1,100001,5,'User','hello',1,1,0,NULL),(2,1,6,'Driver','0',4,0,0,'Flag');").unwrap();
        file
    }

    #[test]
    fn joins_use_database_keys_and_filters_use_public_ids() {
        let file = database();
        let bindings = list(
            file.path(),
            Table::Bindings,
            &Filters {
                item: Some(1),
                binding: Some(100),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(bindings["rows"][0]["consumer_item_id"], 2);
        let events = list(
            file.path(),
            Table::Events,
            &Filters {
                device: Some(1),
                event: Some(90),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(events["rows"][0]["code_item_id"], 50);
        assert_eq!(events["rows"][0]["action_item_id"], 2);
        assert!(
            list(
                file.path(),
                Table::Events,
                &Filters {
                    event: Some(30),
                    ..Default::default()
                }
            )
            .unwrap()["rows"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn variable_scope_and_literal_filters() {
        let file = database();
        let default = list(file.path(), Table::Variables, &Filters::default()).unwrap();
        assert_eq!(default["scope"], "persisted_user_variables");
        assert_eq!(default["rows"].as_array().unwrap().len(), 1);
        let system = list(
            file.path(),
            Table::Variables,
            &Filters {
                system: true,
                kind: Some("boolean".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(system["rows"][0]["name"], "Driver");
        let injection = list(
            file.path(),
            Table::Variables,
            &Filters {
                all: true,
                name: Some("' OR 1=1 --".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(injection["rows"].as_array().unwrap().is_empty());
        assert!(
            list(
                file.path(),
                Table::Agents,
                &Filters {
                    item: Some(1),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            list(
                file.path(),
                Table::Variables,
                &Filters {
                    all: true,
                    user: true,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn missing_database_is_never_created() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("absent.db");
        assert!(list(&missing, Table::Project, &Filters::default()).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn full_cli_has_consistent_clap_arguments() {
        use clap::CommandFactory;
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            args: crate::Args,
        }
        Cli::command().debug_assert();
    }

    #[test]
    fn listings_leave_database_bytes_unchanged() {
        let file = database();
        let before = std::fs::read(file.path()).unwrap();
        list(file.path(), Table::Project, &Filters::default()).unwrap();
        assert_eq!(std::fs::read(file.path()).unwrap(), before);
    }

    #[test]
    fn oversized_output_fails_instead_of_returning_partial_rows() {
        let file = database();
        Connection::open(file.path())
            .unwrap()
            .execute(
                "UPDATE variables SET value=?1 WHERE id=1",
                ["x".repeat(MAX_BYTES + 1)],
            )
            .unwrap();
        let error = list(file.path(), Table::Variables, &Filters::default()).unwrap_err();
        assert!(error.to_string().contains("byte limit"));
    }
}
