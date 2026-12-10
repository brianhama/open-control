use c4_project::{ControllerStore, ProjectSetting};
use rusqlite::Connection;
mod common;

fn setting(name: &str, value: &str) -> ProjectSetting {
    ProjectSetting {
        name: name.into(),
        value: Some(value.into()),
    }
}

#[test]
fn composer_settings_preserve_unknown_data_and_survive_save_and_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(
        "PRAGMA journal_mode=WAL;
        INSERT INTO project_settings(id,name,value) VALUES(50,'latitude','old');
        INSERT INTO project_settings(id,name,value) VALUES(51,'unknown',X'00FF');
        INSERT INTO project_settings(id,name,value) VALUES(52,'unset',NULL);",
    )
    .unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    store
        .set_project_settings(&[
            setting("latitude", "12.3400"),
            setting("country_name", "A & B"),
        ])
        .unwrap();
    store.save_project().unwrap();
    drop(store);
    let reopened = ControllerStore::open_existing(&path).unwrap();
    assert_eq!(
        reopened.project_setting("latitude").unwrap(),
        Some(setting("latitude", "12.3400"))
    );
    assert_eq!(
        reopened.project_setting("country_name").unwrap(),
        Some(setting("country_name", "A & B"))
    );
    assert_eq!(reopened.project_setting("missing").unwrap(), None);
    assert_eq!(
        reopened.project_setting("unset").unwrap().unwrap().value,
        None
    );
    assert_eq!(
        sql.query_row(
            "SELECT id FROM project_settings WHERE name='latitude'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        50
    );
    assert_eq!(
        sql.query_row(
            "SELECT value FROM project_settings WHERE name='unknown'",
            [],
            |r| r.get::<_, Vec<u8>>(0)
        )
        .unwrap(),
        vec![0, 255]
    );
}

#[test]
fn item_name_settings_and_trigger_effects_roll_back_together() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("INSERT INTO items VALUES(1,0,'Root',1,0,'',1,NULL,NULL);
        INSERT INTO project_settings(name,value) VALUES('latitude','old');
        CREATE TABLE edits(name TEXT);
        CREATE TRIGGER record_name AFTER UPDATE ON items BEGIN INSERT INTO edits VALUES(new.name); END;
        CREATE TRIGGER fail_country BEFORE INSERT ON project_settings WHEN new.name='country_code' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(
        store
            .edit_project_item(
                1,
                Some("New"),
                &[setting("latitude", "new"), setting("country_code", "ZZ")]
            )
            .is_err()
    );
    assert_eq!(store.item(1).unwrap().unwrap().name, "Root");
    assert_eq!(
        store.project_setting("latitude").unwrap(),
        Some(setting("latitude", "old"))
    );
    assert_eq!(
        sql.query_row("SELECT count(*) FROM edits", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    store
        .edit_project_item(1, Some("New"), &[setting("latitude", "new")])
        .unwrap();
    assert_eq!(store.item(1).unwrap().unwrap().name, "New");
    assert_eq!(
        store.project_setting("latitude").unwrap(),
        Some(setting("latitude", "new"))
    );
}

#[test]
fn duplicate_identity_refusal_does_not_write_any_part_of_a_batch() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    common::fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(
        "INSERT INTO project_settings(name,value) VALUES('latitude','one'),('latitude','two');",
    )
    .unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(store.project_setting("latitude").is_err());
    assert!(
        store
            .set_project_settings(&[setting("country_code", "ZZ"), setting("latitude", "new")])
            .is_err()
    );
    assert!(store.project_setting("country_code").unwrap().is_none());
    assert!(
        store
            .set_project_settings(&[setting("country_code", "ZZ"), setting("country_code", "YY")])
            .is_err()
    );
    assert!(store.project_setting("country_code").unwrap().is_none());
}
