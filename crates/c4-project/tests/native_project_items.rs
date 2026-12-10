use c4_project::{
    Error, NativeProjectIndex, NativeProjectItemMetadata, NativeProjectItems, NativeProjectNode,
    NativeProjectStore,
};
use rusqlite::Connection;

fn node(id: u32, parent_id: u32, item_type: i64) -> NativeProjectNode {
    NativeProjectNode {
        id,
        parent_id,
        item_type,
    }
}

fn metadata(id: u32, name: &[u8]) -> NativeProjectItemMetadata {
    NativeProjectItemMetadata {
        id,
        name: name.to_vec(),
    }
}

#[test]
fn agent_query_uses_type_equal_range_not_hierarchy_or_identity_and_matches_exact_tag() {
    let index = NativeProjectIndex::from_load_order([
        node(7, 30, 9),
        node(1, 0, 1),
        node(30, 1, 4),
        node(80, 1, 9),
        node(3, 30, 9),
        node(10, 0, 9),
        node(5, 1, 7),
        node(9, 1, 9),
    ])
    .unwrap();
    assert_eq!(index.item_ids_by_type(9), [7, 80, 3, 10, 9]);
    assert_eq!(index.subtree_ids(1).unwrap(), [1, 30, 7, 3, 80, 5, 9]);
    let names = NativeProjectItems::from_metadata([
        metadata(7, b"MultiDisplay Manager"),
        metadata(80, b"multidisplay manager"),
        metadata(3, b"Other"),
        metadata(10, b"Outside the main root"),
    ])
    .unwrap();
    let mut calls = Vec::new();
    let result = names
        .lua_agent_items(&index, |id| {
            calls.push(id);
            Ok(match id {
                7 | 80 | 10 => Some(b"lua_gen".to_vec()),
                3 => Some(b"Lua_Gen".to_vec()),
                9 => None,
                _ => panic!("non-agent was queried"),
            })
        })
        .unwrap();
    assert_eq!(calls, [7, 80, 3, 10, 9]);
    assert_eq!(
        result,
        [
            metadata(7, b"MultiDisplay Manager"),
            metadata(80, b"multidisplay manager"),
            metadata(10, b"Outside the main root"),
        ]
    );
    // The name is not a filter in Project slot 58. Room compares it later.
    assert_ne!(result[0].name, result[1].name);
}

#[test]
fn absent_driver_is_skipped_but_unknown_control_tag_or_missing_real_name_fails() {
    let index = NativeProjectIndex::from_load_order([node(1, 0, 1), node(2, 1, 9)]).unwrap();
    let names = NativeProjectItems::default();
    assert!(
        names
            .lua_agent_items(&index, |_| Ok(None))
            .unwrap()
            .is_empty()
    );
    assert!(
        names
            .lua_agent_items(&index, |_| Ok(Some(b"lua_gen\0".to_vec())))
            .unwrap()
            .is_empty()
    );
    assert!(
        names
            .lua_agent_items(&index, |_| Ok(Some(b" lua_gen".to_vec())))
            .unwrap()
            .is_empty()
    );
    assert!(
        names
            .lua_agent_items(&index, |_| Ok(Some(b"lua_gen".to_vec())))
            .is_err()
    );
    let error = names
        .lua_agent_items(&index, |_| Err(Error::Invalid("unknown actual tag".into())))
        .unwrap_err();
    assert!(error.to_string().contains("unknown actual tag"));
}

#[test]
fn item_subtree_contains_self_and_protocol_descendants_without_protocol_leaf_rule() {
    let index = NativeProjectIndex::from_load_order([
        node(1, 0, 1),
        node(8, 1, 9),
        node(20, 8, 7),
        node(4, 20, 7),
        node(3, 8, 9),
        node(50, 0, 9),
    ])
    .unwrap();
    assert_eq!(index.subtree_ids(8).unwrap(), [8, 20, 4, 3]);
    assert_eq!(index.protocol_ids(8).unwrap(), [20]);
    assert_eq!(index.subtree_ids(20).unwrap(), [20, 4]);
    assert!(index.subtree_ids(500).unwrap().is_empty());
}

#[test]
fn type_history_is_independent_of_parent_history_and_failed_sync_is_atomic() {
    let mut nodes = vec![node(1, 0, 1), node(7, 1, 9), node(3, 1, 9), node(5, 1, 4)];
    let mut index = NativeProjectIndex::from_load_order(nodes.clone()).unwrap();
    nodes.reverse();
    nodes.iter_mut().find(|n| n.id == 7).unwrap().parent_id = 5;
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.item_ids_by_type(9), [7, 3]);
    nodes.iter_mut().find(|n| n.id == 5).unwrap().item_type = 9;
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.item_ids_by_type(9), [7, 3, 5]);
    let before = index.clone();
    nodes.push(node(90, 999, 9));
    assert!(index.sync_snapshot(nodes).is_err());
    assert_eq!(index, before);
}

#[test]
fn metadata_admission_is_bounded_and_preserves_raw_case_and_bytes() {
    let raw = metadata(2, b"\xffRaw Name");
    let names = NativeProjectItems::from_metadata([raw.clone()]).unwrap();
    let index = NativeProjectIndex::from_load_order([node(2, 0, 9)]).unwrap();
    assert_eq!(
        names
            .lua_agent_items(&index, |_| Ok(Some(b"lua_gen".to_vec())))
            .unwrap(),
        [raw]
    );
    assert!(NativeProjectItems::from_metadata([metadata(1, b"A"), metadata(1, b"B")]).is_err());
    assert!(NativeProjectItems::from_metadata([metadata(1, b"A\0B")]).is_err());
    assert!(matches!(
        NativeProjectItems::from_metadata([metadata(
            1,
            &vec![b'x'; NativeProjectItems::MAX_NAME_BYTES + 1]
        ),]),
        Err(Error::Limit {
            kind: "native project item name bytes",
            ..
        })
    ));
}

#[test]
fn names_come_from_read_only_original_rows_and_preserve_source_database_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("synthetic-project.db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(include_str!("../../../tools/tests/fixtures/project-v4.sql"))
        .unwrap();
    sql.execute_batch(
        "INSERT INTO items(id,parent_id,name,type,position) VALUES
        (1,0,'Root',1,0),(20,1,'MultiDisplay Manager',9,0),(3,1,'multidisplay manager',9,0);",
    )
    .unwrap();
    drop(sql);
    let before = std::fs::read(&path).unwrap();
    let source = NativeProjectStore::open_existing(&path).unwrap();
    let index = source.project_index().unwrap();
    let names = source.project_items().unwrap();
    let query = names
        .lua_agent_items(&index, |_| Ok(Some(b"lua_gen".to_vec())))
        .unwrap();
    assert_eq!(
        query,
        [
            metadata(3, b"multidisplay manager"),
            metadata(20, b"MultiDisplay Manager")
        ]
    );
    assert_eq!(std::fs::read(path).unwrap(), before);
}
