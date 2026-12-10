use c4_project::{ControllerStore, FolderKind, ItemDataValue};
use rusqlite::{Connection, params};
mod common;

fn fixture(path: &std::path::Path) {
    common::fixture(path);
    let sql = Connection::open(path).unwrap();
    sql.execute_batch("INSERT INTO items VALUES(1,0,'Synthetic Root',1,0,'',1,NULL,NULL);
        INSERT INTO items VALUES(2,1,'Synthetic Site',2,1,'',1,NULL,NULL);
        INSERT INTO items VALUES(3,2,'Synthetic Building',3,1,'',1,NULL,NULL);
        INSERT INTO items VALUES(4,3,'Synthetic Floor',4,1,'',1,NULL,NULL);
        INSERT INTO project_settings VALUES(1,'current_item_id','100');
        CREATE TRIGGER item_modified AFTER UPDATE ON items BEGIN UPDATE items SET modified_datetime=strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE id=new.id; END;").unwrap();
}

#[test]
fn folder_metadata_failure_rolls_back_item_and_allocator() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER fail_property BEFORE INSERT ON item_properties BEGIN SELECT RAISE(ABORT,'synthetic property failure'); END;").unwrap();
    let before = store.items().unwrap();
    assert!(store.add_folder_with_properties(1, "Home", FolderKind::Site, &[("tag".into(), "test".into())]).is_err());
    assert_eq!(store.items().unwrap(), before);
    assert_eq!(store.project_setting("current_item_id").unwrap().unwrap().value.as_deref(), Some("100"));
    sql.execute_batch("DROP TRIGGER fail_property;").unwrap();
    let added = store.add_folder_with_properties(1, "Home", FolderKind::Site, &[("tag".into(), "test".into())]).unwrap();
    assert_eq!(added.after[0].id, 201);
}

#[test]
fn folder_operations_match_original_allocation_ranks_and_source_gaps() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let added_site = store
        .add_folder(1, "Second Site", FolderKind::Site)
        .unwrap();
    assert_eq!(
        (added_site.after[0].id, added_site.after[0].position),
        (201, 3)
    );
    let building = store
        .add_folder(2, "Second Building", FolderKind::Building)
        .unwrap()
        .after[0]
        .clone();
    let floor = store
        .add_folder(3, "Second Floor", FolderKind::Floor)
        .unwrap()
        .after[0]
        .clone();
    assert_eq!(floor.id, 203);
    assert_eq!(floor.position, 3);
    assert_eq!(floor.driver_file.as_deref(), Some(""));
    assert_eq!(floor.enabled, Some(1));
    assert!(floor.created_datetime.as_deref().unwrap().ends_with('Z'));
    assert_eq!(floor.modified_datetime, None);
    let renamed = store.rename_folder(4, "Renamed Floor").unwrap();
    assert_eq!(renamed.descriptor_event, Some(8));
    assert!(renamed.after[0].modified_datetime.is_some());
    assert_eq!(
        store
            .rename_folder(4, "Renamed Floor")
            .unwrap()
            .descriptor_event,
        None
    );
    store.move_folder(floor.id, 3, Some(4)).unwrap();
    assert_eq!(store.item(floor.id).unwrap().unwrap().position, 1);
    assert_eq!(store.item(4).unwrap().unwrap().position, 3);
    store.move_folder(floor.id, building.id, None).unwrap();
    assert_eq!(
        store.item(floor.id).unwrap().unwrap().parent_id,
        building.id
    );
    assert_eq!(store.item(4).unwrap().unwrap().position, 3);
    let removed = store.remove_folder_tree(building.id).unwrap();
    assert_eq!(removed.descriptor_event, Some(11));
    assert_eq!(removed.before.len(), 2);
    assert!(store.item(building.id).unwrap().is_none());
    assert!(store.item(floor.id).unwrap().is_none());
    assert_eq!(store.item(4).unwrap().unwrap().position, 3);
    assert_eq!(
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT value FROM project_settings WHERE name='current_item_id'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "203"
    );
}

#[test]
fn invalid_tree_operations_and_foreign_keys_roll_back_every_row_and_trigger() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(store.add_folder(1, "Invalid", FolderKind::Floor).is_err());
    assert!(store.rename_folder(100001, "Agent").is_err());
    assert!(store.move_folder(4, 1, None).is_err());
    assert!(store.move_folder(4, 3, Some(999)).is_err());
    let sql = Connection::open(&path).unwrap();
    sql.execute("INSERT INTO bindings(item_id,binding_id) VALUES(4,1)", [])
        .unwrap();
    let before = store.items().unwrap();
    assert!(store.remove_folder_tree(2).is_err());
    assert_eq!(store.items().unwrap(), before);
    sql.execute_batch("CREATE TRIGGER fail_move BEFORE UPDATE ON items WHEN new.id=4 BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
    let second = store
        .add_folder(3, "Second", FolderKind::Floor)
        .unwrap()
        .after[0]
        .id;
    let before = store.items().unwrap();
    assert!(store.move_folder(second, 3, Some(4)).is_err());
    assert_eq!(store.items().unwrap(), before);
    // A driver-backed descendant prevents destructive SQL-only deletion.
    sql.execute(
        "INSERT INTO items VALUES(999,201,'Native',6,1,'driver.c4i',1,NULL,NULL)",
        [],
    )
    .unwrap();
    assert!(store.remove_folder_tree(second).is_err());
    assert!(store.item(second).unwrap().is_some());
}

#[test]
fn tree_view_retains_unknown_settings_native_nodes_and_opaque_project_info() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    fixture(&path);
    let sql = Connection::open(&path).unwrap();
    for (id, name, value) in [
        (2, "country_code", "ZZ"),
        (3, "din_rail_panel", "1"),
        (4, "nominal_voltage", "230"),
        (5, "zipcode", "01234"),
        (6, "future_setting", "opaque"),
        (7, "project_info", "<tab name=\"Synthetic\"/><unknown/>"),
    ] {
        sql.execute(
            "INSERT INTO project_settings VALUES(?1,?2,?3)",
            params![id, name, value],
        )
        .unwrap();
    }
    let store = ControllerStore::open_existing(&path).unwrap();
    let tree = store.project_tree().unwrap();
    assert_eq!(tree.root_ids, vec![1]);
    assert_eq!(tree.native_data_required_ids, vec![100001]);
    assert!(
        tree.items
            .iter()
            .find(|v| v.item.id == 100001)
            .unwrap()
            .native_data_required
    );
    assert!(
        tree.settings
            .iter()
            .any(|s| s.name == "future_setting" && s.value.as_deref() == Some("opaque"))
    );
    let root = tree.items.iter().find(|v| v.item.id == 1).unwrap();
    assert_eq!(root.children, vec![2]);
    let field = |name| &root.itemdata.iter().find(|f| f.name == name).unwrap().value;
    assert_eq!(field("country_code"), &ItemDataValue::Text("ZZ".into()));
    assert_eq!(field("zipcode"), &ItemDataValue::Text("01234".into()));
    assert_eq!(field("din_rail_c4_panel"), &ItemDataValue::Boolean(true));
    assert_eq!(field("nominal_voltage"), &ItemDataValue::Integer(230));
    assert_eq!(
        field("project_info"),
        &ItemDataValue::XmlFragment("<tab name=\"Synthetic\"/><unknown/>".into())
    );
    if let ItemDataValue::Object(geo) = field("geo") {
        assert!(
            geo.iter()
                .all(|f| f.value == ItemDataValue::Text(String::new()))
        );
    } else {
        panic!("geo object expected");
    }
    assert_eq!(
        root.itemdata
            .iter()
            .map(|f| f.name.as_str())
            .take(3)
            .collect::<Vec<_>>(),
        vec!["uuid", "project_version", "zipcode"]
    );
    sql.execute(
        "UPDATE project_settings SET value='unknown' WHERE name='din_rail_panel'",
        [],
    )
    .unwrap();
    assert!(store.project_tree().is_err());
}
