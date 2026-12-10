//! In-memory metadata for the BindingManager registration methods.

//!
//! New automatic classes with nonempty match keys need matching behavior that
//! is not implemented. They fail explicitly without changing the registry.
//! Callers can enable the empty-key branch that records a pending
//! automatic-class tuple without activating a connection. The native
//! duplicate-class branch only changes the automatic flag and does not enter
//! that matching path; this finite branch is supported.

use crate::{NativeBindingClass, NativeBindingDefinition};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutomaticBindingPolicy {
    /// Explicitly reject every new automatic class.
    #[default]
    Unavailable,
    /// Record the deduplicated empty-key tuple. This does not match
    /// peers, schedule activation, or assert that any connection exists.
    RecordEmptyKey,
}

/// Local resource policy, not a native limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingRegistryLimits {
    pub max_bindings: usize,
    pub max_classes: usize,
    pub max_classes_per_binding: usize,
    /// Sum of names, automatic-binding keys, extra info, exclusion strings, and
    /// the extra name copy in each pending automatic-class tuple.
    pub max_metadata_bytes: usize,
}

impl Default for BindingRegistryLimits {
    fn default() -> Self {
        Self {
            max_bindings: 65_536,
            max_classes: 100_000,
            max_classes_per_binding: 4_096,
            max_metadata_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BindingRegistryError {
    #[error("native binding registry limit exceeded: {0}")]
    Limit(&'static str),
    #[error(
        "automatic binding matching and activation are unavailable for device {device_id} binding {binding_id}"
    )]
    AutomaticBindingUnavailable { device_id: u32, binding_id: u32 },
}

/// A runtime descriptor and its classes in native registration order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredBinding {
    pub definition: NativeBindingDefinition,
    pub classes: Vec<NativeBindingClass>,
}

/// Metadata provider for slots 4 and the finite nonmatching paths of slot 5.

#[derive(Clone, Debug)]
pub struct NativeBindingRegistry {
    bindings: BTreeMap<(u32, u32), RegisteredBinding>,
    automatic_classes: BTreeSet<(u32, u32, Vec<u8>)>,
    automatic_policy: AutomaticBindingPolicy,
    class_count: usize,
    metadata_bytes: usize,
    limits: BindingRegistryLimits,
}

impl Default for NativeBindingRegistry {
    fn default() -> Self {
        Self::new(BindingRegistryLimits::default())
    }
}

impl NativeBindingRegistry {
    pub fn new(limits: BindingRegistryLimits) -> Self {
        Self::with_automatic_policy(limits, AutomaticBindingPolicy::Unavailable)
    }

    pub fn with_automatic_policy(
        limits: BindingRegistryLimits,
        automatic_policy: AutomaticBindingPolicy,
    ) -> Self {
        Self {
            bindings: BTreeMap::new(),
            automatic_classes: BTreeSet::new(),
            automatic_policy,
            class_count: 0,
            metadata_bytes: 0,
            limits,
        }
    }

    pub fn limits(&self) -> BindingRegistryLimits {
        self.limits
    }

    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    pub fn metadata_bytes(&self) -> usize {
        self.metadata_bytes
    }

    pub fn class_count(&self) -> usize {
        self.class_count
    }

    /// Pending tuples are registration metadata, not active connections. Native
    /// duplicate flag changes do not insert or remove entries from this set.
    pub fn automatic_classes(&self) -> impl ExactSizeIterator<Item = &(u32, u32, Vec<u8>)> {
        self.automatic_classes.iter()
    }

    pub fn get(&self, device_id: u32, binding_id: u32) -> Option<&RegisteredBinding> {
        self.bindings.get(&(device_id, binding_id))
    }

    /// Deterministic identity order is local policy; class order is retained.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &RegisteredBinding> {
        self.bindings.values()
    }

    pub fn register_binding(
        &mut self,
        definition: NativeBindingDefinition,
    ) -> Result<i32, BindingRegistryError> {
        if definition.name.is_empty() {
            return Ok(-1);
        }
        let identity = (definition.device_id, definition.binding_id);
        if let Some(existing) = self.bindings.get(&identity) {
            // Slot 4 does not replace type/provider/hidden/extra metadata when
            // the identity already exists. Those incoming values are ignored.
            let updated_bytes =
                self.updated_bytes(existing.definition.name.len(), [definition.name.len()])?;
            self.bindings
                .get_mut(&identity)
                .expect("binding was checked above")
                .definition
                .name = definition.name;
            self.metadata_bytes = updated_bytes;
            return Ok(0);
        }
        if self.bindings.len() >= self.limits.max_bindings {
            return Err(BindingRegistryError::Limit("binding count"));
        }
        let updated_bytes = self.updated_bytes(
            0,
            [
                definition.name.len(),
                definition.auto_bind_key.len(),
                definition.extra_info.len(),
            ],
        )?;
        self.bindings.insert(
            identity,
            RegisteredBinding {
                definition,
                classes: Vec::new(),
            },
        );
        self.metadata_bytes = updated_bytes;
        Ok(0)
    }

    pub fn add_binding_class(
        &mut self,
        definition: NativeBindingClass,
    ) -> Result<i32, BindingRegistryError> {
        if definition.name.is_empty() {
            return Ok(-1);
        }
        let identity = (definition.device_id, definition.binding_id);
        let Some(binding) = self.bindings.get_mut(&identity) else {
            return Ok(-1);
        };
        if let Some(existing) = binding
            .classes
            .iter_mut()
            .find(|entry| entry.name == definition.name)
        {

            existing.auto_bind = definition.auto_bind;
            return Ok(0);
        }
        if definition.auto_bind
            && (self.automatic_policy == AutomaticBindingPolicy::Unavailable
                || !binding.definition.auto_bind_key.is_empty())
        {
            return Err(BindingRegistryError::AutomaticBindingUnavailable {
                device_id: definition.device_id,
                binding_id: definition.binding_id,
            });
        }
        if binding.classes.len() >= self.limits.max_classes_per_binding {
            return Err(BindingRegistryError::Limit("classes per binding"));
        }
        if self.class_count >= self.limits.max_classes {
            return Err(BindingRegistryError::Limit("class count"));
        }
        let updated_bytes = self.updated_bytes(
            0,
            [
                definition.name.len(),
                definition.exclude_id.len(),
                if definition.auto_bind {
                    definition.name.len()
                } else {
                    0
                },
            ],
        )?;
        if definition.auto_bind {
            self.automatic_classes.insert((
                definition.device_id,
                definition.binding_id,
                definition.name.clone(),
            ));
        }
        self.bindings
            .get_mut(&identity)
            .expect("binding was checked above")
            .classes
            .push(definition);
        self.metadata_bytes = updated_bytes;
        self.class_count += 1;
        Ok(0)
    }

    /// Remove runtime metadata when its owning worker registration ends. This
    /// is local ownership cleanup, not a claim about a native unbind callback.
    pub fn remove_device(&mut self, device_id: u32) -> usize {
        let mut removed = 0;
        self.bindings.retain(|&(device, _), binding| {
            if device != device_id {
                return true;
            }
            self.metadata_bytes -= binding.definition.name.len()
                + binding.definition.auto_bind_key.len()
                + binding.definition.extra_info.len()
                + binding
                    .classes
                    .iter()
                    .map(|class| class.name.len() + class.exclude_id.len())
                    .sum::<usize>();
            self.class_count -= binding.classes.len();
            removed += 1;
            false
        });
        self.automatic_classes.retain(|(device, _, name)| {
            if *device != device_id {
                return true;
            }
            self.metadata_bytes -= name.len();
            false
        });
        removed
    }

    fn updated_bytes<const N: usize>(
        &self,
        removed: usize,
        added: [usize; N],
    ) -> Result<usize, BindingRegistryError> {
        let total = added
            .into_iter()
            .try_fold(self.metadata_bytes - removed, usize::checked_add);
        match total {
            Some(total) if total <= self.limits.max_metadata_bytes => Ok(total),
            _ => Err(BindingRegistryError::Limit("metadata bytes")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(device_id: u32, binding_id: u32) -> NativeBindingDefinition {
        NativeBindingDefinition {
            device_id,
            binding_id,
            binding_type: -17,
            name: b"name".to_vec(),
            provider: false,
            hidden: 0xfedc_ba98,
            auto_bind_key: b"key".to_vec(),
            extra_info: vec![0xff, 0, 0xfe],
        }
    }

    fn class(name: &[u8]) -> NativeBindingClass {
        NativeBindingClass {
            device_id: 301,
            binding_id: 1,
            name: name.into(),
            opaque_word: 0x1234_5678,
            auto_bind: false,
            exclude_id: b"exclude".to_vec(),
        }
    }

    #[test]
    fn replacement_changes_only_name_and_accounts_for_bytes() {
        let mut registry = NativeBindingRegistry::default();
        let original = binding(301, 1);
        assert_eq!(registry.register_binding(original.clone()).unwrap(), 0);
        let mut replacement = original.clone();
        replacement.name = vec![0, 0xfe, 0xff, b'N', b'2'];
        replacement.binding_type = 900;
        replacement.provider = true;
        replacement.hidden = 0;
        replacement.auto_bind_key = b"different".to_vec();
        replacement.extra_info.clear();
        assert_eq!(registry.register_binding(replacement.clone()).unwrap(), 0);
        let mut expected = original;
        expected.name = replacement.name;
        assert_eq!(registry.get(301, 1).unwrap().definition, expected);
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.metadata_bytes(), 11);
    }

    #[test]
    fn distinct_device_identities_and_native_rejections_are_preserved() {
        let mut registry = NativeBindingRegistry::default();
        assert!(registry.is_empty());
        assert_eq!(registry.add_binding_class(class(b"CLASS")).unwrap(), -1);
        registry.register_binding(binding(301, 1)).unwrap();
        registry.register_binding(binding(302, 1)).unwrap();
        let before = registry.clone();
        let mut empty = binding(301, 1);
        empty.name.clear();
        assert_eq!(registry.register_binding(empty).unwrap(), -1);
        assert_eq!(registry.add_binding_class(class(b"")).unwrap(), -1);
        assert_eq!(registry.bindings, before.bindings);
        assert_eq!(registry.metadata_bytes(), before.metadata_bytes());
        assert_eq!(registry.iter().count(), 2);
    }

    #[test]
    fn classes_keep_order_metadata_and_only_update_duplicate_flag() {
        let mut registry = NativeBindingRegistry::default();
        registry.register_binding(binding(301, 1)).unwrap();
        let first = class(b"FIRST");
        registry.add_binding_class(first.clone()).unwrap();
        registry.add_binding_class(class(b"SECOND")).unwrap();
        let before_bytes = registry.metadata_bytes();
        let mut replacement = first.clone();
        replacement.opaque_word = 777;
        replacement.exclude_id = b"replacement".to_vec();
        replacement.auto_bind = true;
        registry.add_binding_class(replacement.clone()).unwrap();
        registry.add_binding_class(replacement).unwrap();
        let classes = &registry.get(301, 1).unwrap().classes;
        assert_eq!(classes.len(), 2);
        assert_eq!(classes[0].name, b"FIRST");
        assert_eq!(classes[1].name, b"SECOND");
        assert_eq!(classes[0].opaque_word, first.opaque_word);
        assert_eq!(classes[0].exclude_id, first.exclude_id);
        assert!(classes[0].auto_bind);
        assert_eq!(registry.metadata_bytes(), before_bytes);
        registry.add_binding_class(first).unwrap();
        assert!(!registry.get(301, 1).unwrap().classes[0].auto_bind);
    }

    #[test]
    fn new_automatic_class_fails_without_partial_registration() {
        let mut registry = NativeBindingRegistry::default();
        registry.register_binding(binding(301, 1)).unwrap();
        let mut automatic = class(b"AUTO");
        automatic.auto_bind = true;
        let before = registry.clone();
        assert_eq!(
            registry.add_binding_class(automatic),
            Err(BindingRegistryError::AutomaticBindingUnavailable {
                device_id: 301,
                binding_id: 1,
            })
        );
        assert_eq!(registry.bindings, before.bindings);
        assert_eq!(registry.metadata_bytes(), before.metadata_bytes());
    }

    #[test]
    fn resource_errors_are_atomic_and_duplicates_do_not_consume_capacity() {
        let limits = BindingRegistryLimits {
            max_bindings: 1,
            max_classes: 1,
            max_classes_per_binding: 1,
            max_metadata_bytes: 22,
        };
        let mut registry = NativeBindingRegistry::new(limits);
        assert_eq!(registry.limits(), limits);
        registry.register_binding(binding(301, 1)).unwrap();
        assert_eq!(registry.metadata_bytes(), 10);
        assert_eq!(
            registry.register_binding(binding(301, 2)),
            Err(BindingRegistryError::Limit("binding count"))
        );
        registry.add_binding_class(class(b"CLASS")).unwrap();
        assert_eq!(registry.metadata_bytes(), 22);
        let before = registry.clone();
        let mut rename = binding(301, 1);
        rename.name.push(b'X');
        assert_eq!(
            registry.register_binding(rename),
            Err(BindingRegistryError::Limit("metadata bytes"))
        );
        assert_eq!(
            registry.add_binding_class(class(b"CLASS2")),
            Err(BindingRegistryError::Limit("classes per binding"))
        );
        assert_eq!(registry.bindings, before.bindings);
        assert_eq!(registry.metadata_bytes(), before.metadata_bytes());
        registry.register_binding(binding(301, 1)).unwrap();
        registry.add_binding_class(class(b"CLASS")).unwrap();
    }

    #[test]
    fn metadata_limit_includes_new_class_and_zero_limits_remain_usable() {
        let mut registry = NativeBindingRegistry::new(BindingRegistryLimits {
            max_metadata_bytes: 11,
            ..BindingRegistryLimits::default()
        });
        registry.register_binding(binding(301, 1)).unwrap();
        let before = registry.clone();
        assert_eq!(
            registry.add_binding_class(class(b"CLASS")),
            Err(BindingRegistryError::Limit("metadata bytes"))
        );
        assert_eq!(registry.bindings, before.bindings);
        assert_eq!(registry.metadata_bytes(), before.metadata_bytes());
        let mut disabled = NativeBindingRegistry::new(BindingRegistryLimits {
            max_bindings: 0,
            max_classes: 0,
            max_classes_per_binding: 0,
            max_metadata_bytes: 0,
        });
        assert_eq!(
            disabled.register_binding(binding(301, 1)),
            Err(BindingRegistryError::Limit("binding count"))
        );
    }

    #[test]
    fn empty_key_automatic_policy_keeps_deduplicated_metadata_without_activation() {
        let mut registry = NativeBindingRegistry::with_automatic_policy(
            BindingRegistryLimits::default(),
            AutomaticBindingPolicy::RecordEmptyKey,
        );
        let mut definition = binding(301, 1);
        definition.auto_bind_key.clear();
        registry.register_binding(definition).unwrap();
        let mut automatic = class(b"AUTO");
        automatic.auto_bind = true;
        registry.add_binding_class(automatic.clone()).unwrap();
        assert_eq!(registry.class_count(), 1);
        assert_eq!(registry.automatic_classes().count(), 1);
        assert_eq!(registry.metadata_bytes(), 22);
        automatic.auto_bind = false;
        registry.add_binding_class(automatic.clone()).unwrap();
        assert_eq!(registry.automatic_classes().count(), 1);
        assert!(!registry.get(301, 1).unwrap().classes[0].auto_bind);
        assert_eq!(registry.metadata_bytes(), 22);
        automatic.name = b"MANUAL_FIRST".to_vec();
        registry.add_binding_class(automatic.clone()).unwrap();
        automatic.auto_bind = true;
        registry.add_binding_class(automatic).unwrap();
        assert_eq!(registry.class_count(), 2);
        assert_eq!(registry.automatic_classes().count(), 1);
    }

    #[test]
    fn automatic_policy_does_not_enable_nonempty_key_matching_or_partial_errors() {
        let mut registry = NativeBindingRegistry::with_automatic_policy(
            BindingRegistryLimits::default(),
            AutomaticBindingPolicy::RecordEmptyKey,
        );
        registry.register_binding(binding(301, 1)).unwrap();
        let mut automatic = class(b"AUTO");
        automatic.auto_bind = true;
        assert!(matches!(
            registry.add_binding_class(automatic.clone()),
            Err(BindingRegistryError::AutomaticBindingUnavailable { .. })
        ));
        assert_eq!(registry.class_count(), 0);
        assert_eq!(registry.automatic_classes().count(), 0);
        assert_eq!(registry.metadata_bytes(), 10);
        let mut limited = NativeBindingRegistry::with_automatic_policy(
            BindingRegistryLimits {
                max_metadata_bytes: 21,
                ..BindingRegistryLimits::default()
            },
            AutomaticBindingPolicy::RecordEmptyKey,
        );
        let mut definition = binding(301, 1);
        definition.auto_bind_key.clear();
        limited.register_binding(definition).unwrap();
        assert_eq!(
            limited.add_binding_class(automatic),
            Err(BindingRegistryError::Limit("metadata bytes"))
        );
        assert_eq!(limited.class_count(), 0);
        assert_eq!(limited.automatic_classes().count(), 0);
        assert_eq!(limited.metadata_bytes(), 7);
    }

    #[test]
    fn device_cleanup_reclaims_definitions_classes_automatic_tuples_and_limits() {
        let limits = BindingRegistryLimits {
            max_bindings: 2,
            max_classes: 1,
            ..BindingRegistryLimits::default()
        };
        let mut registry = NativeBindingRegistry::with_automatic_policy(
            limits,
            AutomaticBindingPolicy::RecordEmptyKey,
        );
        let mut definition = binding(301, 1);
        definition.auto_bind_key.clear();
        registry.register_binding(definition).unwrap();
        registry.register_binding(binding(302, 1)).unwrap();
        let mut automatic = class(b"AUTO");
        automatic.auto_bind = true;
        registry.add_binding_class(automatic).unwrap();
        assert_eq!(
            registry.add_binding_class(class(b"CLASS")),
            Err(BindingRegistryError::Limit("class count"))
        );
        assert_eq!(registry.remove_device(999), 0);
        assert_eq!(registry.remove_device(301), 1);
        assert_eq!(registry.len(), 1);
        assert!(registry.get(301, 1).is_none());
        assert_eq!(registry.class_count(), 0);
        assert_eq!(registry.automatic_classes().count(), 0);
        assert_eq!(registry.metadata_bytes(), 10);
        registry.register_binding(binding(301, 1)).unwrap();
        registry.add_binding_class(class(b"CLASS")).unwrap();
        assert_eq!(registry.remove_device(302), 1);
        assert_eq!(registry.remove_device(301), 1);
        assert_eq!(registry.metadata_bytes(), 0);
        assert!(registry.is_empty());
    }

    fn replay_room_capture(
        policy: AutomaticBindingPolicy,
    ) -> (NativeBindingRegistry, usize, usize, usize) {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/driver-state/native-binding-classes.json"
        ))
        .unwrap();
        let mut registry =
            NativeBindingRegistry::with_automatic_policy(BindingRegistryLimits::default(), policy);
        let mut registrations = 0;
        let mut supported_classes = 0;
        let mut automatic_classes_rejected = 0;
        for event in report["events"].as_array().unwrap() {
            let u32_field = |name: &str| u32::try_from(event[name].as_u64().unwrap()).unwrap();
            let bytes_field =
                |name: &str| event[name]["text"].as_str().unwrap().as_bytes().to_vec();
            match event["kind"].as_str().unwrap() {
                "binding-slot4" => {
                    let definition = NativeBindingDefinition {
                        device_id: u32_field("device_id"),
                        binding_id: u32_field("binding_id"),
                        binding_type: u32_field("binding_type_u32") as i32,
                        name: bytes_field("name"),
                        provider: u32_field("provider_byte") != 0,
                        hidden: u32_field("hidden_u32"),
                        auto_bind_key: bytes_field("auto_bind_key"),
                        extra_info: bytes_field("extra_info"),
                    };
                    assert_eq!(
                        registry.register_binding(definition).unwrap(),
                        event["return_i32"].as_i64().unwrap() as i32
                    );
                    registrations += 1;
                }
                "binding-slot5" => {
                    let definition = NativeBindingClass {
                        device_id: u32_field("device_id"),
                        binding_id: u32_field("binding_id"),
                        name: bytes_field("class_name"),
                        opaque_word: u32_field("metadata_word_u32"),
                        auto_bind: u32_field("auto_bind_byte") != 0,
                        exclude_id: bytes_field("exclude_id"),
                    };
                    let before = registry.clone();
                    match registry.add_binding_class(definition) {
                        Ok(status) => {
                            assert_eq!(status, event["return_i32"].as_i64().unwrap() as i32);
                            supported_classes += 1;
                        }
                        Err(BindingRegistryError::AutomaticBindingUnavailable { .. }) => {
                            assert_eq!(registry.bindings, before.bindings);
                            automatic_classes_rejected += 1;
                        }
                        other => panic!("unexpected metadata replay result: {other:?}"),
                    }
                }
                _ => {}
            }
        }
        (
            registry,
            registrations,
            supported_classes,
            automatic_classes_rejected,
        )
    }

    #[test]
    fn original_room_registration_capture_replays_supported_metadata_paths() {
        let (registry, registrations, supported_classes, automatic_classes_rejected) =
            replay_room_capture(AutomaticBindingPolicy::Unavailable);
        assert_eq!(registrations, 28);
        assert_eq!(registry.len(), 14);
        assert_eq!(supported_classes, 23);
        assert_eq!(automatic_classes_rejected, 5);
    }

    #[test]
    fn empty_key_policy_replays_all_original_room_registration_calls() {
        let (registry, registrations, supported_classes, automatic_classes_rejected) =
            replay_room_capture(AutomaticBindingPolicy::RecordEmptyKey);
        assert_eq!(registrations, 28);
        assert_eq!(registry.len(), 14);
        assert_eq!(supported_classes, 28);
        assert_eq!(automatic_classes_rejected, 0);
        assert_eq!(registry.automatic_classes().count(), 3);
    }
}
