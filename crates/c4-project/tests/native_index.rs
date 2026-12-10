use c4_project::{Error, Item, NativeProjectIndex, NativeProjectNode, NativeProjectStore};
use rusqlite::Connection;

fn node(id: u32, parent_id: u32, item_type: i64) -> NativeProjectNode {
    NativeProjectNode {
        id,
        parent_id,
        item_type,
    }
}

fn item(id: i64, parent_id: i64, item_type: i64, position: i64) -> Item {
    Item {
        id,
        parent_id,
        item_type,
        position,
        name: format!("Synthetic {id}"),
        driver_file: None,
        enabled: Some(1),
        created_datetime: None,
        modified_datetime: None,
    }
}

#[test]
fn load_order_is_depth_first_parent_equal_range_and_protocols_are_leaves() {
    let index = NativeProjectIndex::from_load_order([
        node(30, 90, 7), // Children can precede their parent in the scan.
        node(1, 0, 1),
        node(90, 1, 4),
        node(20, 1, 7),
        node(10, 1, 4),
        node(99, 10, 7),
        node(5, 90, 7),
        node(4, 30, 7), // A protocol's children are not traversed.
        node(88, 0, 7), // A different root is outside the traversal.
    ])
    .unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [30, 5, 20, 99]);
    assert_eq!(index.protocol_ids(90).unwrap(), [30, 5]);
    assert_eq!(index.protocol_ids(30).unwrap(), [4]); // The root is excluded.
    assert!(index.contains(4));
    assert!(!index.contains(200));
    assert!(index.protocol_ids(200).is_err());
}

#[test]
fn committed_snapshot_retains_same_parent_order_despite_rename_position_or_scan_order() {
    let mut items = vec![
        item(1, 0, 1, 0),
        item(90, 1, 7, 50),
        item(10, 1, 7, -20),
        item(40, 1, 7, 0),
    ];
    let mut index = NativeProjectIndex::from_load_order(
        items
            .iter()
            .map(|item| NativeProjectNode::try_from(item).unwrap()),
    )
    .unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [90, 10, 40]);
    items[1].name = "Renamed synthetic item".into();
    items[1].position = -100;
    items[1].enabled = Some(0);
    items.reverse();
    index.sync_items(&items).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [90, 10, 40]);

    // A type change updates membership, retaining the equal-range position.
    items
        .iter_mut()
        .find(|item| item.id == 10)
        .unwrap()
        .item_type = 4;
    index.sync_items(&items).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [90, 40]);
    items
        .iter_mut()
        .find(|item| item.id == 10)
        .unwrap()
        .item_type = 7;
    index.sync_items(&items).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [90, 10, 40]);
}

#[test]
fn reparent_and_new_items_append_and_deletion_removes_history() {
    let mut nodes = vec![
        node(1, 0, 1),
        node(90, 1, 4),
        node(10, 1, 4),
        node(70, 90, 7),
        node(3, 90, 7),
        node(8, 10, 7),
    ];
    let mut index = NativeProjectIndex::from_load_order(nodes.clone()).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [70, 3, 8]);
    nodes
        .iter_mut()
        .find(|node| node.id == 70)
        .unwrap()
        .parent_id = 10;
    nodes.push(node(2, 90, 7));
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [3, 2, 8, 70]);
    nodes
        .iter_mut()
        .find(|node| node.id == 70)
        .unwrap()
        .parent_id = 90;
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [3, 2, 70, 8]);
    nodes.retain(|node| node.id != 3);
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [2, 70, 8]);
    assert!(!index.contains(3));

    // A reused identity observed after deletion is a new insertion.
    nodes.insert(0, node(3, 90, 7));
    index.sync_snapshot(nodes.clone()).unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [2, 70, 3, 8]);
    let rebuilt = NativeProjectIndex::from_load_order(nodes).unwrap();
    assert_eq!(rebuilt.protocol_ids(1).unwrap(), [3, 70, 2, 8]);
}

#[test]
fn failed_snapshot_is_atomic_for_missing_parents_cycles_duplicates_and_overflow() {
    let mut index =
        NativeProjectIndex::from_load_order([node(1, 0, 1), node(9, 1, 7), node(3, 1, 7)]).unwrap();
    let original = index.clone();
    for invalid in [
        vec![node(1, 0, 1), node(9, 200, 7)],
        vec![node(1, 9, 1), node(9, 1, 7)],
        vec![node(1, 0, 1), node(9, 1, 7), node(9, 1, 7)],
    ] {
        assert!(index.sync_snapshot(invalid).is_err());
        assert_eq!(index, original);
    }
    for invalid in [
        item(-1, 1, 7, 0),
        item(i64::from(u32::MAX) + 1, 1, 7, 0),
        item(9, -1, 7, 0),
        item(9, i64::from(u32::MAX) + 1, 7, 0),
    ] {
        assert!(index.sync_items(&[item(1, 0, 1, 0), invalid]).is_err());
        assert_eq!(index, original);
    }
    assert_eq!(index.protocol_ids(1).unwrap(), [9, 3]);
}

#[test]
fn malformed_components_are_rejected_even_when_not_traversed() {
    for invalid in [
        vec![node(1, 0, 1), node(9, 1, 7), node(7, 8, 4), node(8, 7, 4)],
        vec![node(1, 0, 1), node(9, 1, 7), node(7, 200, 7)],
        vec![node(1, 0, 1), node(9, 9, 7)],
    ] {
        assert!(NativeProjectIndex::from_load_order(invalid).is_err());
    }
}

#[test]
fn item_and_protocol_result_limits_are_explicit_and_atomic() {
    let mut index = NativeProjectIndex::from_load_order([node(1, 0, 1)]).unwrap();
    let original = index.clone();
    let too_many = || (0..=NativeProjectIndex::MAX_NODES as u32).map(|id| node(id, 0, 1));
    assert!(matches!(
        NativeProjectIndex::from_load_order(too_many()),
        Err(Error::Limit {
            kind: "native project items",
            ..
        })
    ));
    assert!(matches!(
        index.sync_snapshot(too_many()),
        Err(Error::Limit { .. })
    ));
    assert_eq!(index, original);

    let mut nodes = vec![node(1, 0, 1)];
    nodes.extend((2..=NativeProjectIndex::MAX_PROTOCOL_IDS as u32 + 2).map(|id| node(id, 1, 7)));
    index.sync_snapshot(nodes.clone()).unwrap();
    assert!(matches!(
        index.protocol_ids(1),
        Err(Error::Limit {
            kind: "native protocol item results",
            ..
        })
    ));
    nodes.pop();
    index.sync_snapshot(nodes).unwrap();
    let protocols = index.protocol_ids(1).unwrap();
    assert_eq!(protocols.len(), NativeProjectIndex::MAX_PROTOCOL_IDS);
    assert_eq!(protocols.first(), Some(&2));
    assert_eq!(
        protocols.last(),
        Some(&(NativeProjectIndex::MAX_PROTOCOL_IDS as u32 + 1))
    );
}

#[test]
fn deep_hierarchies_do_not_use_recursive_rust_stack_frames() {
    let depth = 20_000;
    let index = NativeProjectIndex::from_load_order(
        (1..=depth)
            .rev()
            .map(|id| node(id, id - 1, if id == depth { 7 } else { 4 })),
    )
    .unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [depth]);
}

#[test]
fn sqlite_loader_uses_exact_full_projection_scan_and_never_mutates_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("synthetic-project.db");
    let mut sql = Connection::open(&path).unwrap();
    // A hidden rowid makes scan order differ from item identity. The native
    // schema reader accepts this fixture without inferring ordering from a PK.
    let fixture = include_str!("../../../tools/tests/fixtures/project-v4.sql").replacen(
        "id INTEGER NOT NULL PRIMARY KEY UNIQUE, parent_id INTEGER NOT NULL,",
        "id INTEGER NOT NULL UNIQUE, parent_id INTEGER NOT NULL,",
        1,
    );
    sql.execute_batch(&fixture).unwrap();
    sql.execute_batch(
        "INSERT INTO items(id,parent_id,name,type,position) VALUES
         (1,0,'Root',1,0),(80,1,'Floor',4,50),(70,80,'First',7,100),
         (3,80,'Second',7,-20),(12,1,'Third',7,0),(9,70,'Hidden',7,0);
         CREATE INDEX synthetic_covering_index ON items(parent_id,type,id);
         ALTER TABLE items ADD COLUMN unrecognized_payload BLOB;
         UPDATE items SET unrecognized_payload=x'0080ff';
         CREATE TABLE unrecognized_table(payload BLOB);
         INSERT INTO unrecognized_table VALUES(x'ff8000');",
    )
    .unwrap();
    let full: Vec<u32> = sql
        .prepare("SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items;")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let reduced: Vec<u32> = sql
        .prepare("SELECT id,parent_id,type FROM items;")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(full, [1, 80, 70, 3, 12, 9]);
    assert_ne!(full, reduced); // Guard against simplifying to a covering scan.
    let before = std::fs::read(&path).unwrap();
    let store = NativeProjectStore::open_existing(&path).unwrap();
    let mut index = store.project_index().unwrap();
    assert_eq!(index.protocol_ids(1).unwrap(), [70, 3, 12]);
    assert_eq!(store.protocol_item_ids().unwrap(), [70, 3, 12]);

    // A writer's uncommitted move is invisible to the read-only loader and
    // must not become insertion history when the transaction rolls back.
    let transaction = sql.transaction().unwrap();
    transaction
        .execute("UPDATE items SET parent_id=1 WHERE id=70", [])
        .unwrap();
    index
        .sync_snapshot([
            node(1, 0, 1),
            node(80, 1, 4),
            node(70, 80, 7),
            node(3, 80, 7),
            node(12, 1, 7),
            node(9, 70, 7),
        ])
        .unwrap();
    assert_eq!(store.project_index().unwrap(), index);
    transaction.rollback().unwrap();
    assert_eq!(store.project_index().unwrap(), index);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
