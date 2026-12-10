//! Runtime VariableManager registrations, separate from persisted user rows.
use c4_native::NativeVariableDefinition;
use c4_native::variables::{NativeVariableRegistry, VariableRegistration, VariableRegistryLimits};

const MAX_VARIABLES: usize = 65_536;
const MAX_BYTES: usize = 32 << 20;

pub struct NativeVariables {
    variables: NativeVariableRegistry,

    notifications: Vec<(u32, u32)>,
}
impl Default for NativeVariables {
    fn default() -> Self {
        Self {
            variables: NativeVariableRegistry::new(VariableRegistryLimits {
                max_entries: MAX_VARIABLES,
                ..Default::default()
            }),
            notifications: Vec::new(),
        }
    }
}
fn size(value: &NativeVariableDefinition) -> usize {
    std::mem::size_of::<NativeVariableDefinition>()
        .saturating_add(
            value
                .name
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(value.name.len()),
        )
        .saturating_add(
            value
                .value
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(value.value.len()),
        )
        .saturating_add(value.extra.len())
}
impl NativeVariables {
    pub fn register(&mut self, definition: NativeVariableDefinition) -> Result<i32, String> {
        let identity = (definition.device_id, definition.variable_id);
        let added = size(&definition).saturating_add(std::mem::size_of::<(u32, u32)>());
        let current = self
            .variables
            .metadata_bytes()
            .saturating_add(self.notifications.len() * std::mem::size_of::<(u32, u32)>());
        if self.variables.get(identity.0, identity.1).is_none()
            && added > MAX_BYTES.saturating_sub(current)
        {
            return Err("Native variable registry capacity reached".into());
        }
        // The CVariable constructor copies these strings, stores the
        // raw type/flag fields and performs no initial value normalization.
        if self
            .variables
            .register(definition)
            .map_err(|e| e.to_string())?
            == VariableRegistration::Inserted
        {
            self.notifications.push(identity);
        }
        Ok(0)
    }
    pub fn remove_device(&mut self, device: u32) {
        self.variables.remove_device(device);
        self.notifications.retain(|(id, _)| *id != device);
    }
    #[cfg(test)]
    pub fn get(&self, device: u32, variable: u32) -> Option<&NativeVariableDefinition> {
        self.variables.get(device, variable)
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.variables.is_empty()
    }
    #[cfg(test)]
    pub fn metadata_bytes(&self) -> usize {
        self.variables.metadata_bytes()
            + self.notifications.len() * std::mem::size_of::<(u32, u32)>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn definition() -> NativeVariableDefinition {
        NativeVariableDefinition {
            device_id: 301,
            variable_id: 1000,
            name: b"MEDIA_SCENE".to_vec(),
            variable_type: 11,
            value: b"original".to_vec(),
            readonly: true,
            hidden: false,
            extra: b"metadata".to_vec(),
        }
    }
    #[test]
    fn duplicates_preserve_all_state_while_conflicting_names_do_not_mutate() {
        let mut registry = NativeVariables::default();
        let first = definition();
        registry.register(first.clone()).unwrap();
        let mut update = first.clone();
        update.name = b"media_scene".to_vec();
        update.value = b"changed".to_vec();
        update.variable_type = 99;
        update.hidden = true;
        update.extra.clear();
        assert_eq!(registry.register(update).unwrap(), 0);
        assert_eq!(registry.variables.get(301, 1000), Some(&first));
        assert_eq!(registry.notifications, [(301, 1000)]);
        let mut conflict = definition();
        conflict.name = b"DIFFERENT".to_vec();
        assert!(registry.register(conflict).is_err());
        assert_eq!(registry.variables.len(), 1);
    }
    #[test]
    fn recovered_constructor_keeps_raw_values_and_owner_cleanup_preserves_other_devices() {
        let mut registry = NativeVariables::default();
        let mut first = definition();
        first.name.clear();
        first.variable_type = -7;
        first.value = b"0001".to_vec();
        registry.register(first.clone()).unwrap();
        let mut second = first.clone();
        second.device_id = 302;
        registry.register(second.clone()).unwrap();
        assert_eq!(registry.variables.get(301, 1000), Some(&first));
        registry.remove_device(301);
        assert_eq!(registry.variables.get(302, 1000), Some(&second));
        assert_eq!(registry.notifications, [(302, 1000)]);
    }
}
