use c4_project::{Database, DriverStateStore, Error, StateReadLimits};
use rusqlite::{Connection, params};
use std::path::Path;

fn fixture(path: &Path) {
    Connection::open(path).unwrap().execute_batch("PRAGMA user_version=0;
        CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,future BLOB DEFAULT X'ABCD',UNIQUE(item_id,name));
        CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));
        CREATE INDEX item_state_name_idx ON item_state(name);
        CREATE TABLE future_state(value BLOB);
        INSERT INTO future_state VALUES(X'0001FF');
        CREATE TABLE write_audit(value TEXT);
        CREATE TRIGGER audit_state_update AFTER UPDATE ON item_state BEGIN INSERT INTO write_audit VALUES(new.value); END;
        INSERT INTO item_state(item_id,name,value) VALUES(205,'[:default:]','<SyntheticState/>'),(205,'empty',''),(206,'[:default:]','other'),(205,'bytes',cast(X'6100FF62' AS TEXT)),(205,cast(X'6B00FF' AS TEXT),'binary key');
        INSERT INTO plugin_state(plugin_name,name,value) VALUES('SyntheticPlugin','same key','plugin state');").unwrap();
}

#[test]
fn native_sqlite_text_getter_distinguishes_null_missing_and_empty_without_changing_strict_reads() {
    use c4_project::StateRead;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    Connection::open(&path).unwrap().execute_batch("INSERT INTO item_state(item_id,name,value) VALUES(205,'null',NULL),(205,'blob',X'610062'),(205,'integer',42),(205,'real',1.25)").unwrap();
    let before = std::fs::read(&path).unwrap();
    let store = DriverStateStore::open_existing(&path).unwrap();
    assert_eq!(
        store.read_as_sqlite_text(205, "missing").unwrap(),
        StateRead::Missing
    );
    assert_eq!(
        store.read_as_sqlite_text(205, "null").unwrap(),
        StateRead::Null
    );
    assert_eq!(
        store.read_as_sqlite_text(205, "empty").unwrap(),
        StateRead::Text(Vec::new())
    );
    assert_eq!(
        store.read_as_sqlite_text(205, "blob").unwrap(),
        StateRead::Text(b"a\0b".to_vec())
    );
    assert_eq!(
        store.read_as_sqlite_text(205, "integer").unwrap(),
        StateRead::Text(b"42".to_vec())
    );
    assert_eq!(
        store.read_as_sqlite_text(205, "real").unwrap(),
        StateRead::Text(b"1.25".to_vec())
    );
    assert!(matches!(
        store.read(205, "null"),
        Err(Error::StateValueType { .. })
    ));
    assert!(matches!(
        store.read(205, "blob"),
        Err(Error::StateValueType { .. })
    ));
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn working_copy_preserves_unknown_data_and_reads_exact_text_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source.db");
    let target = directory.path().join("working.db");
    fixture(&source);
    let before = std::fs::read(&source).unwrap();
    let store =
        DriverStateStore::create_working_copy(&Database::open_read_only(&source).unwrap(), &target)
            .unwrap();
    assert_eq!(
        store.read(205, "[:default:]").unwrap(),
        Some(b"<SyntheticState/>".to_vec())
    );
    assert_eq!(
        store.read(206, "[:default:]").unwrap(),
        Some(b"other".to_vec())
    );
    assert_eq!(store.read(205, "empty").unwrap(), Some(vec![]));
    assert_eq!(
        store.read(205, "bytes").unwrap(),
        Some(vec![b'a', 0, 255, b'b'])
    );
    assert_eq!(
        store.read(205, [0x6b, 0x00, 0xff]).unwrap(),
        Some(b"binary key".to_vec())
    );
    assert_eq!(store.read(205, "missing").unwrap(), None);
    assert_eq!(store.read(999, "[:default:]").unwrap(), None);
    assert_eq!(store.read(205, "same key").unwrap(), None);
    assert_eq!(std::fs::read(&source).unwrap(), before);
    let sql = Connection::open(&target).unwrap();
    assert_eq!(
        sql.query_row("SELECT value FROM future_state", [], |r| r
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        vec![0, 1, 255]
    );
    assert_eq!(
        sql.query_row(
            "SELECT future FROM item_state WHERE item_id=205 AND name='empty'",
            [],
            |r| r.get::<_, Vec<u8>>(0)
        )
        .unwrap(),
        vec![171, 205]
    );
    assert_eq!(
        sql.query_row("SELECT count(*) FROM write_audit", [], |r| r
            .get::<_, u64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        sql.query_row("SELECT value FROM plugin_state", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "plugin state"
    );
    let snapshot_before = Database::open_read_only(&target)
        .unwrap()
        .snapshot(Default::default())
        .unwrap();
    assert!(
        DriverStateStore::create_working_copy(&Database::open_read_only(&source).unwrap(), &target)
            .is_err()
    );
    let snapshot_after = Database::open_read_only(&target)
        .unwrap()
        .snapshot(Default::default())
        .unwrap();
    assert_eq!(snapshot_before, snapshot_after);
}

#[test]
fn null_blob_and_limits_are_explicit_not_absence_or_truncation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO item_state(item_id,name,value) VALUES(205,'null',NULL),(205,'blob',X'010203')",
        [],
    )
    .unwrap();
    let store = DriverStateStore::open_existing(&path).unwrap();
    assert!(
        matches!(store.read(205,"null"),Err(Error::StateValueType {storage_type}) if storage_type=="null")
    );
    assert!(
        matches!(store.read(205,"blob"),Err(Error::StateValueType {storage_type}) if storage_type=="blob")
    );
    let bounded = DriverStateStore::open_existing_with_limits(
        &path,
        StateReadLimits {
            max_key_bytes: 5,
            max_value_bytes: 3,
        },
    )
    .unwrap();
    assert_eq!(bounded.read(205, "empty").unwrap(), Some(vec![]));
    assert!(matches!(
        bounded.read(205, "bytes"),
        Err(Error::Limit {
            kind: "state value bytes",
            limit: 3
        })
    ));
    assert!(matches!(
        bounded.read(205, "longer"),
        Err(Error::Limit {
            kind: "state key bytes",
            limit: 5
        })
    ));
    // The NUL in the value must not make SQL length(TEXT) undercount its bytes.
    sql.execute(
        "INSERT INTO item_state(item_id,name,value) VALUES(205,'nul',cast(X'00000000' AS TEXT))",
        [],
    )
    .unwrap();
    assert!(matches!(
        bounded.read(205, "nul"),
        Err(Error::Limit {
            kind: "state value bytes",
            limit: 3
        })
    ));
}

#[test]
fn read_transactions_observe_committed_state_and_refresh_after_commit() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let mut writer = Connection::open(&path).unwrap();
    writer.pragma_update(None, "journal_mode", "WAL").unwrap();
    let store = DriverStateStore::open_existing(&path).unwrap();
    let transaction = writer.transaction().unwrap();
    transaction
        .execute(
            "UPDATE item_state SET value='pending' WHERE item_id=205 AND name='[:default:]'",
            [],
        )
        .unwrap();
    assert_eq!(
        store.read(205, "[:default:]").unwrap(),
        Some(b"<SyntheticState/>".to_vec())
    );
    transaction.rollback().unwrap();
    assert_eq!(
        store.read(205, "[:default:]").unwrap(),
        Some(b"<SyntheticState/>".to_vec())
    );
    let transaction = writer.transaction().unwrap();
    transaction
        .execute(
            "UPDATE item_state SET value='committed' WHERE item_id=205 AND name='[:default:]'",
            [],
        )
        .unwrap();
    transaction.commit().unwrap();
    assert_eq!(
        store.read(205, "[:default:]").unwrap(),
        Some(b"committed".to_vec())
    );
    assert_eq!(
        writer
            .query_row("SELECT count(*) FROM write_audit", [], |r| r
                .get::<_, u64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn wrong_missing_and_drifted_schema_fail_without_creating_or_migrating() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("absent.db");
    assert!(DriverStateStore::open_existing(&missing).is_err());
    assert!(!missing.exists());
    let utf16 = directory.path().join("utf16.db");
    Connection::open(&utf16)
        .unwrap()
        .execute_batch("PRAGMA encoding='UTF-16le'; CREATE TABLE placeholder(x);")
        .unwrap();
    fixture(&utf16);
    assert!(DriverStateStore::open_existing(&utf16).is_err());
    for (case, change) in [
        ("version", "PRAGMA user_version=1"),
        ("plugin missing", "DROP TABLE plugin_state"),
        (
            "view",
            "ALTER TABLE plugin_state RENAME TO old_plugin; CREATE VIEW plugin_state AS SELECT * FROM old_plugin",
        ),
        (
            "identity",
            "DROP TABLE plugin_state; CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT)",
        ),
        (
            "collation",
            "DROP TABLE plugin_state; CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY,plugin_name TEXT NOT NULL,name TEXT NOT NULL COLLATE NOCASE,value TEXT,UNIQUE(plugin_name,name))",
        ),
        (
            "nullability",
            "DROP TABLE plugin_state; CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY,plugin_name TEXT,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name))",
        ),
        (
            "affinity",
            "DROP TABLE plugin_state; CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value BLOB,UNIQUE(plugin_name,name))",
        ),
    ] {
        let path = directory.path().join(format!("{case}.db"));
        fixture(&path);
        let sql = Connection::open(&path).unwrap();
        sql.execute_batch(change).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(DriverStateStore::open_existing(&path).is_err(), "{case}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    let path = directory.path().join("drift.db");
    fixture(&path);
    let store = DriverStateStore::open_existing(&path).unwrap();
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 3)
        .unwrap();
    assert!(matches!(
        store.read(205, "[:default:]"),
        Err(Error::UnsupportedStateVersion(3))
    ));
}

#[test]
fn identity_matching_is_binary_and_supports_full_native_device_id_range() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO item_state(item_id,name,value) VALUES(?1,'Key','upper'),(?1,'key','lower')",
        [i64::from(u32::MAX)],
    )
    .unwrap();
    let store = DriverStateStore::open_existing(&path).unwrap();
    assert_eq!(
        store.read(u32::MAX, "Key").unwrap(),
        Some(b"upper".to_vec())
    );
    assert_eq!(
        store.read(u32::MAX, "key").unwrap(),
        Some(b"lower".to_vec())
    );
    assert_eq!(store.read(u32::MAX, "KEY").unwrap(), None);
    assert!(
        sql.execute(
            "INSERT INTO item_state(item_id,name,value) VALUES(?1,'Key','duplicate')",
            params![i64::from(u32::MAX)]
        )
        .is_err()
    );
}

#[test]
#[ignore = "requires the local controller backup; set C4_BACKUP_ROOT"]
fn observed_state_database_reads_all_values_without_touching_source() {
    let source =
        std::path::PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"))
            .join("state.db");
    let before = std::fs::read(&source).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store = DriverStateStore::create_working_copy(
        &Database::open_read_only(&source).unwrap(),
        directory.path().join("state.db"),
    )
    .unwrap();
    let sql =
        Connection::open_with_flags(&source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut query = sql
        .prepare("SELECT item_id,name,value FROM item_state")
        .unwrap();
    let mut rows = query.query([]).unwrap();
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let id: u32 = row.get(0).unwrap();
        let key = match row.get_ref(1).unwrap() {
            rusqlite::types::ValueRef::Text(bytes) => bytes,
            _ => panic!("unverified key storage type in reference corpus"),
        };
        let value = match row.get_ref(2).unwrap() {
            rusqlite::types::ValueRef::Text(bytes) => bytes,
            _ => panic!("unverified storage type in reference corpus"),
        };
        // Avoid printing any household key/value in a failed assertion.
        assert!(
            store.read(id, key).unwrap().as_deref() == Some(value),
            "state bytes differ"
        );
        count += 1;
    }
    assert_eq!(count, 2684);
    assert!(
        std::fs::read(source).unwrap() == before,
        "source database changed"
    );
}

#[test]
fn native_updates_retain_identity_future_columns_and_do_not_attempt_insert() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER reject_duplicate_insert BEFORE INSERT ON item_state WHEN EXISTS(SELECT 1 FROM item_state WHERE item_id=new.item_id AND name=new.name) BEGIN SELECT RAISE(ABORT,'must use update'); END;").unwrap();
    let original_id: i64 = sql
        .query_row(
            "SELECT id FROM item_state WHERE item_id=205 AND name='empty'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut store = DriverStateStore::open_working(&path, StateReadLimits::default()).unwrap();
    store.write(205, b"empty", b"updated").unwrap();
    store.write(205, b"empty", b"updated").unwrap();
    assert_eq!(
        store.read(205, b"empty").unwrap(),
        Some(b"updated".to_vec())
    );
    let (id, future): (i64, Vec<u8>) = sql
        .query_row(
            "SELECT id,future FROM item_state WHERE item_id=205 AND name='empty'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(id, original_id);
    assert_eq!(future, vec![0xab, 0xcd]);
    assert_eq!(
        sql.query_row("SELECT count(*) FROM write_audit", [], |r| r
            .get::<_, u32>(0))
            .unwrap(),
        2
    );
    store
        .write(u32::MAX, &[b'k', 0, 255], &[b'a', 0, 255])
        .unwrap();
    assert_eq!(
        store.read(u32::MAX, [b'k', 0, 255]).unwrap(),
        Some(vec![b'a', 0, 255])
    );
    assert!(store.list(u32::MAX).unwrap() == vec![(vec![b'k', 0, 255], vec![b'a', 0, 255])]);
}

#[test]
fn deletes_preserve_exact_default_other_owners_plugins_and_unknown_state() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let mut store = DriverStateStore::open_working(&path, StateReadLimits::default()).unwrap();
    store
        .write(205, b"[:default:]suffix", b"delete me")
        .unwrap();
    store.write(205, b"[:DEFAULT:]", b"delete me too").unwrap();
    store.delete(205, b"absent").unwrap();
    store.delete(205, b"empty").unwrap();
    assert_eq!(store.read(205, b"empty").unwrap(), None);
    store.delete_all(205).unwrap();
    assert_eq!(
        store.list(205).unwrap(),
        vec![(b"[:default:]".to_vec(), b"<SyntheticState/>".to_vec())]
    );
    assert_eq!(
        store.read(206, b"[:default:]").unwrap(),
        Some(b"other".to_vec())
    );
    let sql = Connection::open(&path).unwrap();
    assert_eq!(
        sql.query_row("SELECT count(*) FROM plugin_state", [], |r| r
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        sql.query_row("SELECT value FROM future_state", [], |r| r
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        vec![0, 1, 255]
    );
    // A specifically requested deletion can remove default; only delete-all protects it.
    store.delete(205, b"[:default:]").unwrap();
    assert!(store.list(205).unwrap().is_empty());
}

#[test]
fn atomic_state_batch_rolls_back_data_and_trigger_side_effects() {
    use c4_project::StateMutation;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER deny_state_write BEFORE INSERT ON item_state WHEN new.name='denied' BEGIN SELECT RAISE(ABORT,'synthetic rejection'); END;").unwrap();
    let mut store = DriverStateStore::open_working(&path, StateReadLimits::default()).unwrap();
    let before = store.list(205).unwrap();
    assert!(
        store
            .apply(&[
                StateMutation::Write {
                    device_id: 205,
                    key: b"empty",
                    value: b"changed"
                },
                StateMutation::Delete {
                    device_id: 205,
                    key: b"bytes"
                },
                StateMutation::Write {
                    device_id: 205,
                    key: b"denied",
                    value: b"value"
                },
            ])
            .is_err()
    );
    assert_eq!(store.list(205).unwrap(), before);
    assert_eq!(
        sql.query_row("SELECT count(*) FROM write_audit", [], |r| r
            .get::<_, u32>(0))
            .unwrap(),
        0
    );
    let mut read_only = DriverStateStore::open_existing(&path).unwrap();
    assert!(read_only.write(205, b"empty", b"no").is_err());
    assert!(read_only.delete(205, b"empty").is_err());
    assert!(read_only.delete_all(205).is_err());
}

#[test]
fn enumeration_and_mutation_limits_include_empty_row_allocations() {
    use c4_project::StateListLimits;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let mut store = DriverStateStore::open_working(
        &path,
        StateReadLimits {
            max_key_bytes: 12,
            max_value_bytes: 32,
        },
    )
    .unwrap();
    assert!(matches!(
        store.write(205, b"thirteen-byte", b"x"),
        Err(Error::Limit {
            kind: "state key bytes",
            ..
        })
    ));
    assert!(matches!(
        store.write(205, b"x", &[0; 33]),
        Err(Error::Limit {
            kind: "state value bytes",
            ..
        })
    ));
    store.write(300, b"", b"").unwrap();
    assert!(matches!(
        store.list_with_limits(
            300,
            StateListLimits {
                max_entries: 1,
                max_total_bytes: 0
            }
        ),
        Err(Error::Limit {
            kind: "state list bytes",
            ..
        })
    ));
    assert!(matches!(
        store.list_with_limits(
            300,
            StateListLimits {
                max_entries: 0,
                max_total_bytes: 1024
            }
        ),
        Err(Error::Limit {
            kind: "state list entries",
            ..
        })
    ));
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO item_state(item_id,name,value) VALUES(301,'null',NULL)",
        [],
    )
    .unwrap();
    assert!(
        matches!(store.list(301),Err(Error::StateValueType{storage_type}) if storage_type=="null")
    );
}

#[test]
fn key_only_enumeration_handles_null_values_and_native_clear_prefix_edge() {
    use c4_project::{StateListLimits, StateMutation};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("DELETE FROM item_state WHERE item_id=300;
        INSERT INTO item_state(item_id,name,value) VALUES(300,'[:default:]','keep'),(300,cast(X'5B3A64656661756C743A5D00737566666978' AS TEXT),NULL),(300,'k','remove'),(300,cast(X'6B00737566666978' AS TEXT),NULL),(300,'other',X'000102'),(300,'',NULL);").unwrap();
    let mut store = DriverStateStore::open_working(&path, StateReadLimits::default()).unwrap();
    assert!(store.list(300).is_err());
    let keys = store
        .list_keys_with_limits(
            300,
            StateListLimits {
                max_entries: 6,
                max_total_bytes: 1024,
            },
        )
        .unwrap();
    assert_eq!(keys.len(), 6);
    assert!(keys.contains(&b"[:default:]\0suffix".to_vec()));
    assert!(keys.contains(&b"k\0suffix".to_vec()));
    assert!(keys.contains(&vec![]));
    assert!(matches!(
        store.list_keys_with_limits(
            300,
            StateListLimits {
                max_entries: 5,
                max_total_bytes: 1024
            }
        ),
        Err(Error::Limit {
            kind: "state list entries",
            ..
        })
    ));
    assert!(matches!(
        store.list_keys_with_limits(
            300,
            StateListLimits {
                max_entries: 6,
                max_total_bytes: 0
            }
        ),
        Err(Error::Limit {
            kind: "state list bytes",
            ..
        })
    ));
    // The native adapter converts enumerated names to C strings, protects the
    // converted default key, then deletes converted identities. Suffix rows
    // survive because deletion targets the prefix identity, not the raw name.
    let prefixes = keys
        .iter()
        .map(|key| key.split(|byte| *byte == 0).next().unwrap().to_vec())
        .filter(|key| key != b"[:default:]")
        .collect::<std::collections::BTreeSet<_>>();
    let operations = prefixes
        .iter()
        .map(|key| StateMutation::Delete {
            device_id: 300,
            key,
        })
        .collect::<Vec<_>>();
    store.apply(&operations).unwrap();
    assert_eq!(
        store
            .list_keys_with_limits(300, StateListLimits::default())
            .unwrap(),
        vec![
            b"[:default:]".to_vec(),
            b"[:default:]\0suffix".to_vec(),
            b"k\0suffix".to_vec()
        ]
    );
}
