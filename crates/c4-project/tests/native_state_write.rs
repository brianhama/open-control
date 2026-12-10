use c4_project::{DriverStateStore, StateReadLimits};
use rusqlite::Connection;

fn fixture(path: &std::path::Path) {
    Connection::open(path).unwrap().execute_batch(
        "CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,future BLOB DEFAULT X'00FF',UNIQUE(item_id,name));
         CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));
         CREATE TABLE unknown(value BLOB); INSERT INTO unknown VALUES(X'CAFE');
         INSERT INTO item_state(id,item_id,name,value) VALUES(71,205,'original','before');
         CREATE TRIGGER reject_change BEFORE UPDATE ON item_state WHEN new.value='rejected' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;"
    ).unwrap();
}

#[test]
fn explicit_working_store_writes_binary_text_and_preserves_identity_and_unknown_fields() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("working-state.db");
    fixture(&path);
    let mut store = DriverStateStore::open_working(&path, StateReadLimits::default()).unwrap();
    store.write(205, b"original", &[0, 255, 128, 65]).unwrap();
    assert_eq!(
        store.read(205, "original").unwrap(),
        Some(vec![0, 255, 128, 65])
    );
    store.write(u32::MAX, &[0, 255], b"").unwrap();
    assert_eq!(store.read(u32::MAX, [0, 255]).unwrap(), Some(vec![]));
    let sql = Connection::open(&path).unwrap();
    let retained: (i64, Vec<u8>, String) = sql
        .query_row(
            "SELECT id,future,typeof(value) FROM item_state WHERE item_id=205 AND name='original'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(retained, (71, vec![0, 255], "text".into()));
    assert_eq!(
        sql.query_row("SELECT value FROM unknown", [], |row| row
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        vec![202, 254]
    );
    assert!(store.write(205, b"original", b"rejected").is_err());
    assert_eq!(
        store.read(205, "original").unwrap(),
        Some(vec![0, 255, 128, 65])
    );
}

#[test]
fn readers_missing_paths_limits_and_schema_drift_reject_writes_without_mutation() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.db");
    assert!(DriverStateStore::open_working(&missing, StateReadLimits::default()).is_err());
    assert!(!missing.exists());
    let path = directory.path().join("state.db");
    fixture(&path);
    let before = std::fs::read(&path).unwrap();
    let mut reader = DriverStateStore::open_existing(&path).unwrap();
    assert!(reader.write(205, b"original", b"changed").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let mut bounded = DriverStateStore::open_working(
        &path,
        StateReadLimits {
            max_key_bytes: 8,
            max_value_bytes: 6,
        },
    )
    .unwrap();
    assert!(bounded.write(205, b"too-long-key", b"a").is_err());
    assert!(bounded.write(205, b"original", b"too-long-value").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let drifted = std::fs::read(&path).unwrap();
    assert!(bounded.write(205, b"original", b"after").is_err());
    assert_eq!(std::fs::read(path).unwrap(), drifted);
}
