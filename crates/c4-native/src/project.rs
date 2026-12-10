//! Bounded host values for the Project/ISystemItem native methods.
//! Native object construction and Boost shared ownership stay in the worker.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_PROJECT_ITEMS: usize = 65_536;
pub const MAX_PROJECT_ITEM_NAME_BYTES: usize = 65_536;
pub const MAX_PROJECT_SUBTREE_IDS: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeProjectItem {
    pub id: u32,

    pub name: Vec<u8>,
}

/// Count, then identity/name-length/name bytes, all integers big endian. The
/// service envelope's outcome byte is excluded from `max_bytes`.
pub(crate) fn encode_items(
    items: Vec<NativeProjectItem>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if items.len() > MAX_PROJECT_ITEMS {
        return Err("native project item result limit exceeded".into());
    }
    let mut size = 4usize;
    let mut identities = BTreeSet::new();
    for item in &items {
        if item.name.len() > MAX_PROJECT_ITEM_NAME_BYTES {
            return Err("native project item name limit exceeded".into());
        }
        if item.name.contains(&0) {
            return Err("native project item NUL-bearing name is unsupported".into());
        }
        if !identities.insert(item.id) {
            return Err("duplicate native project item identity".into());
        }
        size = size
            .checked_add(8)
            .and_then(|n| n.checked_add(item.name.len()))
            .filter(|&n| n <= max_bytes)
            .ok_or("native project item frame limit exceeded")?;
    }
    if size > max_bytes {
        return Err("native project item frame limit exceeded".into());
    }
    let mut result = Vec::with_capacity(size);
    result.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for item in items {
        result.extend_from_slice(&item.id.to_be_bytes());
        result.extend_from_slice(&(item.name.len() as u32).to_be_bytes());
        result.extend_from_slice(&item.name);
    }
    Ok(result)
}

pub(crate) fn encode_subtree(
    root: u32,
    ids: Vec<u32>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if ids.len() > MAX_PROJECT_SUBTREE_IDS || ids.len() > max_bytes / 4 {
        return Err("native project subtree result limit exceeded".into());
    }
    if ids.first().is_some_and(|&id| id != root) {
        return Err("native project subtree must begin with its real root".into());
    }
    let mut identities = BTreeSet::new();
    if ids.iter().any(|&id| !identities.insert(id)) {
        return Err("duplicate native project subtree identity".into());
    }
    Ok(ids.into_iter().flat_map(u32::to_be_bytes).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_wire_retains_order_and_raw_name_bytes_and_checks_exact_frame_size() {
        let items = vec![
            NativeProjectItem {
                id: u32::MAX,
                name: vec![0xff, 0x80],
            },
            NativeProjectItem {
                id: 7,
                name: Vec::new(),
            },
        ];
        let encoded = encode_items(items.clone(), 22).unwrap();
        assert_eq!(
            encoded,
            [
                0, 0, 0, 2, 255, 255, 255, 255, 0, 0, 0, 2, 255, 128, 0, 0, 0, 7, 0, 0, 0, 0
            ]
        );
        assert!(encode_items(items, 21).is_err());
        assert_eq!(encode_items(Vec::new(), 4).unwrap(), [0, 0, 0, 0]);
        assert!(encode_items(Vec::new(), 3).is_err());
    }

    #[test]
    fn ambiguous_or_unadmitted_item_metadata_cannot_cross_native_boundary() {
        let item = NativeProjectItem {
            id: 5,
            name: b"real name".to_vec(),
        };
        assert!(encode_items(vec![item.clone(), item], 100).is_err());
        assert!(
            encode_items(
                vec![NativeProjectItem {
                    id: 1,
                    name: b"A\0B".to_vec()
                }],
                100
            )
            .is_err()
        );
        assert!(
            encode_items(
                vec![NativeProjectItem {
                    id: 1,
                    name: vec![1; MAX_PROJECT_ITEM_NAME_BYTES + 1]
                }],
                crate::MAX_PAYLOAD
            )
            .is_err()
        );
    }

    #[test]
    fn subtree_wire_requires_root_first_unique_ids_and_preserves_order() {
        assert_eq!(
            encode_subtree(9, vec![9, 3, u32::MAX], 12).unwrap(),
            [0, 0, 0, 9, 0, 0, 0, 3, 255, 255, 255, 255]
        );
        assert!(encode_subtree(9, vec![9, 3], 7).is_err());
        assert!(encode_subtree(9, vec![3, 9], 8).is_err());
        assert!(encode_subtree(9, vec![9, 9], 8).is_err());
        assert!(encode_subtree(9, Vec::new(), 0).unwrap().is_empty());
    }
}
