use c4_project::{ControllerStore, FolderKind, ProjectSetting};

fn setting(name: &str, value: &str) -> ProjectSetting {
    ProjectSetting {
        name: name.into(),
        value: Some(value.into()),
    }
}

#[test]
fn root_and_allocator_persist_and_support_a_complete_folder_tree() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("project.db");
    c4_project::initialize::create_empty_project(&path).unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert_eq!(
        store
            .create_project_root("My & Home", &[setting("uuid", "test-project")])
            .unwrap(),
        1
    );
    let site = store.add_folder(1, "Site", FolderKind::Site).unwrap().after[0].id;
    assert_eq!(site, 201);
    let building = store
        .add_folder(site, "Building", FolderKind::Building)
        .unwrap()
        .after[0]
        .id;
    store
        .add_folder(building, "Floor", FolderKind::Floor)
        .unwrap();
    store.save_project().unwrap();
    drop(store);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert_eq!(store.project_tree().unwrap().root_ids, vec![1]);
    assert_eq!(store.items().unwrap().len(), 4);
    assert_eq!(
        store
            .project_setting("current_item_id")
            .unwrap()
            .unwrap()
            .value
            .as_deref(),
        Some("203")
    );
    assert_eq!(
        store
            .project_setting("uuid")
            .unwrap()
            .unwrap()
            .value
            .as_deref(),
        Some("test-project")
    );
    assert!(store.create_project_root("Replacement", &[]).is_err());
    assert_eq!(store.item(1).unwrap().unwrap().name, "My & Home");
}

#[test]
fn failed_root_settings_roll_back_root_and_allocator() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("project.db");
    c4_project::initialize::create_empty_project(&path).unwrap();
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TRIGGER reject_uuid BEFORE INSERT ON project_settings WHEN new.name='uuid' BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    assert!(
        store
            .create_project_root("Root", &[setting("uuid", "test")])
            .is_err()
    );
    assert!(store.items().unwrap().is_empty());
    assert!(store.project_setting("current_item_id").unwrap().is_none());
    assert!(store.create_project_root("", &[]).is_err());
    assert!(
        store
            .create_project_root("Root", &[setting("current_item_id", "1")])
            .is_err()
    );
}

#[test]
fn existing_allocator_and_settings_are_preserved() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().canonicalize().unwrap().join("project.db");
    c4_project::initialize::create_empty_project(&path).unwrap();
    let mut store = ControllerStore::open_existing(&path).unwrap();
    store
        .set_project_settings(&[
            setting("current_item_id", "500"),
            setting("future-setting", "retain"),
        ])
        .unwrap();
    store.create_project_root("Root", &[]).unwrap();
    assert_eq!(
        store.add_folder(1, "Site", FolderKind::Site).unwrap().after[0].id,
        501
    );
    assert_eq!(
        store
            .project_setting("future-setting")
            .unwrap()
            .unwrap()
            .value
            .as_deref(),
        Some("retain")
    );
}
