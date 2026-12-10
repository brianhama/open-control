use c4_project::{
    ControllerStore, Database, Error, NewUserVariable, NewVariable, VariableFilter, VariableKey,
    VariableMutation as Mutation, VariableType,
};
use rusqlite::{Connection, params};

mod common;
use common::fixture;

fn key(id: i64) -> VariableKey {
    VariableKey {
        device_id: 100001,
        variable_id: id,
    }
}
fn new(id: i64) -> NewVariable {
    NewVariable {
        key: key(id),
        name: format!("Synthetic {id}"),
        value: "raw".into(),
        variable_type: VariableType(999),
        read_only: false,
        hidden: true,
        description: Some(String::new()),
    }
}

#[test]
fn working_copy_and_crud_preserve_unknown_data_and_type_fidelity() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source.db");
    let target = directory.path().join("working.db");
    fixture(&source);
    let bytes = std::fs::read(&source).unwrap();
    let mut store =
        ControllerStore::create_working_copy(&Database::open_read_only(&source).unwrap(), &target)
            .unwrap();
    let inserted = store.mutate_variables(&[Mutation::Insert(new(2))]).unwrap();
    assert_eq!(inserted[0].event.as_ref().unwrap().descriptor_id(), 35);
    let changed = store
        .mutate_variables(&[
            Mutation::SetValue {
                key: key(2),
                value: "0001.2500".into(),
                expected: Some("raw".into()),
            },
            Mutation::Rename {
                key: key(2),
                name: "Renamed".into(),
            },
            Mutation::SetDescription {
                key: key(2),
                description: None,
            },
        ])
        .unwrap();
    assert_eq!(changed[0].event.as_ref().unwrap().descriptor_id(), 38);
    assert_eq!(changed[1].event.as_ref().unwrap().descriptor_id(), 37);
    assert!(changed[2].event.is_none());
    let variable = store.variable(key(2)).unwrap().unwrap();
    assert_eq!(variable.value, "0001.2500");
    assert_eq!(variable.variable_type, VariableType(999));
    assert_eq!(variable.description, None);
    assert_eq!(variable.hidden, 1);
    let sql = Connection::open(&target).unwrap();
    assert_eq!(
        sql.query_row(
            "SELECT future FROM variables WHERE variable_id=2",
            [],
            |row| row.get::<_, Vec<u8>>(0)
        )
        .unwrap(),
        vec![0, 255]
    );
    assert_eq!(
        sql.query_row("SELECT value FROM future_state", [], |row| row
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        vec![0xab, 0xcd, 0xef]
    );
    let removed = store
        .mutate_variables(&[Mutation::Remove { key: key(2) }])
        .unwrap();
    assert_eq!(removed[0].event.as_ref().unwrap().descriptor_id(), 36);
    assert!(store.variable(key(2)).unwrap().is_none());
    assert_eq!(std::fs::read(source).unwrap(), bytes);
    assert!(
        ControllerStore::create_working_copy(&Database::open_read_only(&target).unwrap(), &target)
            .is_err()
    );
}

#[test]
fn added_event_metadata_distinguishes_user_and_driver_variable_namespaces() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    Connection::open(&path).unwrap().execute(
        "INSERT INTO items(id,parent_id,name,type,position) VALUES(42,0,'Synthetic driver namespace',6,0)",
        [],
    ).unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let mut driver_variable = new(2);
    driver_variable.key.device_id = 42;
    let changes = store
        .mutate_variables(&[Mutation::Insert(new(2)), Mutation::Insert(driver_variable)])
        .unwrap();
    assert_eq!(changes[0].after.as_ref().unwrap().key.device_id, 100001);
    assert_eq!(changes[0].event.as_ref().unwrap().descriptor_id(), 35);
    assert_eq!(changes[1].after.as_ref().unwrap().key.device_id, 42);
    assert_eq!(changes[1].event.as_ref().unwrap().descriptor_id(), 34);
}

#[test]
fn failed_batch_rolls_back_values_and_existing_trigger_effects() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let result = store.mutate_variables(&[
        Mutation::SetValue {
            key: key(1),
            value: "must rollback".into(),
            expected: None,
        },
        Mutation::SetValue {
            key: key(999),
            value: "missing".into(),
            expected: None,
        },
    ]);
    assert!(matches!(result, Err(Error::VariableNotFound)));
    assert_eq!(store.variable(key(1)).unwrap().unwrap().value, "before");
    assert_eq!(
        Connection::open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn read_only_noop_and_stale_value_have_explicit_outcomes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut first = ControllerStore::open_existing(&path).unwrap();
    let mut second = ControllerStore::open_existing(&path).unwrap();
    let unchanged = first
        .mutate_variables(&[Mutation::SetValue {
            key: key(1),
            value: "before".into(),
            expected: Some("before".into()),
        }])
        .unwrap();
    assert!(unchanged[0].event.is_none());
    first
        .mutate_variables(&[Mutation::SetValue {
            key: key(1),
            value: "after".into(),
            expected: Some("before".into()),
        }])
        .unwrap();
    assert!(matches!(
        second.mutate_variables(&[Mutation::SetValue {
            key: key(1),
            value: "lost update".into(),
            expected: Some("before".into())
        }]),
        Err(Error::StaleVariable)
    ));
    let mut readonly = new(2);
    readonly.read_only = true;
    first
        .mutate_variables(&[Mutation::Insert(readonly)])
        .unwrap();
    first
        .mutate_variables(&[Mutation::SetValue {
            key: key(2),
            value: "native local write allowed".into(),
            expected: None,
        }])
        .unwrap();
    assert_eq!(
        first.variable(key(2)).unwrap().unwrap().value,
        "native local write allowed"
    );
    assert_eq!(first.variable(key(2)).unwrap().unwrap().read_only, 1);
}

#[test]
fn schema_identity_ambiguity_and_foreign_keys_are_not_guessed() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let one = store.insert_binding(100001, 5001).unwrap();
    let two = store.insert_binding(100001, 5001).unwrap();
    assert_ne!(one.id, two.id);
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO bound_consumers(parent_id) VALUES(?1)",
        [one.id],
    )
    .unwrap();
    assert!(store.remove_binding(one.id).is_err());
    assert!(store.remove_binding(two.id).unwrap());
    assert!(store.insert_binding(999, 1).is_err());
    sql.execute("INSERT INTO variables(item_id,variable_id,name,value,type,readonly,hidden) VALUES(100001,1,'Other name','other',1,0,0)",[]).unwrap();
    assert!(matches!(
        store.variable(key(1)),
        Err(Error::AmbiguousVariable)
    ));
    assert_eq!(
        store
            .variables(VariableFilter {
                user_only: true,
                ..Default::default()
            })
            .unwrap()
            .len(),
        2
    );
    sql.pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(
        store.insert_binding(100001, 7),
        Err(Error::UnsupportedVersion(999))
    ));
    let missing = directory.path().join("missing.db");
    assert!(ControllerStore::open_existing(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn existing_database_constraints_abort_the_whole_batch() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER reject_future_name BEFORE UPDATE ON variables WHEN new.name='reserved' BEGIN SELECT RAISE(ABORT,'reserved name'); END;").unwrap();
    assert!(
        store
            .mutate_variables(&[
                Mutation::SetValue {
                    key: key(1),
                    value: "temporary".into(),
                    expected: None
                },
                Mutation::Rename {
                    key: key(1),
                    name: "reserved".into()
                }
            ])
            .is_err()
    );
    assert_eq!(store.variable(key(1)).unwrap().unwrap().value, "before");
    assert_eq!(
        sql.query_row("SELECT count(*) FROM audit", params![], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn global_user_variable_allocation_and_counter_are_atomic() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO project_settings VALUES(1,'current_item_id','10')",
        [],
    )
    .unwrap();
    sql.execute("UPDATE variables SET variable_id=2000001", [])
        .unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let input = NewUserVariable {
        name: "Allocated".into(),
        value: "raw".into(),
        variable_type: VariableType(1),
        read_only: false,
        description: String::new(),
    };
    let change = store.add_user_variable(input.clone()).unwrap();
    assert_eq!(change.after.unwrap().key, key(201));
    assert_eq!(
        store
            .variables(VariableFilter::default())
            .unwrap()
            .iter()
            .map(|v| v.key.variable_id)
            .collect::<Vec<_>>(),
        vec![2000001, 201]
    );
    assert_eq!(
        sql.query_row(
            "SELECT value FROM project_settings WHERE name='current_item_id'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "201"
    );
    sql.execute_batch("CREATE TRIGGER reject_insert BEFORE INSERT ON variables BEGIN SELECT RAISE(ABORT,'synthetic rejection'); END;").unwrap();
    assert!(store.add_user_variable(input).is_err());
    assert_eq!(
        sql.query_row(
            "SELECT value FROM project_settings WHERE name='current_item_id'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "201"
    );
    assert!(store.variable(key(202)).unwrap().is_none());
}
