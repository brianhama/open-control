#![cfg(unix)]

use c4_project::{
    Project,
    initialize::{
        COMPLETION_MARKER, InitializationError, create_empty_project, create_native_profile,
    },
};
use rusqlite::{Connection, types::ValueRef};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, Barrier},
};

fn json_cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(value) => json!(value),
        ValueRef::Text(value) => json!(std::str::from_utf8(value).unwrap()),
        _ => panic!("unexpected native schema metadata value"),
    }
}

fn inspect(path: &Path) -> Value {
    let connection = Connection::open(path).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    let application: i64 = connection
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .unwrap();
    let schema = connection.prepare("SELECT type,name,tbl_name,sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY type,name").unwrap()
        .query_map([], |row| Ok((0..4).map(|index| json_cell(row.get_ref(index).unwrap())).collect::<Vec<_>>())).unwrap()
        .collect::<Result<Vec<_>, _>>().unwrap();
    let mut tables = serde_json::Map::new();
    for table in schema.iter().filter(|entry| entry[0] == "table") {
        let name = table[1].as_str().unwrap();
        let columns = connection
            .prepare(&format!("PRAGMA table_info({name})"))
            .unwrap()
            .query_map([], |row| {
                Ok((0..6)
                    .map(|index| json_cell(row.get_ref(index).unwrap()))
                    .collect::<Vec<_>>())
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let count: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {name}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "native initializer does not create rows");
        tables.insert(name.into(), json!({"columns":columns,"rows":[]}));
    }
    json!({"user_version":version,"application_id":application,"schema":schema,"tables":tables})
}

#[test]
fn empty_profile_matches_original_schema_text_columns_versions_and_zero_rows() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let destination = parent.join("native");
    let receipt = create_native_profile(&destination).unwrap();
    let native: Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/project-format/native-initialization.json"
    ))
    .unwrap();
    for database in &receipt.databases {
        let path = destination.join(&database.name);
        assert_eq!(
            inspect(&path),
            native["initialized_databases"][&database.name],
            "{}",
            database.name
        );
        assert_eq!(database.bytes, fs::metadata(path).unwrap().len());
        assert_eq!(database.sha256.len(), 64);
    }
    assert_eq!(receipt.reference_profile, "3.3.3.660628-res");
    assert_eq!(receipt.paths.project, destination.join("project.db"));
    assert_eq!(receipt.paths.state, destination.join("state.db"));
    assert_eq!(receipt.paths.system, destination.join("system.db"));
    assert!(receipt.completion_marker.is_file());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 4);
    assert_eq!(
        fs::read_dir(&parent).unwrap().count(),
        1,
        "private staging is removed"
    );
    let project = Project::load(&receipt.paths.project).unwrap();
    assert!(project.items.is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        assert_eq!(
            fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for entry in fs::read_dir(&destination).unwrap() {
            let metadata = entry.unwrap().metadata().unwrap();
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
            assert_eq!(metadata.nlink(), 1, "no staging hard links survive return");
        }
    }
}

#[test]
fn standalone_empty_project_matches_native_schema_and_refuses_overwrites() {
    use std::os::unix::fs::PermissionsExt;
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let path = parent.join("custom.db");
    create_empty_project(&path).unwrap();
    let native: Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/project-format/native-initialization.json"
    ))
    .unwrap();
    assert_eq!(
        inspect(&path),
        native["initialized_databases"]["project.db"]
    );
    assert!(Project::load(&path).unwrap().items.is_empty());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
    let original = fs::read(&path).unwrap();
    assert!(create_empty_project(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn competing_empty_project_initializers_publish_only_one_complete_file() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let path = parent.join("project.db");
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                create_empty_project(path)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(Project::load(&path).unwrap().items.is_empty());
    assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
}

#[test]
fn initialization_refuses_existing_files_and_even_empty_directories_without_changes() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let file = parent.join("existing-file");
    fs::write(&file, "retain").unwrap();
    assert!(create_native_profile(&file).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"retain");
    let directory = parent.join("existing-directory");
    fs::create_dir(&directory).unwrap();
    assert!(create_native_profile(&directory).is_err());
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    let destination = parent.join("created");
    create_native_profile(&destination).unwrap();
    let before = fs::read(destination.join(COMPLETION_MARKER)).unwrap();
    assert!(create_native_profile(&destination).is_err());
    assert_eq!(
        fs::read(destination.join(COMPLETION_MARKER)).unwrap(),
        before
    );
}

#[test]
fn paths_reject_relative_parent_traversal_missing_parents_and_symbolic_links() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    assert!(matches!(
        create_native_profile("relative-native-profile"),
        Err(InitializationError::Invalid(_))
    ));
    assert!(create_native_profile(parent.join("../escape")).is_err());
    assert!(create_native_profile(parent.join("missing/child")).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let alias = parent.join("alias");
        symlink(&parent, &alias).unwrap();
        assert!(create_native_profile(alias.join("escape")).is_err());
        let broken = parent.join("broken");
        symlink(parent.join("absent"), &broken).unwrap();
        assert!(create_native_profile(&broken).is_err());
        assert!(broken.is_symlink());
    }
    assert!(!parent.join("escape").exists());
}

#[test]
fn native_trigger_defaults_foreign_keys_and_cascade_constraints_are_effective() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let receipt = create_native_profile(parent.join("native")).unwrap();
    let connection = Connection::open(receipt.paths.project).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=OFF;
        INSERT INTO items(id,parent_id,name,type,position) VALUES(1,0,'Synthetic',1,0);
        INSERT INTO events(id,item_id,event_id) VALUES(1,1,38);
        INSERT INTO code_items(id,code_item_id,event_id,parent_id,position,item_id,type) VALUES(1,1,1,0,0,1,1);
        UPDATE items SET name='Updated' WHERE id=1;").unwrap();
    let (enabled, timestamp): (i64, String) = connection
        .query_row(
            "SELECT enabled,modified_datetime FROM items WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(enabled, 1);
    assert_eq!(timestamp.len(), 20);
    assert!(timestamp.ends_with('Z'));
    let defaults: (i64, i64) = connection
        .query_row("SELECT enabled,expr_rank FROM code_items", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(defaults, (1, 0));
    assert!(
        connection
            .execute(
                "INSERT INTO bindings(id,item_id,binding_id) VALUES(1,999,1)",
                []
            )
            .is_err()
    );
    assert!(
        connection
            .execute("INSERT INTO events(id,item_id,event_id) VALUES(2,1,38)", [])
            .is_err()
    );
    connection
        .execute("DELETE FROM events WHERE id=1", [])
        .unwrap();
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM code_items", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn competing_initializers_publish_one_complete_profile_without_merging() {
    let temporary = tempfile::tempdir().unwrap();
    let parent = temporary.path().canonicalize().unwrap();
    let destination = parent.join("shared");
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = destination.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                create_native_profile(path)
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 4);
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
}
