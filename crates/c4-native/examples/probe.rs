//! Developer conformance client: executes an explicit worker/container profile.
//! The profile must use isolated local copies. No profile is enabled by default.
use c4_native::{
    CommandSpec, HostServices, NativeBindingClass, NativeBindingDefinition, NativeDriverReference,
    NativeError, NativeSession, NativeVariableDefinition, PersistenceReadOutcome, WorkerConfig,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Deserialize)]
struct ProfileCommand {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    environment: BTreeMap<String, String>,
}
impl From<ProfileCommand> for CommandSpec {
    fn from(value: ProfileCommand) -> Self {
        let mut command = CommandSpec::new(value.program);
        command.args = value.args.into_iter().map(Into::into).collect();
        command.environment = value
            .environment
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        command
    }
}
#[derive(Deserialize)]
struct Profile {
    command: ProfileCommand,
    cleanup: Option<ProfileCommand>,
    #[serde(default)]
    operation_timeout_ms: Option<u64>,
    #[serde(default)]
    mib_manager: bool,
    #[serde(default)]
    system_events: bool,
    #[serde(default)]
    variable_manager: bool,
    #[serde(default)]
    project_loading: bool,
    #[serde(default)]
    native_timers: bool,
    #[serde(default)]
    poll_after_initialize_ms: Option<u64>,
    #[serde(default)]
    emit_project_loaded: bool,
    #[serde(default)]
    get_items: bool,
    #[serde(default)]
    driver_manager: bool,
    #[serde(default)]
    probe_control_tag: bool,
    #[serde(default)]
    late_initialize: bool,
    #[serde(default)]
    project_service: bool,
}

type StateReadLog = std::sync::Arc<std::sync::Mutex<Vec<(u32, Vec<u8>, bool)>>>;
type ClassRegistry =
    std::sync::Arc<std::sync::Mutex<BTreeMap<(u32, u32), Vec<NativeBindingClass>>>>;
type AutoClassCollection = std::sync::Arc<std::sync::Mutex<BTreeSet<(u32, u32, Vec<u8>)>>>;

/// A real Rust state provider with an explicitly synthetic conformance dataset.
/// The bytes are fixture state, never hardcoded native driver callback results.
struct SyntheticState {
    state: BTreeMap<(u32, Vec<u8>), Vec<u8>>,
    drivers: std::sync::Arc<std::sync::Mutex<BTreeMap<u32, NativeDriverReference>>>,
    tracking: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
    reads: StateReadLog,
    bindings: std::sync::Arc<std::sync::Mutex<BTreeMap<(u32, u32), NativeBindingDefinition>>>,
    classes: ClassRegistry,
    auto_classes: AutoClassCollection,
    project_loading: std::sync::Arc<std::sync::atomic::AtomicBool>,
    variables: std::sync::Arc<std::sync::Mutex<BTreeMap<(u32, u32), NativeVariableDefinition>>>,
    project_types: BTreeMap<u32, u32>,
}
impl HostServices for SyntheticState {
    fn native_driver_ids(&mut self) -> Result<Vec<u32>, String> {
        Ok(self
            .drivers
            .lock()
            .map_err(|_| "native driver registry poisoned")?
            .keys()
            .copied()
            .collect())
    }
    fn items_by_control_tag(&mut self, _tag: &[u8]) -> Result<Vec<u32>, String> {
        if self.project_types.values().any(|kind| *kind == 7) {
            return Err("fixture protocol control tags are unavailable".into());
        }
        Ok(self
            .project_types
            .iter()
            .filter(|(_, kind)| **kind == 7)
            .map(|(id, _)| *id)
            .collect())
    }
    fn register_variable(&mut self, definition: NativeVariableDefinition) -> Result<i32, String> {
        let mut entries = self
            .variables
            .lock()
            .map_err(|_| "native variables lock poisoned")?;
        let identity = (definition.device_id, definition.variable_id);
        if let Some(existing) = entries.get(&identity) {
            if existing.name.eq_ignore_ascii_case(&definition.name) {
                return Ok(0);
            }
            return Err("native conflicting variable ID allocation is not recovered".into());
        }
        entries.insert(identity, definition);
        Ok(0)
    }
    fn persistence_read_outcome(
        &mut self,
        device: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<PersistenceReadOutcome, String> {
        if key == b"sql-null" && !encrypted {
            return Ok(PersistenceReadOutcome::Unchanged);
        }
        self.persistence_read(device, key, encrypted)
            .map(|value| match value {
                Some(value) => PersistenceReadOutcome::Value(value),
                None => PersistenceReadOutcome::Missing,
            })
    }
    fn persistence_write(
        &mut self,
        device: u32,
        key: &[u8],
        value: &[u8],
        encrypted: bool,
    ) -> Result<bool, String> {
        if encrypted {
            return Err("synthetic writer has no encryption codec".into());
        }
        self.state.insert((device, key.to_vec()), value.to_vec());
        Ok(true)
    }
    fn persistence_read(
        &mut self,
        device: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        self.reads
            .lock()
            .map_err(|_| "state request log poisoned")?
            .push((device, key.to_vec(), encrypted));
        if encrypted {
            return Err("encrypted driver state is not implemented".into());
        }
        if key == b"provider-error" {
            return Err("synthetic provider read failure".into());
        }
        Ok(self.state.get(&(device, key.into())).cloned())
    }
    fn track_native_driver(&mut self, device: u32) -> Result<NativeDriverReference, String> {
        self.tracking
            .lock()
            .map_err(|_| "driver registry lock poisoned")?
            .push(device);
        Ok(self
            .drivers
            .lock()
            .map_err(|_| "driver registry lock poisoned")?
            .get(&device)
            .copied()
            .unwrap_or(NativeDriverReference::Missing))
    }
    fn register_binding(&mut self, definition: NativeBindingDefinition) -> Result<i32, String> {
        if definition.name.is_empty() {
            return Ok(-1);
        }
        let mut bindings = self
            .bindings
            .lock()
            .map_err(|_| "binding registry lock poisoned")?;
        let identity = (definition.device_id, definition.binding_id);
        if let Some(existing) = bindings.get_mut(&identity) {
            existing.name = definition.name;
        } else {
            bindings.insert(identity, definition);
        }
        Ok(0)
    }
    fn add_binding_class(&mut self, definition: NativeBindingClass) -> Result<i32, String> {
        if definition.name.is_empty() {
            return Ok(-1);
        }
        let identity = (definition.device_id, definition.binding_id);
        let binding = self
            .bindings
            .lock()
            .map_err(|_| "binding registry lock poisoned")?
            .get(&identity)
            .cloned();
        let Some(binding) = binding else {
            return Ok(-1);
        };
        let mut classes = self
            .classes
            .lock()
            .map_err(|_| "class registry lock poisoned")?;
        let entries = classes.entry(identity).or_default();
        if let Some(existing) = entries
            .iter_mut()
            .find(|entry| entry.name == definition.name)
        {
            existing.auto_bind = definition.auto_bind;
            return Ok(0);
        }
        if definition.auto_bind && !binding.auto_bind_key.is_empty() {
            return Err("nonempty auto-key peer matching is not implemented".into());
        }
        if definition.auto_bind {
            self.auto_classes
                .lock()
                .map_err(|_| "auto class collection poisoned")?
                .insert((
                    definition.device_id,
                    definition.binding_id,
                    definition.name.clone(),
                ));
        }
        entries.push(definition);
        Ok(0)
    }
    fn project_item_exists(&mut self, device: u32) -> Result<bool, String> {
        Ok(self
            .drivers
            .lock()
            .map_err(|_| "driver registry lock poisoned")?
            .contains_key(&device))
    }
    fn project_loading(&mut self) -> Result<bool, String> {
        Ok(self
            .project_loading
            .load(std::sync::atomic::Ordering::Acquire))
    }
    fn lua_agent_items(&mut self) -> Result<Vec<c4_native::NativeProjectItem>, String> {
        if self.project_types.values().any(|item_type| *item_type == 9) {
            return Err("synthetic fixture has no loaded Lua-agent tag provider".into());
        }
        Ok(Vec::new())
    }
    fn project_item_subtree_ids(&mut self, device: u32) -> Result<Vec<u32>, String> {
        if device == 301 && self.project_types.contains_key(&device) {
            return Ok(vec![device]);
        }
        Err("synthetic fixture subtree is not defined for that identity".into())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if !(3..=5).contains(&args.len()) {
        return Err("usage: probe <worker-profile.json> <module.c4l> [persistence]".into());
    }
    let profile: Profile = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let mut config = WorkerConfig::new(profile.command.into());
    config.cleanup = profile.cleanup.map(Into::into);
    config.operation_timeout = Duration::from_millis(
        profile
            .operation_timeout_ms
            .unwrap_or(15000)
            .clamp(1, 60000),
    );
    let mut persistence_checks = Vec::new();
    let project_loading =
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(profile.project_loading));
    let variables = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let tracking = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let reads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let driver_registry = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let binding_registry = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let class_registry = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let auto_classes = std::sync::Arc::new(std::sync::Mutex::new(BTreeSet::new()));
    let mut session = if args.len() >= 4 {
        if args[3] != "persistence"
            && args[3] != "persistence-unsupported"
            && args[3] != "room-context"
            && args[3] != "room-bindings"
        {
            return Err("unknown probe mode".into());
        }
        let expected = vec![0, 255, 38, 60, 10, 13, 0, 128];
        let state = SyntheticState {
            state: BTreeMap::from([
                ((205, b"[:default:]".to_vec()), expected.clone()),
                ((206, b"empty".to_vec()), Vec::new()),
                ((208, vec![255, 0, 128]), vec![0, 1, 255]),
            ]),
            drivers: std::sync::Arc::clone(&driver_registry),
            tracking: std::sync::Arc::clone(&tracking),
            reads: std::sync::Arc::clone(&reads),
            bindings: std::sync::Arc::clone(&binding_registry),
            classes: std::sync::Arc::clone(&class_registry),
            auto_classes: std::sync::Arc::clone(&auto_classes),
            project_loading: std::sync::Arc::clone(&project_loading),
            variables: std::sync::Arc::clone(&variables),
            project_types: BTreeMap::from([(1, 1), (2, 2), (3, 3), (4, 4), (301, 8)]),
        };
        let mut session = NativeSession::spawn_with_services(config, Box::new(state))?;
        if args[3] == "persistence-unsupported" {
            match session.probe_unsupported_persistence_slot(4) {
                Err(NativeError::UnsupportedService { service, slot })
                    if service == "Persistence" && slot == 4 =>
                {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(
                            &json!({"schema":1,"original_director_used":false,
                        "native_service_error":{"service":service,"slot":slot},"worker_terminated":true,
                        "full_native_driver_compatibility":false})
                        )?
                    );
                    return Ok(());
                }
                other => {
                    return Err(
                        format!("unexpected unsupported native slot result: {other:?}").into(),
                    );
                }
            }
        }
        for (device, key, expected) in [
            (205, "[:default:]", Some(expected)),
            (206, "empty", Some(Vec::new())),
            (207, "absent", None),
        ] {
            let actual = session.probe_persistence_read(device, key)?;
            if actual != expected {
                return Err("native persistence ABI bytes/presence mismatch".into());
            }
            persistence_checks.push(
                json!({"device_id":device,"key":key,"present":actual.is_some(),"bytes":actual}),
            );
        }
        let binary = session.probe_persistence_read_bytes(208, &[255, 0, 128])?;
        if binary != Some(vec![0, 1, 255]) {
            return Err("native persistence binary key mismatch".into());
        }
        persistence_checks.push(json!({"device_id":208,"key_hex":"ff0080","bytes":binary}));
        let seeded =
            session.probe_persistence_read_into_bytes(208, b"sql-null", false, &[0, 255, 128])?;
        if !seeded.present || seeded.output != [0, 255, 128] {
            return Err("SQL NULL read changed caller output".into());
        }
        let empty =
            session.probe_persistence_read_into_bytes(206, b"empty", false, &[0, 255, 128])?;
        let absent =
            session.probe_persistence_read_into_bytes(207, b"absent", false, &[0, 255, 128])?;
        if !empty.present
            || !empty.output.is_empty()
            || absent.present
            || absent.output != [0, 255, 128]
        {
            return Err("seeded empty/absent read mismatch".into());
        }
        persistence_checks.push(json!({"sql_null_preserves_output":true,"empty_present_replaces_output":true,"absent_preserves_output_and_returns_false":true}));
        match session.probe_persistence_read(205, "provider-error") {
            Err(NativeError::Operation(message))
                if message == "host persistence provider: synthetic provider read failure" =>
            {
                persistence_checks.push(json!({"provider_error_preserved":true}))
            }
            other => return Err(format!("unexpected provider error result: {other:?}").into()),
        }
        for (device, key, value) in [
            (205, b"[:default:]".as_slice(), [0, 255, 128, 65].as_slice()),
            (u32::MAX, [0, 255, 128].as_slice(), b"".as_slice()),
        ] {
            if !session.probe_persistence_write(device, key, value, false)?
                || session
                    .probe_persistence_read_bytes(device, key)?
                    .as_deref()
                    != Some(value)
            {
                return Err("native persistence writer ABI bytes/presence mismatch".into());
            }
            persistence_checks.push(json!({"write_round_trip":true,"device_id":device,"key_bytes":key.len(),"value_bytes":value.len()}));
        }
        match session.probe_persistence_write(205, b"encrypted", b"unchanged", true) {
            Err(NativeError::Operation(message))
                if message
                    == "host persistence writer: synthetic writer has no encryption codec" =>
            {
                persistence_checks.push(json!({"write_provider_error_preserved":true}));
            }
            other => return Err(format!("unexpected writer provider result: {other:?}").into()),
        }
        if args[3] == "room-context" || args[3] == "room-bindings" {
            session.enable_director_context()?;
        }
        if args[3] == "room-bindings" {
            session.enable_binding_manager()?;
        }
        session
    } else {
        NativeSession::spawn(config)?
    };
    if profile.get_items {
        session.enable_get_items()?;
    }
    if profile.driver_manager {
        session.enable_driver_manager()?;
    }
    if profile.project_service {
        session.enable_project_service()?;
    }
    if profile.native_timers {
        session.enable_native_timers()?;
    }
    if profile.variable_manager {
        session.enable_variable_manager()?;
    }
    if profile.system_events {
        session.enable_system_events()?;
    }
    if profile.mib_manager {
        session.enable_mib_manager()?;
    }
    let report = session.load(args[2].to_str().ok_or("invalid module name")?)?;
    let queries = session.events().to_vec();
    let driver_type = session.get_driver_type()?;
    let mut tracking_checks = Vec::new();
    if args.len() >= 4 && (args[3] == "room-context" || args[3] == "room-bindings") {
        driver_registry
            .lock()
            .map_err(|_| "driver registry lock poisoned")?
            .insert(205, NativeDriverReference::CurrentDriver);
        for device in [205, 205, 999] {
            let actual = session.probe_driver_tracking(device)?;
            if !actual.context_matches || actual.weak_entries != 1 || actual.live_entries != 1 {
                return Err("native driver weak tracking graph mismatch".into());
            }
            tracking_checks.push(json!({"device_id":device,"native":actual}));
        }
    }
    if args.len() == 5 {
        if args[3] != "room-context" && args[3] != "room-bindings" {
            return Err("Initialize probe needs room-context profile".into());
        }
        let xml = std::fs::read(&args[4])?;
        let before = reads
            .lock()
            .map_err(|_| "state request log poisoned")?
            .len();
        {
            let mut registry = driver_registry
                .lock()
                .map_err(|_| "driver registry lock poisoned")?;
            registry.clear();
            registry.insert(301, NativeDriverReference::CurrentDriver);
        }
        let attempted = session.probe_initialize_with_xml(301, &xml);
        let returned = attempted.is_ok();
        let initialized = attempted
            .as_ref()
            .is_ok_and(|attempt| attempt.native_result == 0);
        let mut initialize_events = session.take_events();
        let outcome = match attempted {
            Ok(attempt) => json!({"callback_returned":true,"attempt":attempt}),
            Err(error) => json!({"callback_returned":false,"error":error.to_string()}),
        };
        let late_initialize = if initialized && profile.late_initialize {
            Some(session.late_initialize().map_err(|error| error.to_string()))
        } else {
            None
        };
        initialize_events.extend(session.take_events());
        let control_tag = if initialized && profile.probe_control_tag {
            Some(
                session
                    .probe_control_tag()
                    .map(|value| json!({"bytes":value,"utf8":std::str::from_utf8(&value).ok()}))
                    .map_err(|error| error.to_string()),
            )
        } else {
            None
        };
        initialize_events.extend(session.take_events());
        let mut project_loaded = None;
        if initialized && profile.emit_project_loaded {
            project_loading.store(false, std::sync::atomic::Ordering::Release);
            project_loaded = Some(
                session
                    .queue_project_loaded()
                    .map(|bytes| json!({"response_xml":String::from_utf8_lossy(&bytes)}))
                    .map_err(|e| e.to_string()),
            );
            initialize_events.extend(session.take_events());
        }
        let mut polls = Vec::new();
        let mut remaining = profile.poll_after_initialize_ms.unwrap_or(0).min(10000);
        if initialized && profile.emit_project_loaded && remaining == 0 {
            remaining = 1;
        }
        if initialized {
            while remaining > 0 {
                let chunk = remaining.min(1000);
                let result = session.poll(Duration::from_millis(chunk));
                initialize_events.extend(session.take_events());
                match result {Ok(value)=>polls.push(json!({"ok":true,"handlers":value.handlers,"timer_callbacks":value.timer_callbacks,"active_timers":value.active_timers})),Err(error)=>{polls.push(json!({"ok":false,"error":error.to_string()}));break;}}
                remaining -= chunk;
            }
        }
        let release = if returned {
            session
                .shutdown()
                .map(|()| session.shutdown_report().cloned())
                .map_err(|e| e.to_string())
        } else {
            Err("native callback failed; Release was not completed".into())
        };
        let native_reads =
            reads.lock().map_err(|_| "state request log poisoned")?[before..].to_vec();
        let native_stderr = session.stderr();
        if let Some(directory) = std::path::Path::new(&args[1]).parent() {
            std::fs::write(directory.join("capture/native.stderr.log"), &native_stderr)?;
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"schema":1,"original_director_used":false,
            "factory":report,"driver_type":driver_type,"initialize_probe":outcome,
            "native_initialize_state_reads":native_reads,"native_release":release,"stderr_bytes":native_stderr.len(),
            "native_service_events":initialize_events,"native_polls":polls,"project_loaded":project_loaded,"actual_control_tag":control_tag,"late_initialize":late_initialize,
            "runtime_variables":variables.lock().map_err(|_|"native variables lock poisoned")?.values().cloned().collect::<Vec<_>>(),
            "registered_bindings":binding_registry.lock().map_err(|_|"binding registry lock poisoned")?.values().cloned().collect::<Vec<_>>(),
            "registered_classes":class_registry.lock().map_err(|_|"class registry lock poisoned")?.values().flatten().cloned().collect::<Vec<_>>(),
            "auto_class_collection":auto_classes.lock().map_err(|_|"auto class collection poisoned")?.iter().cloned().collect::<Vec<_>>(),
            "full_native_driver_compatibility":false}))?
        );
        return Ok(());
    }
    let initialize_error = match session.initialize() {
        Err(NativeError::LifecycleUnavailable(value)) if value == report => {
            "native lifecycle services unavailable"
        }
        other => return Err(format!("unexpected Initialize outcome: {other:?}").into()),
    };
    session.shutdown()?;
    if !tracking_checks.is_empty() {
        let report = session
            .shutdown_report()
            .ok_or("missing native shutdown report")?;
        if report.release_remaining != Some(0)
            || report.tracked_weak_entries != Some(1)
            || report.tracked_live_entries != Some(0)
        {
            return Err("native callback Release did not expire its tracked weak reference".into());
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"schema":1,"original_director_used":false,
        "initialization":report,"service_query_events":queries,"driver_type":driver_type,
        "initialize_error":initialize_error,"shutdown":"native Release completed and process exited successfully",
        "persistence_adapter":persistence_checks,
        "driver_tracking_requests":tracking.lock().map_err(|_|"driver registry lock poisoned")?.clone(),
        "native_driver_tracking":tracking_checks,
        "native_shutdown":session.shutdown_report(),
        "stderr_bytes":session.stderr().len(),"full_native_driver_compatibility":false}))?
    );
    Ok(())
}
