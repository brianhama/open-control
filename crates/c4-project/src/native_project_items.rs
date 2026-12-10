//! Bounded values behind the Project slot-58 item query.

use crate::{Error, Item, NativeProjectIndex, NativeProjectStore, Result};
use rusqlite::types::ValueRef;
use serde::Serialize;
use std::collections::BTreeMap;

/// The two persisted fields consumed by Room's agent-name lookup. Names remain
/// bytes; comparison with `MultiDisplay Manager` is exact and case-sensitive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NativeProjectItemMetadata {
    pub id: u32,
    pub name: Vec<u8>,
}

/// Real project names, kept separately from hierarchy/type insertion history.
/// Replacing names never reorders the retained [`NativeProjectIndex`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeProjectItems {
    names: BTreeMap<u32, Vec<u8>>,
}

impl NativeProjectItems {
    pub const MAX_NAME_BYTES: usize = 65_536;
    pub const MAX_TOTAL_NAME_BYTES: usize = 32 << 20;

    pub fn from_metadata(
        items: impl IntoIterator<Item = NativeProjectItemMetadata>,
    ) -> Result<Self> {
        Self::from_fallible(items.into_iter().map(Ok))
    }

    fn from_fallible(
        items: impl IntoIterator<Item = Result<NativeProjectItemMetadata>>,
    ) -> Result<Self> {
        let mut names = BTreeMap::new();
        let mut bytes = 0usize;
        for item in items {
            if names.len() == NativeProjectIndex::MAX_NODES {
                return Err(Error::Limit {
                    kind: "native project item metadata",
                    limit: NativeProjectIndex::MAX_NODES,
                });
            }
            let item = item?;
            if item.name.len() > Self::MAX_NAME_BYTES {
                return Err(Error::Limit {
                    kind: "native project item name bytes",
                    limit: Self::MAX_NAME_BYTES,
                });
            }
            if item.name.contains(&0) {
                return Err(Error::Invalid(
                    "native project item name with embedded NUL is unsupported".into(),
                ));
            }
            bytes = bytes.saturating_add(item.name.len());
            if bytes > Self::MAX_TOTAL_NAME_BYTES {
                return Err(Error::Limit {
                    kind: "native project item names bytes",
                    limit: Self::MAX_TOTAL_NAME_BYTES,
                });
            }
            if names.insert(item.id, item.name).is_some() {
                return Err(Error::Invalid(
                    "duplicate native project item metadata identity".into(),
                ));
            }
        }
        Ok(Self { names })
    }

    pub fn from_items(items: &[Item]) -> Result<Self> {
        Self::from_fallible(items.iter().map(|item| {
            Ok(NativeProjectItemMetadata {
                id: u32::try_from(item.id)
                    .map_err(|_| Error::Invalid("native item identity exceeds uint32".into()))?,
                name: item.name.as_bytes().to_vec(),
            })
        }))
    }

    /// Project slot 58 selects type 9 in the native type-index equal-range
    /// order, looks up each actual loaded DriverItem and appends only exact
    /// `lua_gen` control tags. `None` means a genuinely absent DriverItem and
    /// is skipped. An unavailable/unknown loaded control tag must return Err.
    /// The control tag is never inferred from XML, library names or item names.
    pub fn lua_agent_items(
        &self,
        index: &NativeProjectIndex,
        mut loaded_control_tag: impl FnMut(u32) -> Result<Option<Vec<u8>>>,
    ) -> Result<Vec<NativeProjectItemMetadata>> {
        let mut items = Vec::new();
        for &id in index.item_ids_by_type(9) {
            let Some(tag) = loaded_control_tag(id)? else {
                continue;
            };
            if tag != b"lua_gen" {
                continue;
            }
            let name = self.names.get(&id).ok_or_else(|| {
                Error::Invalid("matching native project item has no real name metadata".into())
            })?;
            items.push(NativeProjectItemMetadata {
                id,
                name: name.clone(),
            });
        }
        Ok(items)
    }
}

impl NativeProjectStore {
    /// Reads original names without changing the native loader's projection.
    /// No ORDER BY or reduced covering-index projection is substituted. The
    /// returned values supplement, and never rebuild, the retained type index.
    pub fn project_items(&self) -> Result<NativeProjectItems> {
        let mut statement = self.database.connection.prepare(
            "SELECT id,parent_id,name,type,position,driver_file,enabled,created_datetime,modified_datetime FROM items;",
        )?;
        let mut rows = statement.query([])?;
        let mut items = Vec::new();
        let mut total_name_bytes = 0usize;
        while let Some(row) = rows.next()? {
            if items.len() == NativeProjectIndex::MAX_NODES {
                return Err(Error::Limit {
                    kind: "native project item metadata",
                    limit: NativeProjectIndex::MAX_NODES,
                });
            }
            let id = u32::try_from(row.get::<_, i64>(0)?)
                .map_err(|_| Error::Invalid("native item identity exceeds uint32".into()))?;
            let name = match row.get_ref(2)? {
                ValueRef::Text(name) => name,
                _ => return Err(Error::Invalid("native item name is not text".into())),
            };
            if name.len() > NativeProjectItems::MAX_NAME_BYTES {
                return Err(Error::Limit {
                    kind: "native project item name bytes",
                    limit: NativeProjectItems::MAX_NAME_BYTES,
                });
            }
            total_name_bytes = total_name_bytes.saturating_add(name.len());
            if total_name_bytes > NativeProjectItems::MAX_TOTAL_NAME_BYTES {
                return Err(Error::Limit {
                    kind: "native project item names bytes",
                    limit: NativeProjectItems::MAX_TOTAL_NAME_BYTES,
                });
            }
            items.push(NativeProjectItemMetadata {
                id,
                name: name.to_vec(),
            });
        }
        NativeProjectItems::from_metadata(items)
    }
}
