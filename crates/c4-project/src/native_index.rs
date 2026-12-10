//! The native project's parent-ID index, including its insertion history.
//!
//! `IGetItems` walks each parent's equal range in depth-first order. The key is
//! only the parent ID: item identity, name, and display position do not break
//! ties. Initial insertion follows the native loader's SQLite scan; subsequent
//! reparenting removes an item from its old range and appends it to the new one.

use crate::{Error, Item, Result};
use std::collections::{BTreeMap, BTreeSet};

/// The fields needed by the native parent index. Other item data remains in
/// the owning project store and does not influence this index's ordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeProjectNode {
    pub id: u32,
    pub parent_id: u32,
    /// Observed numeric item tag; only tag 7 has protocol traversal semantics.
    pub item_type: i64,
}

impl TryFrom<&Item> for NativeProjectNode {
    type Error = Error;

    fn try_from(item: &Item) -> Result<Self> {
        Ok(Self {
            id: u32::try_from(item.id)
                .map_err(|_| Error::Invalid("native item identity exceeds uint32".into()))?,
            parent_id: u32::try_from(item.parent_id)
                .map_err(|_| Error::Invalid("native parent identity exceeds uint32".into()))?,
            item_type: item.item_type,
        })
    }
}

/// A bounded in-memory model of the native project's ordered parent index.
///
/// Seed once with [`crate::NativeProjectStore::project_index`] before native
/// startup. Synchronize after each committed local item change, retaining this
/// same index between calls. Rebuilding it from SQL would lose reparenting
/// history. Failed or rolled-back transactions must not be synchronized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeProjectIndex {
    nodes: BTreeMap<u32, NativeProjectNode>,
    children: BTreeMap<u32, Vec<u32>>,
    types: BTreeMap<i64, Vec<u32>>,
}

impl NativeProjectIndex {
    pub const MAX_NODES: usize = 100_000;
    pub const MAX_PROTOCOL_IDS: usize = 65_536;

    /// Inserts nodes in the supplied native load order. Parent rows may follow
    /// their children. Parent zero denotes an external root; every nonzero
    /// parent must exist. Duplicate IDs and cycles fail explicitly.
    pub fn from_load_order(nodes: impl IntoIterator<Item = NativeProjectNode>) -> Result<Self> {
        let (ordered, nodes) = collect_nodes(nodes.into_iter().map(Ok))?;
        let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut types: BTreeMap<i64, Vec<u32>> = BTreeMap::new();
        for node in ordered {
            children.entry(node.parent_id).or_default().push(node.id);
            types.entry(node.item_type).or_default().push(node.id);
        }
        validate_parent_links(&nodes)?;
        Ok(Self {
            nodes,
            children,
            types,
        })
    }

    pub fn contains(&self, id: u32) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Retained identity/type metadata for lifecycle invalidation checks.
    pub fn node(&self, id: u32) -> Option<&NativeProjectNode> {
        self.nodes.get(&id)
    }

    /// Children in retained parent-index order, including reparenting history.
    pub fn child_ids(&self, id: u32) -> &[u32] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn place_child_before(&mut self, id: u32, before: u32) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let Some(children) = self.children.get_mut(&node.parent_id) else {
            return;
        };
        if id == before {
            return;
        }
        children.retain(|child| *child != id);
        let position = children
            .iter()
            .position(|child| *child == before)
            .unwrap_or(children.len());
        children.insert(position, id);
    }

    /// The native ordered type-index equal range. This differs from hierarchy
    /// traversal: Project slot 58 selects every type-9 item through this index.
    /// Equivalent type keys retain insertion order, including unrelated roots.
    pub fn item_ids_by_type(&self, item_type: i64) -> &[u32] {
        self.types.get(&item_type).map_or(&[], Vec::as_slice)
    }

    /// Project slot 57's zero-flags traversal, used by ISystemItem slot 8.
    /// Includes the requested root first, then every descendant in parent-index
    /// order. Protocol items are traversed, unlike [`Self::protocol_ids`].
    /// A missing root returns an empty vector, as the native index lookup does.
    pub fn subtree_ids(&self, root: u32) -> Result<Vec<u32>> {
        if !self.nodes.contains_key(&root) {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if result.len() == Self::MAX_NODES {
                return Err(Error::Limit {
                    kind: "native project subtree results",
                    limit: Self::MAX_NODES,
                });
            }
            result.push(id);
            if let Some(children) = self.children.get(&id) {
                pending.extend(children.iter().rev().copied());
            }
        }
        Ok(result)
    }

    /// Returns protocol descendants of `root` in native traversal order. The
    /// root is never returned. Tag-7 descendants are leaves, even if the source
    /// database contains children beneath them. Unrelated roots are excluded.
    pub fn protocol_ids(&self, root: u32) -> Result<Vec<u32>> {
        if !self.nodes.contains_key(&root) {
            return Err(Error::Invalid(
                "missing native project traversal root".into(),
            ));
        }
        let mut result = Vec::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            let node = self.nodes.get(&id).ok_or_else(|| {
                Error::Invalid("missing node in native project parent index".into())
            })?;
            if id != root && node.item_type == 7 {
                if result.len() == Self::MAX_PROTOCOL_IDS {
                    return Err(Error::Limit {
                        kind: "native protocol item results",
                        limit: Self::MAX_PROTOCOL_IDS,
                    });
                }
                result.push(id);
                continue;
            }
            if let Some(children) = self.children.get(&id) {
                pending.extend(children.iter().rev().copied());
            }
        }
        Ok(result)
    }

    /// Atomically reconciles a committed snapshot while preserving insertion
    /// history. Existing same-parent items retain their places, absent items
    /// are removed, and new/reparented items append in supplied snapshot order.
    /// Type changes update membership without reinsertion. Any error leaves
    /// the previous index intact.
    ///
    /// Call after each committed operation: an intermediate move or deletion
    /// cannot be inferred from a later snapshot with the same parent and ID.
    pub fn sync_snapshot(
        &mut self,
        nodes: impl IntoIterator<Item = NativeProjectNode>,
    ) -> Result<()> {
        self.sync_fallible(nodes.into_iter().map(Ok))
    }

    /// Reconciles typed store items, checking the native uint32 identity range
    /// before replacing the index. Names and positions do not affect ordering.
    pub fn sync_items(&mut self, items: &[Item]) -> Result<()> {
        self.sync_fallible(items.iter().map(NativeProjectNode::try_from))
    }

    fn sync_fallible(
        &mut self,
        nodes: impl IntoIterator<Item = Result<NativeProjectNode>>,
    ) -> Result<()> {
        let (ordered, nodes) = collect_nodes(nodes)?;
        validate_parent_links(&nodes)?;
        let mut children = BTreeMap::new();
        let mut types = BTreeMap::new();
        for (&parent, previous) in &self.children {
            let retained: Vec<u32> = previous
                .iter()
                .copied()
                .filter(|id| nodes.get(id).is_some_and(|node| node.parent_id == parent))
                .collect();
            if !retained.is_empty() {
                children.insert(parent, retained);
            }
        }
        for (&item_type, previous) in &self.types {
            let retained: Vec<u32> = previous
                .iter()
                .copied()
                .filter(|id| {
                    nodes
                        .get(id)
                        .is_some_and(|node| node.item_type == item_type)
                })
                .collect();
            if !retained.is_empty() {
                types.insert(item_type, retained);
            }
        }
        for node in ordered {
            if self
                .nodes
                .get(&node.id)
                .is_none_or(|previous| previous.parent_id != node.parent_id)
            {
                children.entry(node.parent_id).or_default().push(node.id);
            }
            if self
                .nodes
                .get(&node.id)
                .is_none_or(|previous| previous.item_type != node.item_type)
            {
                types.entry(node.item_type).or_default().push(node.id);
            }
        }
        *self = Self {
            nodes,
            children,
            types,
        };
        Ok(())
    }
}

fn collect_nodes(
    nodes: impl IntoIterator<Item = Result<NativeProjectNode>>,
) -> Result<(Vec<NativeProjectNode>, BTreeMap<u32, NativeProjectNode>)> {
    let mut ordered = Vec::new();
    let mut by_id = BTreeMap::new();
    for node in nodes {
        if ordered.len() == NativeProjectIndex::MAX_NODES {
            return Err(Error::Limit {
                kind: "native project items",
                limit: NativeProjectIndex::MAX_NODES,
            });
        }
        let node = node?;
        if by_id.insert(node.id, node).is_some() {
            return Err(Error::Invalid(
                "duplicate native project item identity".into(),
            ));
        }
        ordered.push(node);
    }
    Ok((ordered, by_id))
}

fn validate_parent_links(nodes: &BTreeMap<u32, NativeProjectNode>) -> Result<()> {
    let mut checked = BTreeSet::new();
    for &start in nodes.keys() {
        let mut path = BTreeSet::new();
        let mut id = start;
        loop {
            if checked.contains(&id) {
                break;
            }
            if !path.insert(id) {
                return Err(Error::Invalid(
                    "cycle in native project parent index".into(),
                ));
            }
            let node = nodes.get(&id).ok_or_else(|| {
                Error::Invalid("missing parent in native project parent index".into())
            })?;
            if node.parent_id == 0 {
                break;
            }
            id = node.parent_id;
        }
        checked.extend(path);
    }
    Ok(())
}
