//! Explicit native worker launch profiles. Configuration is local operator input;
//! it is never accepted as a network command or an executable package field.
use crate::native_registry::{NativeContext, SharedRegistry};
use c4_native::{CommandSpec, NativeSession, WorkerConfig};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostCommand {
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub inherit_environment: bool,
}
impl HostCommand {
    fn spec(&self) -> CommandSpec {
        let mut spec = CommandSpec::new(&self.program);
        spec.args = self.args.iter().map(Into::into).collect();
        spec.environment = self
            .environment
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        spec.clear_environment = !self.inherit_environment;
        spec
    }
    fn resolve(&mut self, base: &Path) {
        if self.program.is_relative() && self.program.components().count() > 1 {
            self.program = base.join(&self.program);
        }
    }
}
fn default_timeout() -> u64 {
    5000
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeHostConfig {
    pub command: HostCommand,
    #[serde(default)]
    pub cleanup: Option<HostCommand>,
    #[serde(default = "default_timeout")]
    pub operation_timeout_ms: u64,
    #[serde(default)]
    pub state_database: Option<PathBuf>,
    #[serde(default)]
    pub project_database: Option<PathBuf>,
    /// Allow Persistence slot6 to update this explicitly chosen working copy.
    /// Existing profiles stay read-only by default.
    #[serde(default)]
    pub state_writes: bool,
    #[serde(default)]
    pub legacy_aes_key_path: Option<PathBuf>,
    /// Enable the Director io_context and native-object lookup slots.
    #[serde(default)]
    pub director_context: bool,
    /// Enable runtime descriptor registration slots.
    #[serde(default)]
    pub binding_manager: bool,
    #[serde(default)]
    pub mib_manager: bool,
    #[serde(default)]
    pub system_events: bool,
    /// Retain runtime variable declarations and genuine callbacks.
    /// This does not enable native variable-change delivery or user-variable SQL.
    #[serde(default)]
    pub variable_manager: bool,
    #[serde(default)]
    pub get_items: bool,
    #[serde(default)]
    pub driver_manager: bool,
    /// Project/ISystemItem queries; requires the real Director facet.
    #[serde(default)]
    pub project_service: bool,
    /// Enable the steady timer ABI on the actual worker io_context.
    #[serde(default)]
    pub native_timers: bool,
}
impl NativeHostConfig {
    /// Shared admission checks for configuration and actual worker launch.
    pub fn validate(&self) -> crate::Result<()> {
        if !(1..=30000).contains(&self.operation_timeout_ms) {
            return Err("native operation timeout must be 1..30000ms".into());
        }
        if self.native_timers && !self.director_context {
            return Err("native_timers requires director_context".into());
        }
        if self.project_service && !self.director_context {
            return Err("project_service requires director_context".into());
        }
        if self.state_writes && self.state_database.is_none() {
            return Err(
                "native state_writes requires an explicit state_database working copy".into(),
            );
        }
        Ok(())
    }

    pub fn resolve(&mut self, base: &Path) {
        if let Some(path) = self.project_database.as_mut()
            && path.is_relative()
        {
            *path = base.join(&*path)
        }
        self.command.resolve(base);
        if let Some(path) = self.legacy_aes_key_path.as_mut()
            && path.is_relative()
        {
            *path = base.join(&*path);
        }
        if let Some(path) = self.state_database.as_mut()
            && path.is_relative()
        {
            *path = base.join(&*path);
        }
        if let Some(cleanup) = &mut self.cleanup {
            cleanup.resolve(base);
        }
    }
    pub fn spawn(&self) -> crate::Result<NativeSession> {
        self.spawn_in_registry(crate::native_registry::registry())
            .map(|(session, _)| session)
    }
    pub fn spawn_in_registry(
        &self,
        registry: SharedRegistry,
    ) -> crate::Result<(NativeSession, NativeContext)> {
        self.validate()?;
        let mut config = WorkerConfig::new(self.command.spec());
        config.cleanup = self.cleanup.as_ref().map(HostCommand::spec);
        config.operation_timeout = Duration::from_millis(self.operation_timeout_ms);
        let project = self
            .project_database
            .as_ref()
            .map(c4_project::NativeProjectStore::open_existing)
            .transpose()?;
        if let Some(project) = &project {
            crate::native_registry::seed_project_index_if_absent(&registry, project)?;
        }
        let context = NativeContext::new(registry)?;
        let store = self
            .state_database
            .as_ref()
            .map(|path| {
                let limits = c4_project::StateReadLimits {
                    max_key_bytes: 64 * 1024,
                    max_value_bytes: 1024 * 1024 - 1,
                };
                if self.state_writes {
                    c4_project::DriverStateStore::open_working(path, limits)
                } else {
                    c4_project::DriverStateStore::open_existing_with_limits(path, limits)
                }
            })
            .transpose()?;
        let mut session = NativeSession::spawn_with_services(
            config,
            Box::new(StateServices {
                store,
                legacy_key: self.legacy_aes_key_path.clone(),
                codec: None,
                context: context.clone(),
                state_writes: self.state_writes,
                project,
            }),
        )?;
        if self.director_context {
            session.enable_director_context()?;
        }
        if self.project_service {
            session.enable_project_service()?;
        }
        if self.get_items {
            session.enable_get_items()?;
        }
        if self.driver_manager {
            session.enable_driver_manager()?;
        }
        if self.binding_manager {
            session.enable_binding_manager()?;
        }
        if self.mib_manager {
            session.enable_mib_manager()?;
        }
        if self.system_events {
            session.enable_system_events()?;
        }
        if self.variable_manager {
            session.enable_variable_manager()?;
        }
        if self.native_timers {
            session.enable_native_timers()?;
        }
        Ok((session, context))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeDriverSpec {
    pub module: String,
    pub host: NativeHostConfig,
    /// Explicit diagnostic mode. It does not claim native lifecycle readiness.
    #[serde(default)]
    pub factory_only: bool,
    /// Explicitly invoke slot26 only after every driver Init phase.
    /// This remains opt-in until the driver's later service dependencies exist.
    #[serde(default)]
    pub late_initialize: bool,
    /// Explicit public driver descriptor for the native Initialize ABI.
    #[serde(default)]
    pub descriptor: Option<PathBuf>,
}
impl NativeDriverSpec {
    pub fn resolve(&mut self, base: &Path) {
        self.host.resolve(base);
        if let Some(path) = &mut self.descriptor
            && path.is_relative()
        {
            *path = base.join(&*path);
        }
    }
    /// Read-only validation: no worker, service, callback, socket or state write.
    pub fn validate_descriptor(&self) -> crate::Result<()> {
        self.host.validate()?;
        if self.late_initialize && self.factory_only {
            return Err("native late_initialize requires a fully initialized driver".into());
        }
        if self.descriptor.is_some() || !self.factory_only {
            self.descriptor_bytes()?;
        }
        Ok(())
    }
    pub fn descriptor_bytes(&self) -> crate::Result<Vec<u8>> {
        let path=self.descriptor.as_ref().ok_or("native Initialize requires an explicit descriptor; use factory_only for factory diagnostics")?;
        if !std::fs::metadata(path)?.is_file() {
            return Err("native descriptor must be a regular file".into());
        }
        let bytes = crate::read_bounded(path, (1 << 20) - 4)?;
        let xml = std::str::from_utf8(&bytes).map_err(|_| "native descriptor must be UTF-8 XML")?;
        c4_drivers::DriverPackage::from_xml(xml, c4_drivers::PackageLimits::default())?;
        Ok(bytes)
    }
}

struct StateServices {
    store: Option<c4_project::DriverStateStore>,
    legacy_key: Option<PathBuf>,
    codec: Option<c4_crypto::LegacyAesCodec>,
    context: NativeContext,
    state_writes: bool,
    project: Option<c4_project::NativeProjectStore>,
}
fn c_bytes(value: &[u8]) -> &[u8] {
    &value[..value
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(value.len())]
}
impl StateServices {
    fn writable_store(&mut self) -> Result<&mut c4_project::DriverStateStore, String> {
        if !self.state_writes {
            return Err("Native state mutations require state_writes on a working copy".into());
        }
        self.store
            .as_mut()
            .ok_or_else(|| "Native driver state storage is not configured".into())
    }
}
impl c4_native::HostServices for StateServices {
    fn lua_agent_items(&mut self) -> Result<Vec<c4_native::NativeProjectItem>, String> {
        self.context.lua_agent_items()
    }
    fn project_item_subtree_ids(&mut self, id: u32) -> Result<Vec<u32>, String> {
        self.context.project_item_subtree_ids(id)
    }
    fn din_rail_arc_fault(&mut self) -> Result<bool, String> {
        self.project.as_ref().map_or(Ok(false), |p| {
            p.din_rail_arc_fault()
                .map_err(|_| "Native project arc-fault read failed".into())
        })
    }
    fn keycap_finish(&mut self) -> Result<i32, String> {
        self.project.as_ref().map_or(Ok(0), |p| {
            p.keycap_finish()
                .map_err(|_| "Native project keycap read failed".into())
        })
    }
    fn keypad_color(&mut self, index: u32) -> Result<Vec<u8>, String> {
        self.project.as_ref().map_or_else(
            || {
                Ok(match index {
                    0 | 3 | 4 => b"0000ff".to_vec(),
                    1 | 2 | 5 => b"000000".to_vec(),
                    _ => Vec::new(),
                })
            },
            |p| {
                p.keypad_color(index)
                    .map_err(|_| "Native project keypad-color read failed".into())
            },
        )
    }
    fn items_by_control_tag(&mut self, tag: &[u8]) -> Result<Vec<u32>, String> {
        self.context.items_by_control_tag(tag, None)
    }
    fn native_driver_ids(&mut self) -> Result<Vec<u32>, String> {
        self.context.native_driver_ids()
    }
    fn persistence_delete(&mut self, device_id: u32, key: &[u8]) -> Result<bool, String> {
        self.writable_store()?
            .delete(device_id, c_bytes(key))
            .map_err(
                |_| "Native driver state delete failed; select state_writes on a working copy",
            )?;
        Ok(true)
    }
    fn persistence_clear(&mut self, device_id: u32) -> Result<bool, String> {
        let store = self.writable_store()?;
        let keys = store
            .list_keys_with_limits(device_id, c4_project::StateListLimits::default())
            .map_err(|_| "Native driver state enumeration failed")?;

        let keys: std::collections::BTreeSet<Vec<u8>> = keys
            .iter()
            .map(|key| c_bytes(key).to_vec())
            .filter(|key| key.as_slice() != b"[:default:]")
            .collect();
        let keys: Vec<_> = keys.into_iter().collect();
        for batch in keys.chunks(10_000) {
            let operations: Vec<_> = batch
                .iter()
                .map(|key| c4_project::StateMutation::Delete { device_id, key })
                .collect();
            store
                .apply(&operations)
                .map_err(|_| "Native driver state clear failed after submitting deletes")?;
        }
        Ok(true)
    }
    fn persistence_write(
        &mut self,
        device_id: u32,
        key: &[u8],
        value: &[u8],
        encrypted: bool,
    ) -> Result<bool, String> {
        if !self.state_writes {
            return Err("Native state mutations require state_writes on a working copy".into());
        }
        // Encode fully before starting a database transaction. A credential,
        // envelope or bounds error therefore cannot replace committed state.
        let stored = if encrypted {
            if value.is_empty() {
                return Ok(false);
            }
            if self.codec.is_none() {
                let path = self
                    .legacy_key
                    .as_ref()
                    .ok_or("Encrypted native state requires an explicitly provisioned AES key")?;
                self.codec = Some(
                    c4_crypto::LegacyAesCodec::from_key_file(path)
                        .map_err(|_| "Native state AES credential could not be loaded")?,
                );
            }
            self.codec
                .as_ref()
                .expect("initialized codec")
                .encrypt(value, 1024 * 1024 - 1)
                .map_err(|_| "Native encrypted state exceeds the supported bounds")?
                // Native slot6 trims C-locale whitespace from the AES envelope
                // before its raw writer. Internal Base64 line breaks survive.
                .trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
                .as_bytes()
                .to_vec()
        } else {
            value.to_vec()
        };
        self.store
            .as_mut()
            .ok_or("Native driver state storage is not configured")?
            .write(device_id, c_bytes(key), c_bytes(&stored))
            .map_err(
                |_| "Native driver state write failed; select state_writes on a working copy",
            )?;
        Ok(true)
    }
    fn persistence_read(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        match self.persistence_read_outcome(device_id, key, encrypted)? {
            c4_native::PersistenceReadOutcome::Missing => Ok(None),
            c4_native::PersistenceReadOutcome::Value(value) => Ok(Some(value)),
            c4_native::PersistenceReadOutcome::Unchanged => {
                Err("Native NULL state requires the output-preserving ABI".into())
            }
        }
    }
    fn persistence_read_outcome(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<c4_native::PersistenceReadOutcome, String> {
        use c4_native::PersistenceReadOutcome as Outcome;
        let stored = self
            .store
            .as_ref()
            .ok_or("Native driver state storage is not configured")?
            .read_as_sqlite_text(device_id, c_bytes(key))
            .map_err(|_| "Native driver state storage read failed".to_owned())?;

        let stored = match stored {
            c4_project::StateRead::Missing => return Ok(Outcome::Missing),
            c4_project::StateRead::Null => {
                return Ok(if encrypted {
                    Outcome::Missing
                } else {
                    Outcome::Unchanged
                });
            }
            c4_project::StateRead::Text(value) => value,
        };
        let stored = {
            let mut value = stored;
            value.truncate(c_bytes(&value).len());
            value
        };
        if !encrypted {
            return Ok(Outcome::Value(stored));
        }
        if self.codec.is_none() {
            let path = self
                .legacy_key
                .as_ref()
                .ok_or("Encrypted native state requires an explicitly provisioned AES key")?;
            self.codec = Some(
                c4_crypto::LegacyAesCodec::from_key_file(path)
                    .map_err(|_| "Native state AES credential could not be loaded")?,
            );
        }
        match self
            .codec
            .as_ref()
            .expect("initialized codec")
            .decrypt(&stored, 1024 * 1024 - 1)
        {
            Ok(value) => Ok(Outcome::Value(value.to_vec())),
            Err(
                c4_crypto::LegacyAesError::EmptyInput | c4_crypto::LegacyAesError::InvalidEnvelope,
            ) => Ok(Outcome::Missing),
            Err(_) => Err("Native encrypted state exceeds the supported bounds".into()),
        }
    }
    fn track_native_driver(
        &mut self,
        device_id: u32,
    ) -> Result<c4_native::NativeDriverReference, String> {
        self.context.track(device_id)
    }
    fn register_binding(
        &mut self,
        definition: c4_native::NativeBindingDefinition,
    ) -> Result<i32, String> {
        self.context.binding(definition)
    }
    fn add_binding_class(
        &mut self,
        definition: c4_native::NativeBindingClass,
    ) -> Result<i32, String> {
        self.context.binding_class(definition)
    }
    fn project_loading(&mut self) -> Result<bool, String> {
        self.context.project_loading()
    }
    fn project_item_exists(&mut self, device_id: u32) -> Result<bool, String> {
        self.context.project_item_exists(device_id)
    }
    fn register_variable(
        &mut self,
        definition: c4_native::NativeVariableDefinition,
    ) -> Result<i32, String> {
        self.context.variable(definition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "c4-native-descriptor-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn spec(value: serde_json::Value) -> NativeDriverSpec {
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn descriptor_validation_is_read_only_bounded_and_does_not_launch_the_worker() {
        let scratch = Scratch::new();
        let path = scratch.0.join("descriptor.c4i");
        let bytes = b"<devicedata><name>Synthetic</name></devicedata>";
        std::fs::write(&path, bytes).unwrap();
        let mut native = spec(
            serde_json::json!({"module":"roomdevice.c4l","host":{"command":{"program":"/unavailable/never-run"}},"descriptor":"descriptor.c4i"}),
        );
        native.resolve(&scratch.0);
        native.validate_descriptor().unwrap();
        assert_eq!(native.descriptor.as_ref(), Some(&path));
        assert_eq!(native.descriptor_bytes().unwrap(), bytes);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
        std::fs::write(&path, "<broken").unwrap();
        assert!(native.validate_descriptor().is_err());
        std::fs::write(&path, vec![b'x'; 1 << 20]).unwrap();
        assert!(native.validate_descriptor().is_err());
        native.descriptor = Some(scratch.0.clone());
        assert!(native.validate_descriptor().is_err());
    }
    #[test]
    fn normal_native_spec_requires_a_descriptor_and_timer_context() {
        let mut native = spec(
            serde_json::json!({"module":"roomdevice.c4l","host":{"command":{"program":"/unavailable/never-run"}}}),
        );
        assert!(native.validate_descriptor().is_err());
        native.factory_only = true;
        native.validate_descriptor().unwrap();
        native.host.native_timers = true;
        assert!(native.validate_descriptor().is_err());
        native.host.director_context = true;
        native.validate_descriptor().unwrap();
        assert!(!native.late_initialize);
        native.late_initialize = true;
        assert!(native.validate_descriptor().is_err());
    }
    #[test]
    fn project_callbacks_retain_shared_initial_order_and_ignore_later_sql_rereads() {
        use c4_native::HostServices;
        use c4_project::NativeProjectNode;
        let scratch = Scratch::new();
        let path = scratch.0.join("project.db");
        let sql = rusqlite::Connection::open(&path).unwrap();
        sql.execute_batch(include_str!("../../../tools/tests/fixtures/project-v4.sql"))
            .unwrap();
        sql.execute_batch("INSERT INTO items(id,parent_id,name,type,position) VALUES(1,0,'Root',1,0),(3,1,'First',7,100),(9,1,'Second',7,-10)").unwrap();
        let project = c4_project::NativeProjectStore::open_existing(&path).unwrap();
        let registry = crate::native_registry::registry();
        crate::native_registry::seed_project_index_if_absent(&registry, &project).unwrap();
        let context = NativeContext::new(registry.clone()).unwrap();
        let mut services = StateServices {
            store: None,
            legacy_key: None,
            codec: None,
            context,
            state_writes: false,
            project: Some(project),
        };
        assert_eq!(services.items_by_control_tag(b"").unwrap(), [3, 9]);

        // Canonical controller state is authoritative; a later host-profile
        // source must not replace its order, and callbacks must not reread SQL.
        let native_index = c4_project::NativeProjectIndex::from_load_order([
            NativeProjectNode {
                id: 1,
                parent_id: 0,
                item_type: 1,
            },
            NativeProjectNode {
                id: 9,
                parent_id: 1,
                item_type: 7,
            },
            NativeProjectNode {
                id: 3,
                parent_id: 1,
                item_type: 7,
            },
        ])
        .unwrap();
        crate::native_registry::set_project_index(&registry, native_index).unwrap();
        crate::native_registry::seed_project_index_if_absent(
            &registry,
            services.project.as_ref().unwrap(),
        )
        .unwrap();
        sql.execute("DELETE FROM items WHERE id=9", []).unwrap();
        assert_eq!(services.items_by_control_tag(b"").unwrap(), [9, 3]);
        assert!(services.project_item_exists(9).unwrap());
    }
}
