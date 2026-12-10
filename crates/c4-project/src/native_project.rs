//! Read-only native project getters, using SQLite's actual text/int conversion.
use crate::{Database, Error, Limits, NativeProjectIndex, NativeProjectNode, Project, Result};
use rusqlite::{OptionalExtension, types::ValueRef};
use std::path::Path;

pub struct NativeProjectStore {
    pub(crate) database: Database,
}
impl NativeProjectStore {
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        let database = Database::open_read_only(path)?;
        Project::from_snapshot(database.snapshot(Limits::default())?)?;
        Ok(Self { database })
    }
    pub fn item_exists(&self, id: u32) -> Result<bool> {
        Ok(self.database.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE id=?1)",
            [i64::from(id)],
            |row| row.get(0),
        )?)
    }
    /// Captures a fresh native parent index using the exact native initial-load
    /// projection and SQLite scan order. There is deliberately no `ORDER BY`:
    /// even reducing the projection can select a different covering-index scan.
    /// Keep this index alive and synchronize committed local item changes;
    /// repeated fresh loads cannot recover runtime reinsertion history.
    /// Current boundary: the `loadSystemItems` loop skips persisted
    /// ID100001, but its separate initialization path is not established here.
    /// This view retains that row rather than infer that the complete native
    /// project omits it; traversal of ordinary parent ranges is modeled.
    pub fn project_index(&self) -> Result<NativeProjectIndex> {
        let mut statement = self
            .database
            .connection
            .prepare("SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items;")?;
        let mut nodes = Vec::new();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if nodes.len() == NativeProjectIndex::MAX_NODES {
                return Err(Error::Limit {
                    kind: "native project items",
                    limit: NativeProjectIndex::MAX_NODES,
                });
            }
            let id = u32::try_from(row.get::<_, i64>(0)?)
                .map_err(|_| Error::Invalid("native item identity exceeds uint32".into()))?;
            let parent = u32::try_from(row.get::<_, i64>(1)?)
                .map_err(|_| Error::Invalid("native parent identity exceeds uint32".into()))?;
            nodes.push(NativeProjectNode {
                id,
                parent_id: parent,
                item_type: row.get(3)?,
            });
        }
        NativeProjectIndex::from_load_order(nodes)
    }
    /// Fresh-load convenience query. Runtime native callbacks must query their
    /// retained [`NativeProjectIndex`] instead to preserve reinsertion history.
    pub fn protocol_item_ids(&self) -> Result<Vec<u32>> {
        self.project_index()?.protocol_ids(1)
    }
    fn setting(&self, name: &str) -> Result<(i32, Option<Vec<u8>>)> {
        let tx = self.database.connection.unchecked_transaction()?;
        let (count,bytes,integer):(u64,Option<u64>,Option<i64>)=tx.query_row("SELECT count(*),length(cast(cast(value AS TEXT) AS BLOB)),cast(value AS INTEGER) FROM project_settings WHERE name=?1 COLLATE BINARY",[name],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if count > 1 {
            return Err(Error::Invalid("ambiguous native project setting".into()));
        }
        if bytes.is_some_and(|bytes| bytes > 65536) {
            return Err(Error::Limit {
                kind: "native project setting bytes",
                limit: 65536,
            });
        }
        let text = if count == 0 {
            None
        } else {
            tx.query_row(
                "SELECT cast(value AS TEXT) FROM project_settings WHERE name=?1 COLLATE BINARY",
                [name],
                |row| match row.get_ref(0)? {
                    ValueRef::Null => Ok(None),
                    ValueRef::Text(value) => Ok(Some(
                        value[..value
                            .iter()
                            .position(|byte| *byte == 0)
                            .unwrap_or(value.len())]
                            .to_vec(),
                    )),
                    _ => Err(rusqlite::Error::InvalidQuery),
                },
            )
            .optional()?
            .flatten()
        };
        tx.commit()?;
        // sqlite3_column_int returns the low32 bits of SQLite's integer result.
        Ok((integer.unwrap_or(0) as i32, text))
    }
    pub fn din_rail_arc_fault(&self) -> Result<bool> {
        Ok(self.setting("din_rail_arc_fault")?.0 != 0)
    }
    pub fn keycap_finish(&self) -> Result<i32> {
        Ok(self.setting("keycap_finish")?.0)
    }
    pub fn keypad_color(&self, index: u32) -> Result<Vec<u8>> {
        let (name, default) = match index {
            0 => ("top_on", b"0000ff"),
            1 => ("top_off", b"000000"),
            2 => ("bottom_on", b"000000"),
            3 => ("bottom_off", b"0000ff"),
            4 => ("toggle_on", b"0000ff"),
            5 => ("toggle_off", b"000000"),
            _ => return Ok(Vec::new()),
        };
        Ok(self
            .setting(name)?
            .1
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| default.to_vec()))
    }
}
