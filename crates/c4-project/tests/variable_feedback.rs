use c4_project::{
    ControllerStore, Error, VariableEvent, VariableFeedback, VariableKey, VariableType,
};
use rusqlite::Connection;

mod common;

fn key(variable_id: i64) -> VariableKey {
    VariableKey {
        device_id: 100001,
        variable_id,
    }
}
fn set(variable_id: i64, value: &str) -> VariableFeedback {
    VariableFeedback::Set {
        key: key(variable_id),
        value: value.into(),
    }
}

#[test]
fn feedback_preserves_metadata_and_reports_committed_transitions_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(
        "UPDATE variables SET type=987,readonly=7,hidden=9,description='keep'; DELETE FROM audit;",
    )
    .unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let events = store
        .apply_variable_feedback(&[set(1, "0001.2500"), set(1, "0001.2500"), set(1, "second")])
        .unwrap();
    assert_eq!(
        events,
        [
            VariableEvent::Changed {
                key: key(1),
                variable_type: VariableType(987),
                value: "0001.2500".into()
            },
            VariableEvent::Changed {
                key: key(1),
                variable_type: VariableType(987),
                value: "second".into()
            },
        ]
    );
    let variable = ControllerStore::open_existing(&path)
        .unwrap()
        .variable(key(1))
        .unwrap()
        .unwrap();
    assert_eq!(variable.value, "second");
    assert_eq!(
        (
            variable.id,
            variable.variable_type,
            variable.read_only,
            variable.hidden
        ),
        (1, VariableType(987), 7, 9)
    );
    assert_eq!(variable.description.as_deref(), Some("keep"));
    assert_eq!(
        sql.query_row("SELECT hex(future) FROM variables", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "00FF"
    );
    assert_eq!(
        sql.query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn runtime_only_and_deleted_identities_are_not_recreated() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let events = store
        .apply_variable_feedback(&[
            set(99, "runtime"),
            VariableFeedback::Remove { key: key(99) },
            set(1, "before"),
            VariableFeedback::Remove { key: key(1) },
            VariableFeedback::Remove { key: key(1) },
            set(1, "must not recreate"),
        ])
        .unwrap();
    assert_eq!(events, [VariableEvent::Removed { key: key(1) }]);
    assert!(store.variable(key(1)).unwrap().is_none());
    assert!(store.variable(key(99)).unwrap().is_none());
}

#[test]
fn failed_feedback_batch_rolls_back_values_deletes_and_sql_triggers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER reject_feedback BEFORE DELETE ON variables BEGIN SELECT RAISE(ABORT,'synthetic refusal'); END;").unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(
        store
            .apply_variable_feedback(&[set(1, "changed"), VariableFeedback::Remove { key: key(1) }])
            .is_err()
    );
    assert_eq!(store.variable(key(1)).unwrap().unwrap().value, "before");
    assert_eq!(
        sql.query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn ambiguous_identity_is_rejected_without_choosing_or_mutating_a_row() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("INSERT INTO variables(item_id,variable_id,name,value,type,readonly,hidden) VALUES(100001,1,'duplicate','other',1,0,0);").unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(matches!(
        store.apply_variable_feedback(&[set(1, "changed")]),
        Err(Error::AmbiguousVariable)
    ));
    assert_eq!(
        sql.query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}
