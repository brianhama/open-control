//! Offline mutations of deliberate working copies. The caller must stop all
//! writers and obtain confirmation before entering these operations.

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Set every selected item's persisted enabled flag in one transaction.
/// Exactly one selector is required. A bad/protected selected row rejects the
/// whole operation, including changes that would otherwise have succeeded.
pub fn set_enabled(
    project: &Path,
    item: Option<i64>,
    file: Option<&str>,
    enabled: bool,
) -> Result<Value> {
    if item.is_some() == file.is_some() {
        return Err("specify exactly one of --item or --file".into());
    }
    if item.is_some_and(|id| id <= 0) || file.is_some_and(str::is_empty) {
        return Err("item IDs must be positive and driver filenames must be nonempty".into());
    }
    let path = checked_file(project)?;
    // Validate the full native project shape before opening a writer.
    c4_project::Project::load(&path)?;
    let mut db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA recursive_triggers=OFF; PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version != 4 {
        return Err("only native project schema version 4 is supported".into());
    }
    let all = read_items(&tx)?;
    let roots: Vec<i64> = all
        .values()
        .filter(|row| {
            item == Some(row.id) || file.is_some_and(|f| row.driver.as_deref() == Some(f))
        })
        .map(|row| row.id)
        .collect();
    let selected = select_subtrees(&all, &roots)?;
    let mut changes = Vec::new();
    for id in selected {
        let Row {
            id,
            name,
            kind,
            driver,
            before,
            ..
        } = &all[&id];
        let after = i64::from(enabled);
        if *before != Some(after) {
            tx.execute(
                "UPDATE items SET enabled=?1 WHERE id=?2",
                params![after, id],
            )?;
        }
        changes.push(json!({"id":id,"name":name,"type":kind,"driver_file":driver,"before":before,"after":after}));
    }
    tx.commit()?;
    Ok(json!({"scope":"persisted_item_flags","items":changes}))
}

fn eligible(kind: i64) -> bool {
    matches!(kind, 6 | 7 | 9)
}

#[derive(Clone)]
struct Row {
    id: i64,
    parent: i64,
    name: String,
    kind: i64,
    driver: Option<String>,
    before: Option<i64>,
}
fn read_items(db: &Connection) -> Result<BTreeMap<i64, Row>> {
    let mut query = db.prepare(
        "SELECT id,parent_id,name,type,driver_file,enabled FROM items ORDER BY id LIMIT 100001",
    )?;
    let rows = query
        .query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                parent: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                driver: r.get(4)?,
                before: r.get(5)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if rows.len() > 100000 {
        return Err("project exceeds 100000 items".into());
    }
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}
fn protected(row: &Row) -> bool {
    [100001, 100116, 100117, 100123].contains(&row.id)
        || [
            "Fake Variable Agent",
            "Update Manager",
            "Remote Access",
            "Z-Wave",
        ]
        .contains(&row.name.as_str())
}
fn select_subtrees(all: &BTreeMap<i64, Row>, roots: &[i64]) -> Result<Vec<i64>> {
    if roots.is_empty() {
        return Err("no such item exists".into());
    }
    let mut children: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for row in all.values() {
        children.entry(row.parent).or_default().push(row.id);
    }
    for id in roots {
        let row = all.get(id).ok_or("no such item exists")?;
        if !eligible(row.kind) {
            return Err(format!(
                "item {id} has unsupported type {}; requires a device, combo, or agent",
                row.kind
            )
            .into());
        }
        if row.kind == 7 && all.get(&row.parent).is_none_or(|p| eligible(p.kind)) {
            return Err(
                "proxy belongs to a device or has no parent; select its containing device".into(),
            );
        }
    }
    let mut selected = BTreeSet::new();
    for root in roots {
        let mut visiting = BTreeSet::new();
        let mut stack = vec![(*root, false)];
        while let Some((id, exit)) = stack.pop() {
            if exit {
                visiting.remove(&id);
                selected.insert(id);
                continue;
            }
            if visiting.contains(&id) {
                return Err("item subtree contains a cycle".into());
            }
            if selected.contains(&id) {
                continue;
            }
            let row = all.get(&id).ok_or("missing child item")?;
            if protected(row) {
                return Err(format!(
                    "protected system agent cannot be changed: {id} ({})",
                    row.name
                )
                .into());
            }
            visiting.insert(id);
            stack.push((id, true));
            if let Some(ids) = children.get(&id) {
                stack.extend(ids.iter().map(|id| (*id, false)));
            }
        }
    }
    Ok(selected.into_iter().collect())
}

pub fn remove(project: &Path, state: &Path, item: i64) -> Result<Value> {
    if item <= 0 {
        return Err("item IDs must be positive".into());
    }
    let project = checked_file(project)?;
    let state = checked_file(state)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = fs::metadata(&project)?;
        let b = fs::metadata(&state)?;
        if a.dev() == b.dev() && a.ino() == b.ino() {
            return Err("project and state paths alias the same file".into());
        }
    }
    c4_project::Project::load(&project)?;
    let mut db = Connection::open_with_flags(
        &project,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_URI,
    )?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
    )?;
    let state_uri = format!(
        "file:{}?mode=rw",
        state
            .to_str()
            .ok_or("state path is not UTF-8")?
            .bytes()
            .map(|b| format!("%{b:02X}"))
            .collect::<String>()
    );
    db.execute("ATTACH DATABASE ?1 AS item_state_db", [state_uri])?;
    for schema in ["main", "item_state_db"] {
        let mode: String =
            db.query_row(&format!("PRAGMA {schema}.journal_mode"), [], |r| r.get(0))?;
        if !["delete", "truncate", "persist"].contains(&mode.as_str()) {
            return Err("project remove requires rollback-journal databases; WAL/memory/off journaling is unsupported".into());
        }
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project_version: i64 = tx.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
    if project_version != 4 {
        return Err("only native project schema version 4 is supported".into());
    }
    let state_version: i64 = tx.query_row("PRAGMA item_state_db.user_version", [], |r| r.get(0))?;
    if state_version != 0 {
        return Err("only native state schema version 0 is supported".into());
    }
    tx.prepare("SELECT item_id,name,value FROM item_state_db.item_state LIMIT 0")?;
    let all = read_items(&tx)?;
    let selected = select_subtrees(&all, &[item])?;
    tx.execute_batch("CREATE TEMP TABLE dman_remove_ids(id INTEGER PRIMARY KEY);")?;
    for id in &selected {
        tx.execute("INSERT INTO dman_remove_ids VALUES(?1)", [id])?;
    }
    let external:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM code_items c LEFT JOIN events e ON c.event_id=e.id WHERE c.item_id IN (SELECT id FROM dman_remove_ids) AND (e.id IS NULL OR e.item_id NOT IN (SELECT id FROM dman_remove_ids)))",[],|r|r.get(0))?;
    if external {
        return Err(
            "external programming references this subtree; remove or reassign those actions first"
                .into(),
        );
    }
    let mut deleted = serde_json::Map::new();
    for (table, sql) in [
        (
            "bound_consumers",
            "DELETE FROM bound_consumers WHERE item_id IN (SELECT id FROM dman_remove_ids) OR parent_id IN (SELECT id FROM bindings WHERE item_id IN (SELECT id FROM dman_remove_ids))",
        ),
        (
            "bindings",
            "DELETE FROM bindings WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "code_items",
            "DELETE FROM code_items WHERE event_id IN (SELECT id FROM events WHERE item_id IN (SELECT id FROM dman_remove_ids))",
        ),
        (
            "events",
            "DELETE FROM events WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "item_properties",
            "DELETE FROM item_properties WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "network_bindings",
            "DELETE FROM network_bindings WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "variables",
            "DELETE FROM variables WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "item_state",
            "DELETE FROM item_state_db.item_state WHERE item_id IN (SELECT id FROM dman_remove_ids)",
        ),
        (
            "items",
            "DELETE FROM items WHERE id IN (SELECT id FROM dman_remove_ids)",
        ),
    ] {
        deleted.insert(table.into(), json!(tx.execute(sql, [])?));
    }
    tx.commit()?;
    Ok(json!({"scope":"persisted_device_subtree","items":selected,"deleted":deleted}))
}

fn checked_file(path: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    if path.file_name().is_none() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("database path must name a file without parent traversal".into());
    }
    let mut part = PathBuf::new();
    for component in path.components() {
        part.push(component);
        let metadata = fs::symlink_metadata(&part)?;
        if metadata.file_type().is_symlink() {
            return Err("symbolic links are not allowed in mutation paths".into());
        }
    }
    if !fs::metadata(&path)?.is_file() {
        return Err("database is not a regular file".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("project.db");
        c4_project::initialize::create_empty_project(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "INSERT INTO items VALUES(1,0,'Root',1,0,'',1,NULL,NULL);
            INSERT INTO items VALUES(2,1,'Site',2,1,'',1,NULL,NULL);
            INSERT INTO items VALUES(3,2,'Building',3,1,'',1,NULL,NULL);
            INSERT INTO items VALUES(4,3,'Floor',4,1,'',1,NULL,NULL);
            INSERT INTO items VALUES(10,4,'Device A',6,1,'driver.c4i',1,NULL,NULL);
            INSERT INTO items VALUES(11,4,'Device B',6,3,'driver.c4i',1,NULL,NULL);
            INSERT INTO items VALUES(100001,0,'Fake Variable Agent',9,0,'',1,NULL,NULL);",
        )
        .unwrap();
        (dir, path)
    }
    fn enabled(path: &Path, id: i64) -> i64 {
        Connection::open(path)
            .unwrap()
            .query_row("SELECT enabled FROM items WHERE id=?1", [id], |r| r.get(0))
            .unwrap()
    }
    #[test]
    fn selected_devices_toggle_transactionally_and_preserve_properties() {
        let (_dir, path) = fixture();
        let result = set_enabled(&path, None, Some("driver.c4i"), false).unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 2);
        assert_eq!(enabled(&path, 10), 0);
        assert_eq!(enabled(&path, 11), 0);
        set_enabled(&path, Some(10), None, true).unwrap();
        assert_eq!(enabled(&path, 10), 1);
        assert_eq!(enabled(&path, 11), 0);
        let db = Connection::open(path).unwrap();
        let row: (String, i64, Option<String>) = db
            .query_row(
                "SELECT name,parent_id,modified_datetime FROM items WHERE id=10",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((row.0, row.1), ("Device A".into(), 4));
        assert!(row.2.is_some());
    }
    #[test]
    fn invalid_and_protected_selection_never_partially_changes_rows() {
        let (_dir, path) = fixture();
        let db = Connection::open(&path).unwrap();
        db.execute(
            "UPDATE items SET driver_file='driver.c4i' WHERE id=100001",
            [],
        )
        .unwrap();
        assert!(set_enabled(&path, None, Some("driver.c4i"), false).is_err());
        assert_eq!(enabled(&path, 10), 1);
        assert_eq!(enabled(&path, 100001), 1);
        assert!(set_enabled(&path, Some(1), None, false).is_err());
        assert!(set_enabled(&path, Some(10), Some("driver.c4i"), false).is_err());
        assert!(set_enabled(&path, None, Some("' OR 1=1 --"), false).is_err());
        assert_eq!(enabled(&path, 10), 1);
    }
    #[test]
    fn missing_paths_are_not_created_and_symlinks_are_refused() {
        let (dir, path) = fixture();
        let missing = path.with_file_name("missing.db");
        assert!(set_enabled(&missing, Some(10), None, false).is_err());
        assert!(!missing.exists());
        #[cfg(unix)]
        {
            let link = dir.path().canonicalize().unwrap().join("alias.db");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(set_enabled(&link, Some(10), None, false).is_err());
            assert!(remove(&link, &path, 2).is_err());
            assert_eq!(enabled(&path, 10), 1);
        }
    }
    fn state_fixture(path: &Path) -> PathBuf {
        let state = path.with_file_name("state.db");
        let db = Connection::open(&state).unwrap();
        db.execute_batch("CREATE TABLE item_state(id INTEGER PRIMARY KEY,item_id INTEGER,name TEXT,value TEXT); INSERT INTO item_state VALUES(1,10,'name','private'); INSERT INTO item_state VALUES(2,11,'name','keep');").unwrap();
        state
    }
    #[test]
    fn descendant_flags_and_device_removal_preserve_other_items() {
        let (_dir, path) = fixture();
        let state = state_fixture(&path);
        let db = Connection::open(&path).unwrap();
        db.execute_batch("INSERT INTO items VALUES(12,10,'Proxy',7,1,'proxy.c4i',1,NULL,NULL);
            INSERT INTO bindings VALUES(1,10,1); INSERT INTO bindings VALUES(2,11,1);
            INSERT INTO bound_consumers VALUES(1,11,2,'a','x',1); INSERT INTO bound_consumers VALUES(2,10,2,'b','x',2);
            INSERT INTO events VALUES(1,10,9);
            INSERT INTO code_items(id,code_item_id,event_id,parent_id,position,item_id,type) VALUES(1,1,1,0,1,10,0);
            INSERT INTO item_properties VALUES(1,10,'x','y');
            INSERT INTO variables VALUES(1,10,1,'x','y',1,0,0,NULL);
            INSERT INTO network_bindings VALUES(1,10,1,0,'',NULL,NULL);").unwrap();
        set_enabled(&path, Some(10), None, false).unwrap();
        assert_eq!(enabled(&path, 12), 0);
        assert!(set_enabled(&path, Some(12), None, true).is_err());
        let result = remove(&path, &state, 10).unwrap();
        assert_eq!(result["items"], json!([10, 12]));
        assert_eq!(result["deleted"]["bound_consumers"], 2);
        assert_eq!(result["deleted"]["code_items"], 1);
        assert_eq!(result["deleted"]["item_state"], 1);
        assert_eq!(enabled(&path, 11), 1);
        assert_eq!(enabled(&path, 100001), 1);
        assert_eq!(
            Connection::open(state)
                .unwrap()
                .query_row("SELECT item_id FROM item_state", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            11
        );
    }
    #[test]
    fn removal_refuses_external_programming_and_missing_state_without_changes() {
        let (_dir, path) = fixture();
        let state = state_fixture(&path);
        let db = Connection::open(&path).unwrap();
        db.execute_batch("INSERT INTO events VALUES(1,11,9); INSERT INTO code_items(id,code_item_id,event_id,parent_id,position,item_id,type) VALUES(1,1,1,0,1,10,0);").unwrap();
        assert!(remove(&path, &state, 10).is_err());
        assert_eq!(enabled(&path, 10), 1);
        let missing = state.with_file_name("missing.db");
        assert!(remove(&path, &missing, 10).is_err());
        assert!(!missing.exists());
        assert!(remove(&path, &state, 100001).is_err());
        assert!(remove(&path, &state, 2).is_err());
        assert_eq!(
            Connection::open(state)
                .unwrap()
                .query_row("SELECT count(*) FROM item_state", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }

    #[test]
    fn late_state_failure_rolls_back_project_cleanup() {
        let (_dir, path) = fixture();
        let state = state_fixture(&path);
        let project_db = Connection::open(&path).unwrap();
        project_db
            .execute(
                "INSERT INTO item_properties VALUES(1,10,'keep','value')",
                [],
            )
            .unwrap();
        let state_db = Connection::open(&state).unwrap();
        state_db.execute_batch("CREATE TRIGGER refuse_delete BEFORE DELETE ON item_state BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
        assert!(remove(&path, &state, 10).is_err());
        assert_eq!(enabled(&path, 10), 1);
        assert_eq!(
            project_db
                .query_row("SELECT count(*) FROM item_properties", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            state_db
                .query_row("SELECT count(*) FROM item_state", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }

    #[test]
    fn cycles_and_protected_descendants_refuse_whole_subtree() {
        let (_dir, path) = fixture();
        let db = Connection::open(&path).unwrap();
        db.execute("UPDATE items SET parent_id=10 WHERE id=100001", [])
            .unwrap();
        assert!(set_enabled(&path, Some(10), None, false).is_err());
        assert_eq!(enabled(&path, 10), 1);
        db.execute_batch("UPDATE items SET parent_id=0 WHERE id=100001; UPDATE items SET parent_id=11 WHERE id=10; UPDATE items SET parent_id=10 WHERE id=11;").unwrap();
        assert!(set_enabled(&path, Some(10), None, false).is_err());
        assert_eq!(enabled(&path, 10), 1);
        assert_eq!(enabled(&path, 11), 1);
    }
}
