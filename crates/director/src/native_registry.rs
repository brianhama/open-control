//! Real controller-side native identities and descriptor definitions.
//! These are runtime records, distinct from persisted connection relations.
#[cfg(test)]
use c4_native::NativeVariableDefinition;
use c4_native::bindings::{AutomaticBindingPolicy, BindingRegistryLimits, NativeBindingRegistry};
use c4_native::{NativeBindingClass, NativeBindingDefinition, NativeDriverReference};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
const MAX_BINDINGS: usize = 100_000;
const MAX_BINDING_BYTES: usize = 32 << 20;
const MAX_RECEIPTS: usize = 4096;
const MAX_RECEIPT_BYTES: usize = 8 << 20;
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);
pub struct NativeRegistry {
    project_loading: bool,
    project_items: BTreeSet<u32>,
    project_index: Option<c4_project::NativeProjectIndex>,
    project_metadata: Option<c4_project::NativeProjectItems>,
    project_ids_snapshot_valid: bool,
    project_service_snapshot_valid: bool,
    protocol_items: Option<Vec<u32>>,
    lua_instances: BTreeSet<u32>,
    control_tags: BTreeMap<u32, Vec<u8>>,
    owners: BTreeMap<u32, u64>,
    tracked: BTreeSet<u32>,
    bindings: NativeBindingRegistry,
    variables: crate::native_variables::NativeVariables,
    receipts: Vec<BindingReceipt>,
    receipt_bytes: usize,
}
impl Default for NativeRegistry {
    fn default() -> Self {
        Self {
            project_loading: false,
            project_items: BTreeSet::new(),
            project_index: None,
            project_metadata: None,
            project_ids_snapshot_valid: true,
            project_service_snapshot_valid: true,
            protocol_items: Some(Vec::new()),
            lua_instances: BTreeSet::new(),
            control_tags: BTreeMap::new(),
            variables: crate::native_variables::NativeVariables::default(),
            owners: BTreeMap::new(),
            tracked: BTreeSet::new(),
            bindings: NativeBindingRegistry::with_automatic_policy(
                BindingRegistryLimits {
                    max_bindings: MAX_BINDINGS,
                    max_classes: MAX_BINDINGS,
                    max_classes_per_binding: MAX_BINDINGS,
                    max_metadata_bytes: MAX_BINDING_BYTES,
                },
                AutomaticBindingPolicy::RecordEmptyKey,
            ),
            receipts: Vec::new(),
            receipt_bytes: 0,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingReceipt {
    pub device_id: u32,
    pub binding_id: u32,
    pub previous_name: Option<Vec<u8>>,
    pub name: Vec<u8>,
}
pub type SharedRegistry = Arc<Mutex<NativeRegistry>>;
pub fn registry() -> SharedRegistry {
    Arc::new(Mutex::new(NativeRegistry::default()))
}
pub fn set_project_loading(registry: &SharedRegistry, loading: bool) -> Result<(), String> {
    registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?
        .project_loading = loading;
    Ok(())
}
pub fn set_project_items(
    registry: &SharedRegistry,
    items: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    let mut set = BTreeSet::new();
    for id in items {
        set.insert(id);
        if set.len() > 1_000_000 {
            return Err("native project item capacity reached".into());
        }
    }
    let mut registry = registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?;
    registry.protocol_items = if set.is_empty() {
        Some(Vec::new())
    } else {
        None
    };
    registry.project_index = None;
    registry.project_metadata = None;
    registry.project_ids_snapshot_valid = true;
    registry.project_service_snapshot_valid = true;
    registry.project_items = set;
    Ok(())
}
/// Installs the canonical initial-load index before native workers start.
pub fn set_project_index(
    registry: &SharedRegistry,
    index: c4_project::NativeProjectIndex,
) -> Result<(), String> {
    registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?
        .project_index = Some(index);
    Ok(())
}
/// Startup installs names before constructing workers. Runtime mutations use
/// the atomic combined reconciliation below instead of this startup helper.
pub fn set_project_metadata(
    registry: &SharedRegistry,
    metadata: c4_project::NativeProjectItems,
) -> Result<(), String> {
    registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?
        .project_metadata = Some(metadata);
    Ok(())
}
/// Host-profile fallback for standalone workers. An existing canonical index
/// wins, so subsequent hosts cannot replace its committed insertion history.
pub fn seed_project_index_if_absent(
    registry: &SharedRegistry,
    source: &c4_project::NativeProjectStore,
) -> Result<(), String> {
    let mut registry = registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?;
    if registry.project_index.is_none() {
        let index = source
            .project_index()
            .map_err(|_| "Native project parent-index initialization failed")?;
        let metadata = source
            .project_items()
            .map_err(|_| "Native project item metadata initialization failed")?;
        registry.project_index = Some(index);
        registry.project_metadata = Some(metadata);
        registry.project_ids_snapshot_valid = true;
        registry.project_service_snapshot_valid = true;
    }
    Ok(())
}

pub fn sync_project_items(
    registry: &SharedRegistry,
    items: &[c4_project::Item],
) -> Result<(), String> {
    let mut registry = registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?;
    // The controller has already committed this snapshot. If admitting any
    // part fails, the retained values are history, not current query answers.
    // In particular metadata rejection must also invalidate ID-only queries.
    let result = reconcile_project_items(&mut registry, items);
    if result.is_err() {
        registry.project_ids_snapshot_valid = false;
        registry.project_service_snapshot_valid = false;
    }
    result
}
fn reconcile_project_items(
    registry: &mut NativeRegistry,
    items: &[c4_project::Item],
) -> Result<(), String> {
    let metadata = c4_project::NativeProjectItems::from_items(items)
        .map_err(|_| "Native project item metadata synchronization failed")?;
    let mut membership = BTreeSet::new();
    for item in items {
        membership
            .insert(u32::try_from(item.id).map_err(|_| "native item identity exceeds uint32")?);
        if membership.len() > 1_000_000 {
            return Err("native project item capacity reached".into());
        }
    }
    if let Some(index) = &mut registry.project_index {
        let previous = index.clone();
        index
            .sync_items(items)
            .map_err(|_| "Native project parent-index synchronization failed")?;
        if *index != previous || registry.project_metadata.as_ref() != Some(&metadata) {
            // The native ProjectItem shared-owner cache has no deletion/name/
            // identity-generation notification yet. Never expose a stale object
            // as the new item's identity after a committed change.
            registry.project_service_snapshot_valid = false;
        }
    } else {
        // Generic controller stores expose item-ID order, which is insufficient
        // to initialize the native parent index. Keep classifications unknown
        // until a real native initial scan is available.
        registry.protocol_items = if membership.is_empty() {
            Some(Vec::new())
        } else {
            None
        };
    }
    registry.project_items = membership;
    registry.project_metadata = Some(metadata);
    registry.project_ids_snapshot_valid = true;
    Ok(())
}
pub fn set_protocol_fixture(registry: &SharedRegistry, ids: Vec<u32>) -> Result<(), String> {
    registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?
        .protocol_items = Some(ids);
    Ok(())
}
pub fn register_lua_instance(registry: &SharedRegistry, id: u32) -> Result<(), String> {
    registry
        .lock()
        .map_err(|_| "native registry lock poisoned")?
        .lua_instances
        .insert(id);
    Ok(())
}
#[derive(Clone)]
pub struct NativeContext {
    registry: SharedRegistry,
    owner: u64,
}
impl NativeContext {
    pub fn new(registry: SharedRegistry) -> Result<Self, String> {
        let owner = NEXT_OWNER
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| "native owner identifier exhausted")?;
        Ok(Self { registry, owner })
    }
    pub fn track(&self, id: u32) -> Result<NativeDriverReference, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        match registry.owners.get(&id).copied() {
            None => Ok(NativeDriverReference::Missing),
            Some(owner) if owner == self.owner => {
                registry.tracked.insert(id);
                Ok(NativeDriverReference::CurrentDriver)
            }
            Some(_) => Err(
                "Cross-worker native object references require a shared multi-instance host".into(),
            ),
        }
    }
    pub fn register(&self, id: u32) -> Result<NativeRegistration, String> {
        if id == 0 {
            return Err("native driver identity must be nonzero".into());
        }
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        if registry.owners.contains_key(&id) {
            return Err("native driver identity is already registered".into());
        }
        registry.owners.insert(id, self.owner);
        Ok(NativeRegistration {
            registry: self.registry.clone(),
            owner: self.owner,
            id,
        })
    }
    pub fn binding(&self, definition: NativeBindingDefinition) -> Result<i32, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        registry.check_owner(definition.device_id, self.owner)?;
        registry.binding(definition)
    }
    pub fn project_loading(&self) -> Result<bool, String> {
        Ok(self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?
            .project_loading)
    }
    pub fn project_item_exists(&self, id: u32) -> Result<bool, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        registry.check_project_ids_snapshot()?;
        Ok(registry.project_index.as_ref().map_or_else(
            || registry.project_items.contains(&id),
            |index| index.contains(id),
        ))
    }
    pub fn native_driver_ids(&self) -> Result<Vec<u32>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        if !registry.lua_instances.is_empty() {
            return Err(
                "Native QueryInterface bridges for Lua driver items are unavailable".into(),
            );
        }
        Ok(registry.owners.keys().copied().collect())
    }
    pub fn lua_agent_items(&self) -> Result<Vec<c4_native::NativeProjectItem>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        if !registry.project_service_snapshot_valid {
            return Err("Native ProjectItem lifecycle synchronization is unavailable after a project change; reload native owners".into());
        }
        let index = registry
            .project_index
            .as_ref()
            .ok_or("Native project type index is unavailable")?;
        let metadata = registry
            .project_metadata
            .as_ref()
            .ok_or("Native project item names are unavailable")?;
        let items = metadata
            .lua_agent_items(index, |id| {
                if !registry.owners.contains_key(&id) && !registry.lua_instances.contains(&id) {
                    return Ok(None);
                }
                registry
                    .control_tags
                    .get(&id)
                    .cloned()
                    .map(Some)
                    .ok_or_else(|| {
                        c4_project::Error::Invalid(
                            "A present native agent has no verified control tag".into(),
                        )
                    })
            })
            .map_err(|error| error.to_string())?;
        Ok(items
            .into_iter()
            .map(|item| c4_native::NativeProjectItem {
                id: item.id,
                name: item.name,
            })
            .collect())
    }
    pub fn project_item_subtree_ids(&self, id: u32) -> Result<Vec<u32>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        if !registry.project_service_snapshot_valid {
            return Err("Native ProjectItem lifecycle synchronization is unavailable after a project change; reload native owners".into());
        }
        registry
            .project_index
            .as_ref()
            .ok_or("Native project parent index is unavailable")?
            .subtree_ids(id)
            .map_err(|error| error.to_string())
    }
    pub fn items_by_control_tag(
        &self,
        tag: &[u8],
        protocols: Option<Vec<u32>>,
    ) -> Result<Vec<u32>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        registry.check_project_ids_snapshot()?;
        let ordered = registry.project_index.is_some();
        let ids = if let Some(index) = &registry.project_index {
            index
                .protocol_ids(1)
                .map_err(|_| "Native protocol item traversal failed")?
        } else {
            protocols
                .or_else(|| registry.protocol_items.clone())
                .ok_or("Native protocol item classifications are unavailable")?
        };
        let mut result = Vec::new();
        for id in &ids {
            if tag.is_empty() {
                result.push(*id);
                continue;
            }
            if !registry.owners.contains_key(id) && !registry.lua_instances.contains(id) {
                continue;
            }
            let actual = registry
                .control_tags
                .get(id)
                .ok_or("A present native protocol item has no verified control tag")?;
            if actual.eq_ignore_ascii_case(tag) {
                result.push(*id)
            }
        }
        if !ordered && result.len() > 1 {
            return Err("Native protocol parent-index insertion order is unavailable".into());
        }
        Ok(result)
    }
    pub fn variable(&self, definition: c4_native::NativeVariableDefinition) -> Result<i32, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        registry.check_owner(definition.device_id, self.owner)?;
        registry.variables.register(definition)
    }
    pub fn binding_class(&self, definition: NativeBindingClass) -> Result<i32, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| "native registry lock poisoned")?;
        registry.check_owner(definition.device_id, self.owner)?;
        registry.binding_class(definition)
    }
}
pub struct NativeRegistration {
    registry: SharedRegistry,
    owner: u64,
    id: u32,
}
impl Drop for NativeRegistration {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.registry.lock()
            && registry.owners.get(&self.id) == Some(&self.owner)
        {
            registry.owners.remove(&self.id);
            registry.control_tags.remove(&self.id);
            registry.tracked.remove(&self.id);
            registry.bindings.remove_device(self.id);
            registry.variables.remove_device(self.id);
            registry
                .receipts
                .retain(|receipt| receipt.device_id != self.id);
            registry.receipt_bytes = registry.receipts.iter().map(receipt_bytes).sum();
        }
    }
}
fn receipt_bytes(receipt: &BindingReceipt) -> usize {
    std::mem::size_of::<BindingReceipt>()
        .saturating_add(receipt.name.len())
        .saturating_add(receipt.previous_name.as_ref().map_or(0, Vec::len))
}
impl NativeRegistry {
    fn check_project_ids_snapshot(&self) -> Result<(), String> {
        if !self.project_ids_snapshot_valid {
            return Err("Native project snapshot synchronization failed after a committed project change; current item identities are unavailable".into());
        }
        Ok(())
    }
    fn check_owner(&self, device_id: u32, owner: u64) -> Result<(), String> {
        match self.owners.get(&device_id) {
            Some(current) if *current == owner => Ok(()),
            Some(_) => Err("native device identity belongs to another worker".into()),
            None => Err("native device identity is not registered".into()),
        }
    }
    fn binding_class(&mut self, definition: NativeBindingClass) -> Result<i32, String> {
        self.bindings
            .add_binding_class(definition)
            .map_err(|error| error.to_string())
    }
    fn binding(&mut self, definition: NativeBindingDefinition) -> Result<i32, String> {
        if definition.name.is_empty() {
            return Ok(-1);
        }
        let key = (definition.device_id, definition.binding_id);
        let previous_name = self
            .bindings
            .get(key.0, key.1)
            .map(|old| old.definition.name.clone());
        let receipt = BindingReceipt {
            device_id: key.0,
            binding_id: key.1,
            previous_name,
            name: definition.name.clone(),
        };
        let receipt_bytes = receipt_bytes(&receipt);
        if self.receipts.len() >= MAX_RECEIPTS
            || receipt_bytes > MAX_RECEIPT_BYTES.saturating_sub(self.receipt_bytes)
        {
            return Err("native binding observation capacity reached".into());
        }
        let status = self
            .bindings
            .register_binding(definition)
            .map_err(|error| error.to_string())?;
        self.receipts.push(receipt);
        self.receipt_bytes += receipt_bytes;
        Ok(status)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn project_node(id: u32, parent_id: u32, item_type: i64) -> c4_project::NativeProjectNode {
        c4_project::NativeProjectNode {
            id,
            parent_id,
            item_type,
        }
    }
    fn project_item(id: i64, parent_id: i64, item_type: i64) -> c4_project::Item {
        c4_project::Item {
            id,
            parent_id,
            item_type,
            name: format!("Synthetic {id}"),
            position: id,
            driver_file: None,
            enabled: Some(1),
            created_datetime: None,
            modified_datetime: None,
        }
    }
    #[test]
    fn project_service_uses_verified_loaded_tags_and_refuses_stale_item_owners_after_changes() {
        let shared = registry();
        let mut items = vec![
            project_item(1, 0, 1),
            project_item(9, 1, 9),
            project_item(3, 1, 9),
            project_item(7, 1, 7),
        ];
        set_project_index(
            &shared,
            c4_project::NativeProjectIndex::from_load_order(
                items
                    .iter()
                    .map(|item| c4_project::NativeProjectNode::try_from(item).unwrap()),
            )
            .unwrap(),
        )
        .unwrap();
        set_project_metadata(
            &shared,
            c4_project::NativeProjectItems::from_items(&items).unwrap(),
        )
        .unwrap();
        let context = NativeContext::new(shared.clone()).unwrap();
        assert!(context.lua_agent_items().unwrap().is_empty()); // No loaded driver items.
        let first = context.register(9).unwrap();
        let _second = context.register(3).unwrap();
        assert!(
            context
                .lua_agent_items()
                .unwrap_err()
                .contains("no verified control tag")
        );
        {
            let mut registry = shared.lock().unwrap();
            registry.control_tags.insert(9, b"lua_gen".to_vec());
            registry.control_tags.insert(3, b"Lua_Gen".to_vec());
        }
        assert_eq!(
            context
                .lua_agent_items()
                .unwrap()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            [9]
        );
        shared
            .lock()
            .unwrap()
            .control_tags
            .insert(3, b"lua_gen".to_vec());
        assert_eq!(
            context
                .lua_agent_items()
                .unwrap()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            [9, 3]
        );
        assert_eq!(context.project_item_subtree_ids(1).unwrap(), [1, 9, 3, 7]);
        items[1].position = 500;
        sync_project_items(&shared, &items).unwrap();
        assert_eq!(context.lua_agent_items().unwrap().len(), 2); // Display position does not alter either index.
        items[1].name = "Changed synthetic name".into();
        sync_project_items(&shared, &items).unwrap();
        assert!(
            context
                .lua_agent_items()
                .unwrap_err()
                .contains("lifecycle synchronization")
        );
        assert!(
            context
                .project_item_subtree_ids(1)
                .unwrap_err()
                .contains("lifecycle synchronization")
        );
        // The separate IGetItems ID query continues using its reconciled index.
        assert_eq!(context.items_by_control_tag(b"", None).unwrap(), [7]);
        items[1].name = "Synthetic 9".into();
        sync_project_items(&shared, &items).unwrap();
        assert!(context.lua_agent_items().is_err()); // Reverting SQL cannot revive old native owners.
        drop(first);
        assert!(!shared.lock().unwrap().control_tags.contains_key(&9));
    }
    #[test]
    fn fixture_membership_never_infers_protocol_classification_or_insertion_order() {
        let shared = registry();
        let context = NativeContext::new(shared.clone()).unwrap();
        set_project_items(&shared, [9, 3]).unwrap();
        let _present = context.register(9).unwrap();
        assert!(context.project_item_exists(9).unwrap());
        assert!(
            context
                .items_by_control_tag(b"", None)
                .unwrap_err()
                .contains("classifications")
        );
        set_protocol_fixture(&shared, vec![9]).unwrap();
        assert_eq!(context.items_by_control_tag(b"", None).unwrap(), [9]);
        assert!(
            context
                .items_by_control_tag(b"CONTROL", None)
                .unwrap_err()
                .contains("no verified control tag")
        );
        shared
            .lock()
            .unwrap()
            .control_tags
            .insert(9, b"Control".to_vec());
        assert_eq!(context.items_by_control_tag(b"CONTROL", None).unwrap(), [9]);
        set_protocol_fixture(&shared, vec![9, 3]).unwrap();
        assert!(
            context
                .items_by_control_tag(b"", None)
                .unwrap_err()
                .contains("insertion order")
        );

        // Servers without native workers still track committed membership, but
        // generic SQL item order never becomes a fabricated native index.
        sync_project_items(&shared, &[project_item(1, 0, 1), project_item(7, 1, 7)]).unwrap();
        assert!(!context.project_item_exists(9).unwrap());
        assert!(context.project_item_exists(7).unwrap());
        assert!(
            context
                .items_by_control_tag(b"", None)
                .unwrap_err()
                .contains("classifications")
        );
        assert!(shared.lock().unwrap().project_index.is_none());
    }
    #[test]
    fn real_project_index_supplies_multiple_protocol_order_and_verified_tag_filtering() {
        let shared = registry();
        set_project_index(
            &shared,
            c4_project::NativeProjectIndex::from_load_order([
                project_node(1, 0, 1),
                project_node(80, 1, 4),
                project_node(9, 80, 7),
                project_node(3, 80, 7),
                project_node(7, 1, 7),
                project_node(2, 9, 7),
            ])
            .unwrap(),
        )
        .unwrap();
        let context = NativeContext::new(shared.clone()).unwrap();
        assert_eq!(context.items_by_control_tag(b"", None).unwrap(), [9, 3, 7]);
        // An explicit diagnostic vector cannot override the real parent index.
        assert_eq!(
            context.items_by_control_tag(b"", Some(vec![3, 9])).unwrap(),
            [9, 3, 7]
        );
        let _native = context.register(9).unwrap();
        register_lua_instance(&shared, 3).unwrap();
        assert!(
            context
                .items_by_control_tag(b"Room", None)
                .unwrap_err()
                .contains("no verified control tag")
        );
        {
            let mut registry = shared.lock().unwrap();
            registry.control_tags.insert(9, b"Room".to_vec());
            registry.control_tags.insert(3, b"ROOM".to_vec());
        }
        assert_eq!(context.items_by_control_tag(b"room", None).unwrap(), [9, 3]);
        assert!(
            context
                .items_by_control_tag(b"other", None)
                .unwrap()
                .is_empty()
        );
        assert!(context.project_item_exists(2).unwrap());
    }
    #[test]
    fn shared_index_retains_committed_move_history_and_atomic_failure_across_contexts() {
        let shared = registry();
        set_project_index(
            &shared,
            c4_project::NativeProjectIndex::from_load_order([
                project_node(1, 0, 1),
                project_node(80, 1, 4),
                project_node(30, 1, 4),
                project_node(9, 80, 7),
                project_node(3, 80, 7),
                project_node(7, 30, 7),
            ])
            .unwrap(),
        )
        .unwrap();
        let first = NativeContext::new(shared.clone()).unwrap();
        let second = NativeContext::new(shared.clone()).unwrap();
        let mut items = vec![
            project_item(1, 0, 1),
            project_item(3, 80, 7),
            project_item(7, 30, 7),
            project_item(9, 30, 7),
            project_item(30, 1, 4),
            project_item(80, 1, 4),
        ];
        sync_project_items(&shared, &items).unwrap();
        assert_eq!(first.items_by_control_tag(b"", None).unwrap(), [3, 7, 9]);
        items
            .iter_mut()
            .find(|item| item.id == 9)
            .unwrap()
            .parent_id = 80;
        sync_project_items(&shared, &items).unwrap();
        assert_eq!(second.items_by_control_tag(b"", None).unwrap(), [3, 9, 7]);
        items
            .iter_mut()
            .find(|item| item.id == 9)
            .unwrap()
            .parent_id = 200;
        assert!(sync_project_items(&shared, &items).is_err());
        assert!(first.items_by_control_tag(b"", None).is_err());
        assert!(second.project_item_exists(9).is_err());
        items.retain(|item| item.id != 9);
        sync_project_items(&shared, &items).unwrap();
        assert_eq!(first.items_by_control_tag(b"", None).unwrap(), [3, 7]);
        assert!(!second.project_item_exists(9).unwrap());
    }
    #[test]
    fn rejected_committed_metadata_blocks_old_id_answers_until_valid_reconciliation() {
        let shared = registry();
        let original = vec![
            project_item(1, 0, 1),
            project_item(80, 1, 4),
            project_item(9, 80, 7),
            project_item(3, 80, 7),
        ];
        set_project_index(
            &shared,
            c4_project::NativeProjectIndex::from_load_order(
                original
                    .iter()
                    .map(|item| c4_project::NativeProjectNode::try_from(item).unwrap()),
            )
            .unwrap(),
        )
        .unwrap();
        set_project_metadata(
            &shared,
            c4_project::NativeProjectItems::from_items(&original).unwrap(),
        )
        .unwrap();
        let context = NativeContext::new(shared.clone()).unwrap();
        assert_eq!(context.items_by_control_tag(b"", None).unwrap(), [9, 3]);
        assert!(context.project_item_subtree_ids(1).is_ok());
        let previous = shared.lock().unwrap().project_index.clone();

        // A committed AddItem snapshot can contain a name the native value
        // layer cannot admit. The new ID must not appear missing while old
        // native shared objects are still presented as current.
        let mut committed = original.clone();
        let mut added = project_item(100, 1, 4);
        added.name = "x".repeat(65_537);
        committed.push(added);
        assert!(sync_project_items(&shared, &committed).is_err());
        assert!(context.project_item_exists(100).is_err());
        assert!(context.project_item_exists(9).is_err());
        assert!(context.items_by_control_tag(b"", None).is_err());
        assert!(context.items_by_control_tag(b"", Some(vec![9])).is_err());
        assert!(context.project_item_subtree_ids(1).is_err());
        assert!(context.lua_agent_items().is_err());
        assert_eq!(shared.lock().unwrap().project_index, previous);

        // A valid snapshot restores ID answers without rebuilding its native
        // insertion history from the supplied ID-sorted controller snapshot.
        committed.last_mut().unwrap().name = "Admitted folder".into();
        committed.sort_by_key(|item| item.id);
        sync_project_items(&shared, &committed).unwrap();
        assert!(context.project_item_exists(100).unwrap());
        assert_eq!(context.items_by_control_tag(b"", None).unwrap(), [9, 3]);
        // A valid resynchronization cannot revive stale shared ProjectItems.
        assert!(context.project_item_subtree_ids(1).is_err());
        assert!(context.lua_agent_items().is_err());
    }
    #[test]
    fn rejected_committed_identity_blocks_queries_then_recovers_without_loaded_drivers() {
        let shared = registry();
        let context = NativeContext::new(shared.clone()).unwrap();
        sync_project_items(&shared, &[project_item(1, 0, 1)]).unwrap();
        assert!(context.project_item_exists(1).unwrap());

        let mut invalid = vec![
            project_item(1, 0, 1),
            project_item(i64::from(u32::MAX) + 1, 1, 4),
        ];
        assert!(sync_project_items(&shared, &invalid).is_err());
        assert!(context.project_item_exists(1).is_err());
        assert!(context.items_by_control_tag(b"", Some(vec![1])).is_err());
        assert!(shared.lock().unwrap().project_index.is_none());

        invalid[1].id = 2;
        sync_project_items(&shared, &invalid).unwrap();
        assert!(context.project_item_exists(1).unwrap());
        assert!(context.project_item_exists(2).unwrap());
        // The generic snapshot has supplied no native classification/order.
        assert!(context.items_by_control_tag(b"", None).is_err());
        assert!(shared.lock().unwrap().project_index.is_none());

        invalid[1].name = "x".repeat(65_537);
        assert!(sync_project_items(&shared, &invalid).is_err());
        assert!(context.project_item_exists(2).is_err());
        sync_project_items(&shared, &[]).unwrap();
        assert!(!context.project_item_exists(2).unwrap());
        assert!(context.items_by_control_tag(b"", None).unwrap().is_empty());
        assert!(context.project_item_subtree_ids(1).is_err());
    }
    fn variable_definition() -> NativeVariableDefinition {
        NativeVariableDefinition {
            device_id: 205,
            variable_id: 1000,
            name: b"SELECTED_DEVICE".to_vec(),
            variable_type: 14,
            value: b"0".to_vec(),
            readonly: true,
            hidden: false,
            extra: vec![0, 255],
        }
    }
    #[test]
    fn native_variable_metadata_requires_ownership_and_ends_with_its_registration() {
        let shared = registry();
        let owner = NativeContext::new(shared.clone()).unwrap();
        let other = NativeContext::new(shared.clone()).unwrap();
        assert!(owner.variable(variable_definition()).is_err());
        let lifetime = owner.register(205).unwrap();
        assert!(other.variable(variable_definition()).is_err());
        assert_eq!(owner.variable(variable_definition()).unwrap(), 0);
        let original = variable_definition();
        let mut duplicate = original.clone();
        duplicate.name = b"selected_device".to_vec();
        duplicate.value = b"99".to_vec();
        duplicate.readonly = false;
        duplicate.variable_type = -1;
        assert_eq!(owner.variable(duplicate).unwrap(), 0);
        assert_eq!(
            shared.lock().unwrap().variables.get(205, 1000),
            Some(&original)
        );
        drop(lifetime);
        assert!(shared.lock().unwrap().variables.is_empty());
        assert_eq!(shared.lock().unwrap().variables.metadata_bytes(), 0);
        let replacement = other.register(205).unwrap();
        assert_eq!(other.variable(variable_definition()).unwrap(), 0);
        drop(replacement);
    }
    #[test]
    fn native_variable_conflicts_fail_without_replacing_the_registered_declaration() {
        let shared = registry();
        let owner = NativeContext::new(shared.clone()).unwrap();
        let _lifetime = owner.register(205).unwrap();
        owner.variable(variable_definition()).unwrap();
        let mut conflict = variable_definition();
        conflict.name = b"OTHER".to_vec();
        assert!(owner.variable(conflict).is_err());
        assert_eq!(
            shared.lock().unwrap().variables.get(205, 1000),
            Some(&variable_definition())
        );
    }
    fn definition() -> NativeBindingDefinition {
        NativeBindingDefinition {
            device_id: 205,
            binding_id: 1,
            binding_type: 7,
            name: b"Room".to_vec(),
            provider: true,
            hidden: 0x80000000,
            auto_bind_key: b"automatic".to_vec(),
            extra_info: b"extra".to_vec(),
        }
    }
    #[test]
    fn registration_has_real_lifetimes_and_rejects_cross_worker_pointer_fabrication() {
        let registry = registry();
        let first = NativeContext::new(registry.clone()).unwrap();
        let second = NativeContext::new(registry).unwrap();
        assert_eq!(first.track(0).unwrap(), NativeDriverReference::Missing);
        let registration = first.register(205).unwrap();
        assert_eq!(
            first.track(205).unwrap(),
            NativeDriverReference::CurrentDriver
        );
        assert!(second.track(205).is_err());
        drop(registration);
        assert_eq!(second.track(205).unwrap(), NativeDriverReference::Missing);
    }

    #[test]
    fn descriptor_mutations_require_the_registered_worker_owner() {
        let registry = registry();
        let first = NativeContext::new(registry.clone()).unwrap();
        let second = NativeContext::new(registry.clone()).unwrap();
        assert!(first.binding(definition()).is_err());
        let registration = first.register(205).unwrap();
        assert_eq!(first.binding(definition()).unwrap(), 0);
        let mut forged = definition();
        forged.name = b"Other worker".to_vec();
        assert!(second.binding(forged).is_err());
        let class = NativeBindingClass {
            device_id: 205,
            binding_id: 1,
            name: b"CLASS".to_vec(),
            opaque_word: 0,
            auto_bind: false,
            exclude_id: Vec::new(),
        };
        assert!(second.binding_class(class.clone()).is_err());
        assert_eq!(first.binding_class(class.clone()).unwrap(), 0);
        assert_eq!(
            registry
                .lock()
                .unwrap()
                .bindings
                .get(205, 1)
                .unwrap()
                .definition
                .name,
            b"Room"
        );
        drop(registration);
        assert!(first.binding(definition()).is_err());
        assert!(first.binding_class(class).is_err());
    }

    #[test]
    fn ending_worker_ownership_reclaims_only_its_metadata_and_receipts() {
        let registry = registry();
        let first = NativeContext::new(registry.clone()).unwrap();
        let second = NativeContext::new(registry.clone()).unwrap();
        let first_registration = first.register(205).unwrap();
        let _second_registration = second.register(206).unwrap();
        for (context, id) in [(&first, 205), (&second, 206)] {
            let mut binding = definition();
            binding.device_id = id;
            binding.auto_bind_key.clear();
            context.binding(binding).unwrap();
            context
                .binding_class(NativeBindingClass {
                    device_id: id,
                    binding_id: 1,
                    name: b"TEMPERATURE".to_vec(),
                    opaque_word: 0,
                    auto_bind: true,
                    exclude_id: Vec::new(),
                })
                .unwrap();
            context.track(id).unwrap();
        }
        {
            let state = registry.lock().unwrap();
            assert_eq!(state.bindings.len(), 2);
            assert_eq!(state.bindings.class_count(), 2);
            assert_eq!(state.bindings.automatic_classes().count(), 2);
            assert_eq!(state.receipts.len(), 2);
        }
        drop(first_registration);
        {
            let state = registry.lock().unwrap();
            assert!(state.bindings.get(205, 1).is_none());
            assert!(state.bindings.get(206, 1).is_some());
            assert_eq!(state.bindings.len(), 1);
            assert_eq!(state.bindings.class_count(), 1);
            assert_eq!(state.bindings.automatic_classes().count(), 1);
            assert_eq!(state.receipts.len(), 1);
            assert_eq!(state.receipts[0].device_id, 206);
            assert_eq!(state.receipt_bytes, receipt_bytes(&state.receipts[0]));
            assert!(!state.tracked.contains(&205));
            assert!(state.tracked.contains(&206));
        }
        let _replacement = second.register(205).unwrap();
        let mut changed = definition();
        changed.binding_type = 91;
        changed.hidden = 7;
        second.binding(changed.clone()).unwrap();
        assert_eq!(
            registry
                .lock()
                .unwrap()
                .bindings
                .get(205, 1)
                .unwrap()
                .definition,
            changed
        );
    }

    #[test]
    fn receipt_capacity_failure_does_not_rename_existing_binding() {
        let mut registry = NativeRegistry::default();
        for _ in 0..MAX_RECEIPTS {
            registry.binding(definition()).unwrap();
        }
        let previous_bytes = registry.bindings.metadata_bytes();
        let mut changed = definition();
        changed.name = b"Would exceed receipt capacity".to_vec();
        assert!(registry.binding(changed).is_err());
        assert_eq!(
            registry.bindings.get(205, 1).unwrap().definition,
            definition()
        );
        assert_eq!(registry.bindings.metadata_bytes(), previous_bytes);
        assert_eq!(registry.receipts.len(), MAX_RECEIPTS);
    }

    #[test]
    fn descriptor_registration_preserves_native_duplicate_update_rules_and_full_hidden_bits() {
        let mut registry = NativeRegistry::default();
        let original = definition();
        assert_eq!(registry.binding(original.clone()).unwrap(), 0);
        let mut update = original.clone();
        update.name = b"Renamed".to_vec();
        update.binding_type = 99;
        update.provider = false;
        update.hidden = 0;
        update.auto_bind_key.clear();
        update.extra_info.clear();
        assert_eq!(registry.binding(update).unwrap(), 0);
        let mut expected = original;
        expected.name = b"Renamed".to_vec();
        assert_eq!(registry.bindings.get(205, 1).unwrap().definition, expected);
        assert_eq!(
            registry.receipts[1].previous_name.as_deref(),
            Some(b"Room".as_slice())
        );
        let mut empty = definition();
        empty.name.clear();
        assert_eq!(registry.binding(empty).unwrap(), -1);
        assert_eq!(registry.bindings.len(), 1);
    }
    #[test]
    fn binding_classes_preserve_order_and_reject_unimplemented_auto_bind_before_mutation() {
        let mut registry = NativeRegistry::default();
        registry.binding(definition()).unwrap();
        let class = NativeBindingClass {
            device_id: 205,
            binding_id: 1,
            name: b"AUDIO_VIDEO".to_vec(),
            opaque_word: 17,
            auto_bind: false,
            exclude_id: b"original".to_vec(),
        };
        assert_eq!(registry.binding_class(class.clone()).unwrap(), 0);
        let mut second = class.clone();
        second.name = b"VIDEO".to_vec();
        assert_eq!(registry.binding_class(second.clone()).unwrap(), 0);
        let mut duplicate = class.clone();
        duplicate.opaque_word = 99;
        duplicate.exclude_id.clear();
        duplicate.auto_bind = true;
        assert_eq!(registry.binding_class(duplicate).unwrap(), 0);
        let mut expected = class;
        expected.auto_bind = true;
        assert_eq!(
            registry.bindings.get(205, 1).unwrap().classes,
            [expected, second.clone()]
        );
        second.name = b"TEMPERATURE".to_vec();
        second.auto_bind = true;
        assert!(registry.binding_class(second.clone()).is_err());
        assert_eq!(registry.bindings.get(205, 1).unwrap().classes.len(), 2);
        second.binding_id = 999;
        assert_eq!(registry.binding_class(second).unwrap(), -1);
    }
    #[test]
    fn empty_key_auto_classes_are_recorded_once_and_existing_updates_keep_native_collection() {
        let mut registry = NativeRegistry::default();
        let mut binding = definition();
        binding.auto_bind_key.clear();
        registry.binding(binding).unwrap();
        let mut class = NativeBindingClass {
            device_id: 205,
            binding_id: 1,
            name: b"TEMPERATURE".to_vec(),
            opaque_word: 0,
            auto_bind: true,
            exclude_id: Vec::new(),
        };
        assert_eq!(registry.binding_class(class.clone()).unwrap(), 0);
        assert!(
            registry
                .bindings
                .automatic_classes()
                .any(|entry| entry == &(205, 1, class.name.clone()))
        );
        class.auto_bind = false;
        assert_eq!(registry.binding_class(class.clone()).unwrap(), 0);
        assert_eq!(registry.bindings.automatic_classes().count(), 1);
        assert_eq!(registry.bindings.get(205, 1).unwrap().classes.len(), 1);
        class.name = b"HUMIDITY".to_vec();
        registry.binding_class(class.clone()).unwrap();
        class.auto_bind = true;
        registry.binding_class(class).unwrap();

        assert_eq!(registry.bindings.automatic_classes().count(), 1);
    }
}
