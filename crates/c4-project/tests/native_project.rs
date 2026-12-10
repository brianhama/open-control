use c4_project::{Error, NativeProjectStore};
use rusqlite::{Connection, params};

#[test]
fn native_settings_use_sqlite_int_and_cstring_getters_with_fresh_reads() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(include_str!("../../../tools/tests/fixtures/project-v4.sql"))
        .unwrap();
    sql.execute_batch("INSERT INTO items(id,parent_id,name,type,position) VALUES(1,0,'Root',1,0),(2,1,'Floor',4,1),(3,2,'Protocol',7,2),(4,3,'Below protocol',7,3),(5,0,'Other root',7,0)").unwrap();
    let project = NativeProjectStore::open_existing(&path).unwrap();
    assert!(!project.din_rail_arc_fault().unwrap());
    assert_eq!(project.keycap_finish().unwrap(), 0);
    let expected = [
        b"0000ff", b"000000", b"000000", b"0000ff", b"0000ff", b"000000",
    ];
    for (index, color) in expected.iter().enumerate() {
        assert_eq!(
            project.keypad_color(index as u32).unwrap(),
            color.as_slice()
        );
    }
    assert!(project.keypad_color(6).unwrap().is_empty());
    assert!(project.keypad_color(u32::MAX).unwrap().is_empty());
    assert!(project.item_exists(3).unwrap());
    assert!(!project.item_exists(99).unwrap());
    assert_eq!(project.protocol_item_ids().unwrap(), [3]);
    sql.execute(
        "INSERT INTO project_settings(name,value) VALUES('din_rail_arc_fault','4294967296')",
        [],
    )
    .unwrap();
    assert!(!project.din_rail_arc_fault().unwrap());
    sql.execute(
        "UPDATE project_settings SET value='-2junk' WHERE name='din_rail_arc_fault'",
        [],
    )
    .unwrap();
    assert!(project.din_rail_arc_fault().unwrap());
    sql.execute(
        "INSERT INTO project_settings(name,value) VALUES('keycap_finish','-4294967295junk')",
        [],
    )
    .unwrap();
    assert_eq!(project.keycap_finish().unwrap(), 1);
    sql.execute(
        "UPDATE project_settings SET value='37' WHERE name='keycap_finish'",
        [],
    )
    .unwrap();
    assert_eq!(project.keycap_finish().unwrap(), 37);
    sql.execute(
        "INSERT INTO project_settings(name,value) VALUES('top_on',cast(?1 AS TEXT))",
        params![b"ab\0ignored".as_slice()],
    )
    .unwrap();
    assert_eq!(project.keypad_color(0).unwrap(), b"ab");
    sql.execute(
        "UPDATE project_settings SET value='' WHERE name='top_on'",
        [],
    )
    .unwrap();
    assert_eq!(project.keypad_color(0).unwrap(), b"0000ff");
    sql.execute(
        "UPDATE project_settings SET value=NULL WHERE name='top_on'",
        [],
    )
    .unwrap();
    assert_eq!(project.keypad_color(0).unwrap(), b"0000ff");
    sql.execute(
        "UPDATE project_settings SET value='  not-hex  ' WHERE name='top_on'",
        [],
    )
    .unwrap();
    assert_eq!(project.keypad_color(0).unwrap(), b"  not-hex  ");
    let before = std::fs::read(&path).unwrap();
    project.keycap_finish().unwrap();
    project.keypad_color(0).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn native_setting_limits_and_schema_errors_do_not_create_or_modify_files() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.db");
    assert!(NativeProjectStore::open_existing(&missing).is_err());
    assert!(!missing.exists());
    let path = directory.path().join("project.db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(include_str!("../../../tools/tests/fixtures/project-v4.sql"))
        .unwrap();
    sql.execute(
        "INSERT INTO project_settings(name,value) VALUES('top_on',?1)",
        ["x".repeat(65537)],
    )
    .unwrap();
    let project = NativeProjectStore::open_existing(&path).unwrap();
    assert!(matches!(project.keypad_color(0), Err(Error::Limit { .. })));
}
