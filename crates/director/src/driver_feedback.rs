//! Project projection of observed Lua writes, without echoing callbacks back
//! into workers that already applied and synchronously routed those writes.
use c4_drivers::HostEffect;
use c4_project::{ControllerStore, VariableEvent, VariableFeedback, VariableKey};
use std::path::Path;

const MAX_EVENTS: usize = 65_536;
const MAX_BYTES: usize = 32 << 20;

pub struct DriverFeedback {
    store: ControllerStore,
    events: Vec<VariableEvent>,
    bytes: usize,
    failed: bool,
}

impl DriverFeedback {
    pub fn open(path: &Path) -> crate::Result<Self> {
        Ok(Self {
            store: ControllerStore::open_existing(path)?,
            events: Vec::new(),
            bytes: 0,
            failed: false,
        })
    }

    pub fn check(&self) -> crate::Result<()> {
        if self.failed {
            Err("driver project feedback stopped after a storage or capacity failure".into())
        } else {
            Ok(())
        }
    }

    pub fn observe(&mut self, owner: u32, effects: &[HostEffect]) -> crate::Result<()> {
        self.check()?;
        let result = self.apply(owner, effects);
        if result.is_err() {
            // An observed Lua effect may already have reached another worker.
            // Never retry it, hide the failure, or accept subsequent writes.
            self.failed = true;
        }
        result
    }

    fn apply(&mut self, owner: u32, effects: &[HostEffect]) -> crate::Result<()> {
        let mut feedback = Vec::new();
        let mut bytes = 0usize;
        for effect in effects {
            let (device_id, variable_id, value) = match effect {
                HostEffect::VariableChanged {
                    device_id,
                    variable_id,
                    value,
                } => (*device_id, *variable_id, Some(value)),
                HostEffect::VariableDeleted {
                    device_id,
                    variable_id,
                } => (*device_id, *variable_id, None),
                // AddVariable declares runtime metadata. Its default must not
                // overwrite saved project values, and its type is not inferred.
                _ => continue,
            };
            if owner == 0 || device_id != owner || variable_id == 0 {
                return Err("driver variable feedback owner or identity is invalid".into());
            }
            bytes = bytes
                .saturating_add(std::mem::size_of::<VariableEvent>())
                .saturating_add(value.map_or(0, String::len));
            if feedback.len() >= MAX_EVENTS.saturating_sub(self.events.len())
                || bytes > MAX_BYTES.saturating_sub(self.bytes)
            {
                return Err("driver variable feedback capacity reached before commit".into());
            }
            let key = VariableKey {
                device_id: device_id.into(),
                variable_id: variable_id.into(),
            };
            feedback.push(match value {
                Some(value) => VariableFeedback::Set {
                    key,
                    value: value.clone(),
                },
                None => VariableFeedback::Remove { key },
            });
        }
        if feedback.is_empty() {
            return Ok(());
        }
        let events = self.store.apply_variable_feedback(&feedback)?;
        for event in &events {
            self.bytes += std::mem::size_of::<VariableEvent>()
                + match event {
                    VariableEvent::Changed { value, .. } => value.len(),
                    _ => 0,
                };
        }
        self.events.extend(events);
        Ok(())
    }

    /// Draining is allowed after failure so preceding committed events remain
    /// visible. The sticky failure is checked separately before new work.
    pub fn take_events(&mut self) -> Vec<VariableEvent> {
        self.bytes = 0;
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    mod common {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../c4-project/tests/common/mod.rs"
        ));
    }
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "c4-feedback-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            common::fixture(&path.join("project.db"));
            Self(path)
        }
        fn open(&self) -> DriverFeedback {
            DriverFeedback::open(&self.0.join("project.db")).unwrap()
        }
        fn value(&self) -> String {
            self.open()
                .store
                .variable(VariableKey {
                    device_id: 100001,
                    variable_id: 1,
                })
                .unwrap()
                .unwrap()
                .value
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn effect(value: &str) -> HostEffect {
        HostEffect::VariableChanged {
            device_id: 100001,
            variable_id: 1,
            value: value.into(),
        }
    }

    #[test]
    fn failed_observation_preserves_prior_commits_and_blocks_further_effects() {
        let scratch = Scratch::new();
        let mut feedback = scratch.open();
        feedback.observe(100001, &[effect("committed")]).unwrap();
        rusqlite::Connection::open(scratch.0.join("project.db")).unwrap().execute_batch(
            "CREATE TRIGGER reject_feedback BEFORE UPDATE ON variables BEGIN SELECT RAISE(ABORT,'synthetic refusal'); END;"
        ).unwrap();
        assert!(feedback.observe(100001, &[effect("refused")]).is_err());
        assert_eq!(scratch.value(), "committed");
        assert_eq!(feedback.take_events().len(), 1);
        assert!(feedback.check().is_err());
        assert!(feedback.observe(100001, &[effect("later")]).is_err());
        assert!(feedback.take_events().is_empty());
    }

    #[test]
    fn bounded_receipts_reject_before_commit_and_drain_does_not_clear_failure() {
        let scratch = Scratch::new();
        let mut feedback = scratch.open();
        feedback.observe(100001, &[effect("committed")]).unwrap();
        // Fill the byte budget without allocating a 32 MiB test payload.
        feedback.bytes = MAX_BYTES;
        assert!(
            feedback
                .observe(100001, &[effect("over capacity")])
                .is_err()
        );
        assert_eq!(scratch.value(), "committed");
        assert_eq!(feedback.take_events().len(), 1);
        assert!(feedback.check().is_err());
    }

    #[test]
    fn mismatched_worker_owner_cannot_mutate_another_devices_project_state() {
        let scratch = Scratch::new();
        let mut feedback = scratch.open();
        assert!(feedback.observe(10, &[effect("foreign")]).is_err());
        assert_eq!(scratch.value(), "before");
        assert!(feedback.take_events().is_empty());
    }
}
