use c4_project::{Database, Error, Limits, Project, SqlValue};
use rusqlite::Connection;
use std::path::Path;

fn fixture(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(
        "PRAGMA user_version=4;
         CREATE TABLE items (id INTEGER PRIMARY KEY,parent_id INTEGER NOT NULL,name TEXT NOT NULL,type INTEGER NOT NULL,position INTEGER NOT NULL,driver_file TEXT,enabled INTEGER DEFAULT 1,created_datetime TEXT,modified_datetime TEXT, future_column BLOB);
         CREATE TABLE bindings(id INTEGER PRIMARY KEY,item_id INTEGER NOT NULL,binding_id INTEGER NOT NULL);
         CREATE TABLE events(id INTEGER PRIMARY KEY,item_id INTEGER NOT NULL,event_id INTEGER NOT NULL);
         CREATE TABLE code_items(id INTEGER PRIMARY KEY,code_item_id INTEGER,event_id INTEGER,parent_id INTEGER,position INTEGER,item_id INTEGER,type INTEGER,display TEXT,cmdcond TEXT,creator INTEGER,creator_state TEXT,enabled INTEGER,expr_rank INTEGER);
         CREATE TABLE bound_consumers(id INTEGER,item_id INTEGER,binding_id INTEGER,name TEXT,bound_classes TEXT,parent_id INTEGER);
         CREATE TABLE item_properties(id INTEGER,item_id INTEGER,name TEXT,value TEXT);
         CREATE TABLE network_bindings(id INTEGER,item_id INTEGER,binding_id INTEGER,address_type INTEGER,ssdp_type TEXT,uuid TEXT,address TEXT);
         CREATE TABLE project_settings(id INTEGER,name TEXT,value TEXT);
         CREATE TABLE variables(id INTEGER,item_id INTEGER,variable_id INTEGER,name TEXT,value TEXT,type INTEGER,readonly INTEGER,hidden INTEGER,description TEXT);
         CREATE TABLE \"future\"\"table\"(a,b,c,d,e,f);
         CREATE INDEX future_index ON \"future\"\"table\"(a);
         CREATE TRIGGER do_not_run AFTER UPDATE ON items BEGIN UPDATE items SET name='trigger ran' WHERE id=new.id; END;
         INSERT INTO items VALUES(1,0,'Synthetic driver',98765,0,'test.c4i',1,NULL,'2026-01-01T00:00:00Z',X'00FF');
         INSERT INTO bindings VALUES(1,1,5001);
         INSERT INTO events VALUES(1,1,1);
         INSERT INTO code_items VALUES(1,1,1,0,0,1,123,'disabled action','<devicecommand/>',NULL,'',0,9);
         INSERT INTO \"future\"\"table\" VALUES(NULL,9223372036854775807,1.25,CAST(X'FF00' AS TEXT),X'00FF','');"
    ).unwrap();
}

#[test]
fn source_is_unchanged_and_unknown_values_survive() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("project.db");
    fixture(&path);
    let before = std::fs::read(&path).unwrap();
    let database = Database::open_read_only(&path).unwrap();
    let summary = database.inspect().unwrap();
    assert_eq!(summary.user_version, 4);
    assert_eq!(
        summary
            .tables
            .iter()
            .find(|table| table.name == "items")
            .unwrap()
            .row_count,
        1
    );
    assert!(
        summary
            .schema
            .iter()
            .any(|object| object.name == "do_not_run")
    );
    let snapshot = database.snapshot(Limits::default()).unwrap();
    let unknown = &snapshot.tables["future\"table"].rows[0];
    assert_eq!(
        unknown,
        &vec![
            SqlValue::Null,
            SqlValue::Integer(i64::MAX),
            SqlValue::Real(1.25),
            SqlValue::Text(vec![0xff, 0]),
            SqlValue::Blob(vec![0, 0xff]),
            SqlValue::Text(vec![])
        ]
    );
    let project = Project::from_snapshot(snapshot).unwrap();
    assert_eq!(project.items[0].item_type, 98765);
    assert_eq!(project.items[0].name, "Synthetic driver");
    assert_eq!(project.code_items[0].enabled, Some(0));
    assert_eq!(project.code_items[0].code_type, 123);
    assert_eq!(
        project.snapshot.tables["items"].columns.last().unwrap(),
        "future_column"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn bounded_snapshot_fails_instead_of_truncating() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("project.db");
    fixture(&path);
    let database = Database::open_read_only(path).unwrap();
    assert!(matches!(
        database.snapshot(Limits {
            max_rows: 1,
            max_bytes: usize::MAX
        }),
        Err(Error::Limit { kind: "rows", .. })
    ));
    assert!(matches!(
        database.snapshot(Limits {
            max_rows: usize::MAX,
            max_bytes: 4
        }),
        Err(Error::Limit { kind: "bytes", .. })
    ));
    // A failed transaction must be rolled back so the reader remains reusable.
    assert!(database.snapshot(Limits::default()).is_ok());
}

#[test]
fn sqlite_backup_retains_unknown_schema_without_overwriting() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("source.db");
    let destination = temporary.path().join("copy.db");
    fixture(&source);
    let database = Database::open_read_only(&source).unwrap();
    let snapshot = database.snapshot(Limits::default()).unwrap();
    database.export_copy(&destination).unwrap();
    assert_eq!(
        Database::open_read_only(&destination)
            .unwrap()
            .snapshot(Limits::default())
            .unwrap(),
        snapshot
    );
    let before = std::fs::read(&destination).unwrap();
    assert!(database.export_copy(&destination).is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), before);
    assert!(database.export_copy(&source).is_err());
}

#[test]
fn backup_includes_committed_wal_contents() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("wal.db");
    let writer = Connection::open(&path).unwrap();
    writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE data(value); INSERT INTO data VALUES('committed in WAL');").unwrap();
    assert!(path.with_extension("db-wal").exists());
    let source = Database::open_read_only(&path).unwrap();
    let destination = temporary.path().join("copied.db");
    source.export_copy(&destination).unwrap();
    let snapshot = Database::open_read_only(destination)
        .unwrap()
        .snapshot(Limits::default())
        .unwrap();
    assert_eq!(
        snapshot.tables["data"].rows[0][0],
        SqlValue::Text(b"committed in WAL".to_vec())
    );
}

#[test]
fn missing_unknown_version_and_malformed_data_fail_explicitly() {
    let temporary = tempfile::tempdir().unwrap();
    let missing = temporary.path().join("missing.db");
    assert!(Database::open_read_only(&missing).is_err());
    assert!(!missing.exists());
    let path = temporary.path().join("other.db");
    fixture(&path);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("PRAGMA user_version=999;")
        .unwrap();
    assert!(matches!(
        Project::load(&path),
        Err(Error::UnsupportedVersion(999))
    ));
    assert!(
        Database::open_read_only(&path)
            .unwrap()
            .snapshot(Limits::default())
            .is_ok()
    );
    connection.execute_batch("PRAGMA user_version=4; DROP TRIGGER do_not_run; UPDATE items SET name=CAST(X'FF' AS TEXT);").unwrap();
    assert!(matches!(Project::load(&path), Err(Error::Invalid(_))));
    assert_eq!(
        Database::open_read_only(&path)
            .unwrap()
            .snapshot(Limits::default())
            .unwrap()
            .tables["items"]
            .rows[0][2],
        SqlValue::Text(vec![0xff])
    );
}

#[test]
fn empty_tables_must_still_have_the_observed_columns() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("project.db");
    fixture(&path);
    let mut snapshot = Database::open_read_only(&path)
        .unwrap()
        .snapshot(Limits::default())
        .unwrap();
    snapshot
        .tables
        .get_mut("variables")
        .unwrap()
        .columns
        .retain(|column| column != "variable_id");
    assert!(matches!(
        Project::from_snapshot(snapshot),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn virtual_tables_require_a_verified_module() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("virtual.db");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("CREATE /* comment */ VIRTUAL TABLE search USING fts5(value);")
        .unwrap();
    let database = Database::open_read_only(path).unwrap();
    assert!(matches!(database.inspect(), Err(Error::Invalid(_))));
    assert!(matches!(
        database.snapshot(Limits::default()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn nonfinite_sqlite_reals_remain_lossless_in_json() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("infinite.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE numbers(value); INSERT INTO numbers VALUES(1e999),(-1e999),(1.5);",
        )
        .unwrap();
    let snapshot = Database::open_read_only(path)
        .unwrap()
        .snapshot(Limits::default())
        .unwrap();
    let json = serde_json::to_value(&snapshot.tables["numbers"].rows).unwrap();
    assert_eq!(json[0][0]["type"], "real_bits");
    assert_eq!(json[0][0]["value"].as_u64(), Some(f64::INFINITY.to_bits()));
    assert_eq!(
        json[1][0]["value"].as_u64(),
        Some(f64::NEG_INFINITY.to_bits())
    );
    assert_eq!(json[2][0]["type"], "real");
    assert_eq!(json[2][0]["value"], 1.5);
}

#[test]
fn null_cells_consume_snapshot_storage_budget() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("nulls.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE nulls(a,b,c,d,e,f,g,h); INSERT INTO nulls DEFAULT VALUES;")
        .unwrap();
    let database = Database::open_read_only(path).unwrap();
    assert!(matches!(
        database.snapshot(Limits {
            max_rows: 100,
            max_bytes: 200
        }),
        Err(Error::Limit { kind: "bytes", .. })
    ));
}

/// Opt-in corpus validation. No private database is copied into the repository.
#[test]
#[ignore = "requires the local controller backup; set C4_BACKUP_ROOT"]
fn observed_controller_database() {
    let directory = std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT");
    let directory = Path::new(&directory);
    let project = Project::load(directory.join("project.db")).unwrap();
    assert_eq!(project.items.len(), 369);
    assert_eq!(project.bindings.len(), 317);
    assert_eq!(project.events.len(), 256);
    assert_eq!(project.code_items.len(), 1433);
    assert_eq!(
        project
            .code_items
            .iter()
            .filter(|item| item.enabled == Some(0))
            .count(),
        5
    );
    let audit = project.audit_programming().unwrap();
    use c4_project::{ProgrammingDiagnosticKind as Kind, ProgrammingForm as Form};
    assert_eq!(audit.forms[&Form::CommandNestedParameters], 1034);
    assert_eq!(audit.forms[&Form::CommandDirectParameter], 28);
    assert_eq!(audit.forms[&Form::ConditionalName], 27);
    assert_eq!(audit.forms[&Form::ConditionalNestedParameters], 8);
    assert_eq!(audit.forms[&Form::ConditionalOperatorParameters], 9);
    assert_eq!(audit.forms[&Form::ConditionalDirectParameter], 29);
    assert_eq!(audit.forms[&Form::Empty], 298);
    assert_eq!(audit.candidate_parent_links, 118);
    assert_eq!(audit.resolved_candidate_parent_links, 118);
    assert_eq!(audit.diagnostics.len(), 12);
    assert!(
        audit
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.kind == Kind::EqualSiblingPosition)
    );
    for (name, expected) in [("state.db", 2), ("system.db", 2)] {
        let snapshot = Database::open_read_only(directory.join(name))
            .unwrap()
            .snapshot(Limits::default())
            .unwrap();
        assert_eq!(snapshot.tables.len(), expected);
    }
}
