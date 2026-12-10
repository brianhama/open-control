//! Verified persisted folder-tree operations. Native device/room instantiation
//! is a separate driver-factory responsibility and is not simulated by SQL.
use crate::{ControllerStore, Error, Item, Result};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum FolderKind {
    Site,
    Building,
    Floor,
}
impl FolderKind {
    pub fn item_type(self) -> i64 {
        match self {
            Self::Site => 2,
            Self::Building => 3,
            Self::Floor => 4,
        }
    }
    fn parent_type(self) -> i64 {
        self.item_type() - 1
    }
}

/// Local committed persistence receipt, not proof of native callback ordering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemChange {
    pub before: Vec<Item>,
    pub after: Vec<Item>,
    pub descriptor_event: Option<u32>,
}

/// Protocol-neutral value kinds for XML/JSON serialization.
/// XML fragments retain their exact source; the JSON representation is an
/// object with an `xml` string, not a guessed object conversion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum ItemDataValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
    Object(Vec<ItemDataField>),
    XmlFragment(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemDataField {
    pub name: String,
    pub value: ItemDataValue,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectSetting {
    pub name: String,
    pub value: Option<String>,
}
/// Flat tree avoids recursive stack growth. Children are ordered by persisted
/// position then identity; all records remain present, including native nodes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemView {
    pub item: Item,
    pub itemdata: Vec<ItemDataField>,
    pub children: Vec<i64>,
    /// Full GetItems needs driver devicedata/state for these records. Consumers
    /// must report this unsupported surface rather than emit an empty itemdata
    /// as though a native-backed node were completely serialized.
    pub native_data_required: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectTree {
    pub root_ids: Vec<i64>,
    pub items: Vec<ItemView>,
    /// All settings retained, including unfamiliar fields and NULL values.
    pub settings: Vec<ProjectSetting>,
    pub native_data_required_ids: Vec<i64>,
}

impl ControllerStore {

    pub fn project_tree(&self) -> Result<ProjectTree> {
        let transaction = self.connection.unchecked_transaction()?;
        crate::store::verify_version(&transaction)?;
        let item_bytes = preflight_items(&transaction)?;
        let (setting_count, setting_bytes): (u64, u64) = transaction.query_row(
            "SELECT count(*),coalesce(sum(coalesce(length(cast(name AS blob)),0)+coalesce(length(cast(value AS blob)),0)+64),0) FROM project_settings", [], |r| Ok((r.get(0)?,r.get(1)?)),
        )?;
        if setting_count > 100_000 {
            return Err(Error::Limit {
                kind: "project settings",
                limit: 100_000,
            });
        }
        if setting_bytes.saturating_add(item_bytes) > 256 * 1024 * 1024 {
            return Err(Error::Limit {
                kind: "tree bytes",
                limit: 256 * 1024 * 1024,
            });
        }
        let items = read_items(&transaction)?;
        if items.iter().filter(|v| v.item_type == 1).count() > 1 {
            return Err(Error::Invalid("multiple project root items".into()));
        }
        let mut statement = transaction
            .prepare("SELECT name,value FROM project_settings ORDER BY id LIMIT 100001")?;
        let settings = statement
            .query_map([], |row| {
                Ok(ProjectSetting {
                    name: row.get(0)?,
                    value: row.get(1)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(statement);
        if settings.len() > 100_000 {
            return Err(Error::Limit {
                kind: "project settings",
                limit: 100_000,
            });
        }
        let bytes = settings
            .iter()
            .try_fold(0usize, |sum, value| {
                sum.checked_add(value.name.len())?
                    .checked_add(value.value.as_ref().map_or(0, String::len))
            })
            .ok_or(Error::Limit {
                kind: "tree bytes",
                limit: 256 * 1024 * 1024,
            })?;
        if bytes > 256 * 1024 * 1024 {
            return Err(Error::Limit {
                kind: "tree bytes",
                limit: 256 * 1024 * 1024,
            });
        }
        let mut by_name = BTreeMap::new();
        for setting in &settings {
            if by_name
                .insert(setting.name.as_str(), setting.value.as_deref())
                .is_some()
            {
                return Err(Error::Invalid("duplicate project-setting identity".into()));
            }
        }
        let root_data = root_itemdata(&by_name)?;
        // CSystemItem serializes its persisted string-property map in lexical
        // key order. CDeviceItem uses that same itemdata for metadata-only
        // queries; reading it does not imply a running driver instance.
        let (property_count, property_bytes): (u64, u64) = transaction.query_row(
            "SELECT count(*),coalesce(sum(coalesce(length(cast(name AS blob)),0)+coalesce(length(cast(value AS blob)),0)+64),0) FROM item_properties", [], |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if property_count > 100_000
            || property_bytes
                .saturating_add(setting_bytes)
                .saturating_add(item_bytes)
                > 256 * 1024 * 1024
        {
            return Err(Error::Invalid(
                "item property snapshot exceeds limits".into(),
            ));
        }
        let mut property_query = transaction.prepare("SELECT item_id,name,value FROM item_properties ORDER BY item_id,name COLLATE BINARY LIMIT 100001")?;
        let mut properties: BTreeMap<i64, Vec<ItemDataField>> = BTreeMap::new();
        let mut keys = BTreeSet::new();
        let mut rows = property_query.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let name: String = row.get(1)?;
            if !keys.insert((id, name.clone())) {
                return Err(Error::Invalid("duplicate item-property identity".into()));
            }
            properties.entry(id).or_default().push(ItemDataField {
                name,
                value: ItemDataValue::Text(row.get::<_, Option<String>>(2)?.unwrap_or_default()),
            });
        }
        drop(rows);
        drop(property_query);
        let mut children: BTreeMap<i64, Vec<&Item>> = BTreeMap::new();
        for item in &items {
            children.entry(item.parent_id).or_default().push(item);
        }
        for children in children.values_mut() {
            children.sort_by_key(|v| (v.position, v.id));
        }
        let root_ids = items
            .iter()
            .filter(|v| v.item_type == 1 && v.parent_id == 0)
            .map(|v| v.id)
            .collect();
        let native_data_required_ids = items
            .iter()
            .filter(|v| !(1..=4).contains(&v.item_type))
            .map(|v| v.id)
            .collect();
        let views = items
            .iter()
            .map(|item| ItemView {
                item: item.clone(),
                itemdata: if item.item_type == 1 {
                    root_data.clone()
                } else {
                    properties.remove(&item.id).unwrap_or_default()
                },
                children: children
                    .get(&item.id)
                    .map_or_else(Vec::new, |v| v.iter().map(|v| v.id).collect()),
                native_data_required: !(1..=4).contains(&item.item_type),
            })
            .collect();
        transaction.commit()?;
        Ok(ProjectTree {
            root_ids,
            items: views,
            settings,
            native_data_required_ids,
        })
    }

    pub fn item(&self, id: i64) -> Result<Option<Item>> {
        read_item(&self.connection, id)
    }
    pub fn items(&self) -> Result<Vec<Item>> {
        let transaction = self.connection.unchecked_transaction()?;
        let items = read_items(&transaction)?;
        transaction.commit()?;
        Ok(items)
    }

    /// Exact native initial-load projection, with SQLite scan order retained.
    /// Seed runtime indices once; later commits must reconcile the retained
    /// indices so that reparenting history is not lost by rereading SQL.
    pub fn items_in_native_load_order(&self) -> Result<Vec<Item>> {
        let transaction = self.connection.unchecked_transaction()?;
        let items = read_items_query(
            &transaction,
            "SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items;",
        )?;
        transaction.commit()?;
        Ok(items)
    }

    pub fn add_folder(
        &mut self,
        parent_id: i64,
        name: &str,
        kind: FolderKind,
    ) -> Result<ItemChange> {
        self.add_folder_with_properties(parent_id, name, kind, &[])
    }

    /// Commit Composer's folder presentation metadata together with its ID.
    pub fn add_folder_with_properties(
        &mut self,
        parent_id: i64,
        name: &str,
        kind: FolderKind,
        properties: &[(String, String)],
    ) -> Result<ItemChange> {
        let mut names = BTreeSet::new();
        if properties.iter().any(|(key, value)| {
            !matches!(key.as_str(), "large_image" | "small_image" | "tag")
                || !names.insert(key)
                || value.len() > 64 * 1024
                || value.contains('\0')
        }) {
            return Err(Error::Invalid("unsupported folder properties".into()));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let parent = read_item(&transaction, parent_id)?
            .ok_or_else(|| Error::Invalid("missing parent item".into()))?;
        if parent.item_type != kind.parent_type() {
            return Err(Error::Invalid(
                "unverified parent/folder combination".into(),
            ));
        }
        let current: String = transaction.query_row(
            "SELECT value FROM project_settings WHERE name='current_item_id'",
            [],
            |r| r.get(0),
        )?;
        let current: u32 = current.parse().map_err(|_| {
            Error::Invalid("current_item_id is not an unsigned 32-bit integer".into())
        })?;
        let id = i64::from(
            current
                .max(200)
                .checked_add(1)
                .ok_or_else(|| Error::Invalid("current_item_id overflow".into()))?,
        );
        let collision:bool=transaction.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE id=?1) OR EXISTS(SELECT 1 FROM variables WHERE item_id=100001 AND variable_id=?1)",[id],|r|r.get(0))?;
        if collision {
            return Err(Error::Invalid(
                "next global item identity is already used".into(),
            ));
        }
        let previous: Option<i64> = transaction.query_row(
            "SELECT max(position) FROM items WHERE parent_id=?1",
            [parent_id],
            |r| r.get(0),
        )?;
        let position = previous
            .map_or(Some(1), |v| v.checked_add(2))
            .ok_or_else(|| Error::Invalid("item position overflow".into()))?;
        transaction.execute("INSERT INTO items(id,parent_id,name,type,position,driver_file,enabled,created_datetime) VALUES(?1,?2,?3,?4,?5,'',1,strftime('%Y-%m-%dT%H:%M:%SZ','now'))",params![id,parent_id,name,kind.item_type(),position])?;
        for (key, value) in properties {
            transaction.execute(
                "INSERT INTO item_properties(item_id,name,value) VALUES(?1,?2,?3)",
                params![id, key, value],
            )?;
        }
        transaction.execute(
            "UPDATE project_settings SET value=?1 WHERE name='current_item_id'",
            [id.to_string()],
        )?;
        let after = read_item(&transaction, id)?
            .ok_or_else(|| Error::Invalid("new item disappeared".into()))?;
        transaction.commit()?;
        Ok(ItemChange {
            before: vec![],
            after: vec![after],
            descriptor_event: Some(7),
        })
    }

    pub fn rename_folder(&mut self, id: i64, name: &str) -> Result<ItemChange> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let before =
            read_item(&transaction, id)?.ok_or_else(|| Error::Invalid("missing item".into()))?;
        require_folder(&before)?;
        let changed = before.name != name;
        if changed {
            transaction.execute("UPDATE items SET name=?1 WHERE id=?2", params![name, id])?;
        }
        let after = read_item(&transaction, id)?
            .ok_or_else(|| Error::Invalid("item disappeared".into()))?;
        transaction.commit()?;
        Ok(ItemChange {
            before: vec![before],
            after: vec![after],
            descriptor_event: changed.then_some(8),
        })
    }

    pub fn move_folder(
        &mut self,
        id: i64,
        parent_id: i64,
        before_id: Option<i64>,
    ) -> Result<ItemChange> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let items = read_items(&transaction)?;
        let by_id: BTreeMap<_, _> = items.iter().map(|v| (v.id, v)).collect();
        let moving = by_id
            .get(&id)
            .ok_or_else(|| Error::Invalid("missing item".into()))?;
        require_folder(moving)?;
        let parent = by_id
            .get(&parent_id)
            .ok_or_else(|| Error::Invalid("missing parent item".into()))?;
        if parent.item_type != moving.item_type - 1 {
            return Err(Error::Invalid(
                "unverified parent/folder combination".into(),
            ));
        }
        let mut ancestor = parent_id;
        let mut seen = BTreeSet::new();
        while ancestor != 0 {
            if ancestor == id || !seen.insert(ancestor) {
                return Err(Error::Invalid(
                    "item move would create or traverse a parent cycle".into(),
                ));
            }
            let Some(node) = by_id.get(&ancestor) else {
                return Err(Error::Invalid("item ancestry has a missing parent".into()));
            };
            ancestor = node.parent_id;
        }
        let mut siblings: Vec<&Item> = items
            .iter()
            .filter(|v| v.parent_id == parent_id && v.id != id)
            .collect();
        siblings.sort_by_key(|v| (v.position, v.id));
        let index = if let Some(before) = before_id.filter(|v| *v != 0) {
            if before == id {
                return Ok(ItemChange {
                    before: vec![(**moving).clone()],
                    after: vec![(**moving).clone()],
                    descriptor_event: None,
                });
            }
            siblings
                .iter()
                .position(|v| v.id == before)
                .ok_or_else(|| Error::Invalid("before-item is not a destination sibling".into()))?
        } else {
            siblings.len()
        };
        siblings.insert(index, moving);
        let before: Vec<Item> = siblings.iter().map(|v| (*v).clone()).collect();
        for (index, sibling) in siblings.iter().enumerate() {
            let position = i64::try_from(index)
                .ok()
                .and_then(|i| i.checked_mul(2))
                .and_then(|i| i.checked_add(1))
                .ok_or_else(|| Error::Invalid("item position overflow".into()))?;
            transaction.execute(
                "UPDATE items SET parent_id=?1,position=?2 WHERE id=?3",
                params![parent_id, position, sibling.id],
            )?;
        }
        let after = siblings
            .iter()
            .map(|v| {
                read_item(&transaction, v.id)?
                    .ok_or_else(|| Error::Invalid("item disappeared".into()))
            })
            .collect::<Result<Vec<_>>>()?;
        transaction.commit()?;
        Ok(ItemChange {
            before,
            after,
            descriptor_event: Some(12),
        })
    }

    /// Removes only generic folder subtrees with no unimplemented driver nodes.
    /// Existing foreign keys protect referenced records and roll back the whole
    /// deletion. This deliberately does not invent driver teardown/cascades.
    pub fn remove_folder_tree(&mut self, id: i64) -> Result<ItemChange> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let items = read_items(&transaction)?;
        let by_id: BTreeMap<_, _> = items.iter().map(|v| (v.id, v)).collect();
        let root = by_id
            .get(&id)
            .ok_or_else(|| Error::Invalid("missing item".into()))?;
        require_folder(root)?;
        let mut children: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for item in &items {
            children.entry(item.parent_id).or_default().push(item.id);
        }
        let mut pending = vec![id];
        let mut ids = Vec::new();
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                return Err(Error::Invalid("item subtree contains a cycle".into()));
            }
            let node = by_id[&id];
            require_folder(node)?;
            ids.push(id);
            if let Some(children) = children.get(&id) {
                pending.extend(children);
            }
        }
        let before = ids.iter().map(|id| (*by_id[id]).clone()).collect();
        for id in ids.into_iter().rev() {
            transaction.execute("DELETE FROM items WHERE id=?1", [id])?;
        }
        transaction.commit()?;
        Ok(ItemChange {
            before,
            after: vec![],
            descriptor_event: Some(11),
        })
    }
}

fn require_folder(item: &Item) -> Result<()> {
    if !(2..=4).contains(&item.item_type) {
        return Err(Error::Invalid(
            "native-backed item mutations require driver lifecycle support".into(),
        ));
    }
    Ok(())
}
fn map_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        item_type: row.get(3)?,
        position: row.get(4)?,
        driver_file: row.get(5)?,
        enabled: row.get(6)?,
        created_datetime: row.get(7)?,
        modified_datetime: row.get(8)?,
    })
}
fn read_item(connection: &Connection, id: i64) -> Result<Option<Item>> {
    Ok(connection.query_row("SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items WHERE id=?1",[id],map_item).optional()?)
}
fn preflight_items(connection: &Connection) -> Result<u64> {
    let (count, bytes): (u64, u64) = connection.query_row(
        "SELECT count(*),coalesce(sum(coalesce(length(cast(name AS blob)),0)+coalesce(length(cast(driver_file AS blob)),0)+coalesce(length(cast(created_datetime AS blob)),0)+coalesce(length(cast(modified_datetime AS blob)),0)+256),0) FROM items", [], |r| Ok((r.get(0)?,r.get(1)?)),
    )?;
    if count > 100_000 {
        return Err(Error::Limit {
            kind: "tree items",
            limit: 100_000,
        });
    }
    if bytes > 256 * 1024 * 1024 {
        return Err(Error::Limit {
            kind: "tree bytes",
            limit: 256 * 1024 * 1024,
        });
    }
    Ok(bytes)
}
fn read_items(connection: &Connection) -> Result<Vec<Item>> {
    read_items_query(
        connection,
        "SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items ORDER BY id LIMIT 100001",
    )
}
fn read_items_query(connection: &Connection, sql: &str) -> Result<Vec<Item>> {
    preflight_items(connection)?;
    let mut statement = connection.prepare(sql)?;
    let items = statement
        .query_map([], map_item)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if items.len() > 100_000 {
        return Err(Error::Limit {
            kind: "tree items",
            limit: 100_000,
        });
    }
    let bytes = items
        .iter()
        .try_fold(0usize, |sum, item| {
            sum.checked_add(std::mem::size_of::<Item>())?
                .checked_add(item.name.len())?
                .checked_add(item.driver_file.as_ref().map_or(0, String::len))?
                .checked_add(item.created_datetime.as_ref().map_or(0, String::len))?
                .checked_add(item.modified_datetime.as_ref().map_or(0, String::len))
        })
        .ok_or(Error::Limit {
            kind: "tree bytes",
            limit: 256 * 1024 * 1024,
        })?;
    if bytes > 256 * 1024 * 1024 {
        return Err(Error::Limit {
            kind: "tree bytes",
            limit: 256 * 1024 * 1024,
        });
    }
    Ok(items)
}

fn root_itemdata(settings: &BTreeMap<&str, Option<&str>>) -> Result<Vec<ItemDataField>> {
    let value = |key: &str, default: &str| {
        settings
            .get(key)
            .and_then(|v| *v)
            .unwrap_or(default)
            .to_owned()
    };
    let text = |name: &str, default: &str| ItemDataField {
        name: name.into(),
        value: ItemDataValue::Text(value(name, default)),
    };
    let integer = |name: &str, default: &str| -> Result<ItemDataField> {
        let parsed = value(name, default)
            .parse()
            .map_err(|_| Error::Invalid(format!("unverified integer project setting: {name}")))?;
        Ok(ItemDataField {
            name: name.into(),
            value: ItemDataValue::Integer(parsed),
        })
    };
    let boolean = |name: &str, key: &str, default: &str| -> Result<ItemDataField> {
        let parsed = match value(key, default).as_str() {
            "0" => false,
            "1" => true,
            _ => {
                return Err(Error::Invalid(format!(
                    "unverified boolean project setting: {key}"
                )));
            }
        };
        Ok(ItemDataField {
            name: name.into(),
            value: ItemDataValue::Boolean(parsed),
        })
    };
    let mut fields = vec![text("uuid", ""), integer("project_version", "0")?];
    for name in [
        "zipcode",
        "latitude",
        "longitude",
        "timezone",
        "city_name",
        "country_code",
        "country_name",
        "cidr_rules",
    ] {
        fields.push(text(name, ""));
    }
    fields.extend([
        boolean("use_24hour_clock", "use_24hour_clock", "0")?,
        boolean("push_settings", "push_settings", "1")?,
        boolean("sslonly", "sslonly", "0")?,
        text("scale", "FAHRENHEIT"),
        text("custom_colors", ""),
        boolean("din_rail_c4_panel", "din_rail_panel", "0")?,
        boolean("din_rail_arc_fault", "din_rail_arc_fault", "0")?,
        integer("nominal_voltage", "120")?,
        integer("keycap_finish", "0")?,
        integer("text_size", "0")?,
        integer("text_alignment", "0")?,
    ]);
    for (name, default) in [
        ("backlight", "000000"),
        ("top_on", "0000ff"),
        ("top_off", "000000"),
        ("bottom_on", "000000"),
        ("bottom_off", "0000ff"),
        ("toggle_on", "0000ff"),
        ("toggle_off", "000000"),
    ] {
        fields.push(text(name, default));
    }
    fields.push(ItemDataField {
        name: "geo".into(),
        value: ItemDataValue::Object(vec![
            ItemDataField {
                name: "country_code".into(),
                value: ItemDataValue::Text(String::new()),
            },
            ItemDataField {
                name: "country_name".into(),
                value: ItemDataValue::Text(String::new()),
            },
        ]),
    });
    let fragment = value("project_info", "");
    fields.push(ItemDataField {
        name: "project_info".into(),
        value: if fragment.is_empty() {
            ItemDataValue::Object(vec![])
        } else {
            ItemDataValue::XmlFragment(fragment)
        },
    });
    Ok(fields)
}
