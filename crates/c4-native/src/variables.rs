//! Runtime metadata for the native VariableManager registration facet.
//!
//! These are driver-owned declarations, separate from project.db user variables.
//! Callback pointers stay in the i386 worker. This registry does not activate
//! listeners, execute callbacks, persist declarations, or publish notifications.
use crate::NativeVariableDefinition;
use std::collections::BTreeMap;

/// Explicit local bounds, not implemented controller constants.
#[derive(Clone, Copy, Debug)]
pub struct VariableRegistryLimits {
    pub max_entries: usize,
    pub max_metadata_bytes: usize,
    pub max_name_bytes: usize,
    pub max_value_bytes: usize,
    pub max_extra_bytes: usize,
}
impl Default for VariableRegistryLimits {
    fn default() -> Self {
        Self {
            max_entries: 65_536,
            max_metadata_bytes: 32 << 20,
            max_name_bytes: 65_536,
            max_value_bytes: 256 << 10,
            max_extra_bytes: 65_536,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VariableRegistryError {
    #[error("native variable registry limit exceeded: {0}")]
    Limit(&'static str),
    #[error("native variable identity conflict requires the unrecovered global allocator")]
    IdentityConflict,
    #[error("native user-variable registration requires project persistence and lifecycle policy")]
    UserVariable,
    #[error("native variable zero-ID allocation has not been recovered")]
    ZeroIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableRegistration {
    Inserted,

    Existing,
}

pub struct NativeVariableRegistry {
    entries: BTreeMap<(u32, u32), NativeVariableDefinition>,
    metadata_bytes: usize,
    limits: VariableRegistryLimits,
}
impl Default for NativeVariableRegistry {
    fn default() -> Self {
        Self::new(VariableRegistryLimits::default())
    }
}
impl NativeVariableRegistry {
    pub fn new(limits: VariableRegistryLimits) -> Self {
        Self {
            entries: BTreeMap::new(),
            metadata_bytes: 0,
            limits,
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn metadata_bytes(&self) -> usize {
        self.metadata_bytes
    }
    pub fn get(&self, device: u32, variable: u32) -> Option<&NativeVariableDefinition> {
        self.entries.get(&(device, variable))
    }
    pub fn remove_device(&mut self, device: u32) {
        self.entries.retain(|(owner, _), definition| {
            if *owner == device {
                self.metadata_bytes -= definition_bytes(definition);
                false
            } else {
                true
            }
        });
    }
    pub fn register(
        &mut self,
        mut definition: NativeVariableDefinition,
    ) -> Result<VariableRegistration, VariableRegistryError> {
        // Native slot12 forwards the old-ABI name/value data pointers into a
        // C-string core; the extra-info argument remains length-delimited.
        truncate_c_string(&mut definition.name);
        truncate_c_string(&mut definition.value);
        let key = (definition.device_id, definition.variable_id);
        if let Some(existing) = self.entries.get(&key) {
            return if existing.name.eq_ignore_ascii_case(&definition.name) {
                Ok(VariableRegistration::Existing)
            } else {
                Err(VariableRegistryError::IdentityConflict)
            };
        }
        if definition.device_id == 100_001 {
            return Err(VariableRegistryError::UserVariable);
        }
        if definition.variable_id == 0 {
            return Err(VariableRegistryError::ZeroIdentity);
        }
        if definition.name.len() > self.limits.max_name_bytes {
            return Err(VariableRegistryError::Limit("name"));
        }
        if definition.value.len() > self.limits.max_value_bytes {
            return Err(VariableRegistryError::Limit("value"));
        }
        if definition.extra.len() > self.limits.max_extra_bytes {
            return Err(VariableRegistryError::Limit("extra info"));
        }
        if self.entries.len() >= self.limits.max_entries {
            return Err(VariableRegistryError::Limit("entries"));
        }
        let bytes = definition_bytes(&definition);
        if bytes
            > self
                .limits
                .max_metadata_bytes
                .saturating_sub(self.metadata_bytes)
        {
            return Err(VariableRegistryError::Limit("metadata bytes"));
        }
        self.entries.insert(key, definition);
        self.metadata_bytes += bytes;
        Ok(VariableRegistration::Inserted)
    }
}
fn truncate_c_string(bytes: &mut Vec<u8>) {
    if let Some(position) = bytes.iter().position(|byte| *byte == 0) {
        bytes.truncate(position);
    }
}
fn definition_bytes(definition: &NativeVariableDefinition) -> usize {
    std::mem::size_of::<NativeVariableDefinition>()
        .saturating_add(definition.name.len())
        .saturating_add(definition.value.len())
        .saturating_add(definition.extra.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn definition() -> NativeVariableDefinition {
        NativeVariableDefinition {
            device_id: 205,
            variable_id: 1000,
            name: b"Selected".to_vec(),
            variable_type: 14,
            value: b"0".to_vec(),
            readonly: false,
            hidden: true,
            extra: vec![0, 255],
        }
    }
    #[test]
    fn duplicate_names_retain_every_original_field_and_accounting() {
        let mut registry = NativeVariableRegistry::default();
        let initial = definition();
        assert_eq!(
            registry.register(initial.clone()).unwrap(),
            VariableRegistration::Inserted
        );
        let size = registry.metadata_bytes();
        let mut duplicate = initial.clone();
        duplicate.name = b"sELECTED\0ignored".to_vec();
        duplicate.variable_type = -7;
        duplicate.value = b"different".to_vec();
        duplicate.readonly = true;
        duplicate.hidden = false;
        duplicate.extra = b"different".to_vec();
        assert_eq!(
            registry.register(duplicate).unwrap(),
            VariableRegistration::Existing
        );
        assert_eq!(registry.get(205, 1000), Some(&initial));
        assert_eq!(registry.metadata_bytes(), size);
    }
    #[test]
    fn definitions_keep_raw_tags_bytes_flags_and_device_namespaces() {
        let mut registry = NativeVariableRegistry::default();
        let mut first = definition();
        first.name = vec![255, 0, 1];
        first.value = vec![128, 0, 255];
        first.variable_type = -4;
        registry.register(first.clone()).unwrap();
        first.name.truncate(1);
        first.value.truncate(1);
        assert_eq!(registry.get(205, 1000), Some(&first));
        first.device_id = u32::MAX;
        registry.register(first.clone()).unwrap();
        assert_eq!(registry.len(), 2);
        registry.remove_device(205);
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.get(u32::MAX, 1000), Some(&first));
        registry.remove_device(u32::MAX);
        assert_eq!(registry.metadata_bytes(), 0);
    }
    #[test]
    fn unsupported_conflicts_and_local_limits_are_atomic() {
        let mut registry = NativeVariableRegistry::new(VariableRegistryLimits {
            max_entries: 1,
            ..Default::default()
        });
        let first = definition();
        registry.register(first.clone()).unwrap();
        let size = registry.metadata_bytes();
        let mut other = first.clone();
        other.name = b"Other".to_vec();
        assert_eq!(
            registry.register(other),
            Err(VariableRegistryError::IdentityConflict)
        );
        let mut other = first.clone();
        other.variable_id += 1;
        assert!(matches!(
            registry.register(other),
            Err(VariableRegistryError::Limit(_))
        ));
        assert_eq!(registry.metadata_bytes(), size);
        assert_eq!(registry.get(205, 1000), Some(&first));
        let mut registry = NativeVariableRegistry::default();
        let mut other = definition();
        other.device_id = 100001;
        assert_eq!(
            registry.register(other),
            Err(VariableRegistryError::UserVariable)
        );
        let mut other = definition();
        other.variable_id = 0;
        assert_eq!(
            registry.register(other),
            Err(VariableRegistryError::ZeroIdentity)
        );
        let mut registry = NativeVariableRegistry::new(VariableRegistryLimits {
            max_metadata_bytes: 1,
            ..Default::default()
        });
        assert!(matches!(
            registry.register(definition()),
            Err(VariableRegistryError::Limit(_))
        ));
        assert!(registry.is_empty());
    }
    #[test]
    fn original_room_registration_metadata_replays_all_57_declarations() {
        let capture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/native-drivers/room-variable-registration-trace.json"
        ))
        .unwrap();
        let mut registry = NativeVariableRegistry::default();
        let mut count = 0;
        for event in capture["events"].as_array().unwrap() {
            let Some(value) = event.get("variable_register") else {
                continue;
            };
            let bytes = |field: &str| {
                let hex = value[field]["hex"].as_str().unwrap();
                hex.as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                    .collect()
            };
            let definition = NativeVariableDefinition {
                device_id: value["device_id"].as_u64().unwrap() as u32,
                variable_id: value["variable_id"].as_u64().unwrap() as u32,
                name: bytes("name"),
                variable_type: value["type_u32"].as_u64().unwrap() as i32,
                value: bytes("value"),
                readonly: value["flag1_u8"].as_u64().unwrap() != 0,
                hidden: value["flag2_u8"].as_u64().unwrap() != 0,
                extra: bytes("extra"),
            };
            assert_eq!(
                registry.register(definition.clone()).unwrap(),
                VariableRegistration::Inserted
            );
            assert_eq!(
                registry.get(definition.device_id, definition.variable_id),
                Some(&definition)
            );
            count += 1;
        }
        assert_eq!(count, 57);
        assert_eq!(registry.len(), 57);
    }
}
