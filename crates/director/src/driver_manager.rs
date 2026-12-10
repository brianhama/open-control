//! Server-owned supervised driver instances and explicit effect observations.
use c4_drivers::{DriverPackage, DriverRouter, PackageLimits, RuntimeConfig, WorkerLimits};
use c4_protocol::device_command::DeviceCommand;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DRIVER_COMMANDS: &[&str] = &["SendToDevice", "GetProjectC4i"];
// This admission bound is local policy, not a Director limit.
const MAX_CONFIGURED_DRIVERS: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverSpec {
    pub device_id: u32,
    #[serde(default)]
    pub package: PathBuf,
    #[serde(default)]
    pub native: Option<crate::native_host::NativeDriverSpec>,
    #[serde(default)]
    pub runtime: RuntimeConfig,
}
struct Journal {
    file: File,
    bytes: usize,
}
impl Journal {
    fn append(&mut self, record: &impl Serialize) -> crate::Result<()> {
        // A worker response is bounded at2MiB. The diagnostic journal is finite.
        let mut bytes = serde_json::to_vec(record)?;
        bytes.push(b'\n');
        if bytes.len() > 64 * 1024 * 1024usize - self.bytes {
            return Err("driver effect journal capacity reached".into());
        }
        self.file.write_all(&bytes)?;
        self.file.flush()?;
        self.bytes += bytes.len();
        Ok(())
    }
}
pub struct DriverManager {
    drivers: DriverRouter,
    native: BTreeMap<u32, NativeInstance>,
    native_registry: crate::native_registry::SharedRegistry,
    journal: Option<Journal>,
    feedback: Option<crate::driver_feedback::DriverFeedback>,
    manifests: BTreeMap<String, String>,
}
struct NativeInstance {
    execution: Option<NativeExecution>,
    initialized: bool,
    late_initialize: bool,
    director_context: bool,
    system_events: bool,
    shutdown_wait: Duration,
    fault_reported: bool,
}
struct DirectNative {
    session: Option<c4_native::NativeSession>,
    _registration: Option<crate::native_registry::NativeRegistration>,
    release_attempted: bool,
}
impl DirectNative {
    fn session(&mut self) -> &mut c4_native::NativeSession {
        self.session
            .as_mut()
            .expect("direct native session before ownership transfer")
    }
    fn release(&mut self) -> Result<(), c4_native::NativeError> {
        self.release_attempted = true;
        self.session().shutdown()
    }
}
impl Drop for DirectNative {
    fn drop(&mut self) {
        if !self.release_attempted && self.session.is_some() {
            let _ = self.release();
        }
        // Session fields drop before the registration guard. Even a failed
        // startup retains its real identity through Release and process cleanup.
    }
}
enum NativeExecution {
    Direct(Box<DirectNative>),
    Running(crate::native_runtime::NativeRuntime),
}
impl NativeInstance {
    fn direct_session(&mut self) -> crate::Result<&mut c4_native::NativeSession> {
        match self.execution.as_mut() {
            Some(NativeExecution::Direct(owner)) => Ok(owner.session()),
            _ => Err("native session already belongs to its runtime owner".into()),
        }
    }
    fn start_runtime(&mut self) -> crate::Result<()> {
        if !self.initialized || !self.director_context {
            return Ok(());
        }
        let Some(NativeExecution::Direct(mut owner)) = self.execution.take() else {
            return Err("native runtime ownership was already transferred".into());
        };
        let registration = owner
            ._registration
            .take()
            .ok_or("native runtime has no registered owner")?;
        let session = owner
            .session
            .take()
            .ok_or("native runtime has no owned session")?;
        let runtime = crate::native_runtime::NativeRuntime::spawn(
            session,
            registration,
            crate::native_runtime::DEFAULT_POLL_INTERVAL,
        )?;
        self.execution = Some(NativeExecution::Running(runtime));
        Ok(())
    }
    fn request_shutdown(&self) {
        if let Some(NativeExecution::Running(runtime)) = &self.execution {
            runtime.request_shutdown();
        }
    }
    fn finish(&mut self) -> Option<serde_json::Value> {
        let execution = self.execution.take()?;
        let receipt = match execution {
            NativeExecution::Direct(mut owner) => {
                let result = owner.release();
                let report = owner.session().shutdown_report().cloned();
                let events = owner.session().take_events();
                serde_json::json!({"operation":"native_shutdown","error":result.err().map(|error|error.to_string()),"report":report,"events":events})
            }
            NativeExecution::Running(mut runtime) => {
                let result = runtime.shutdown(self.shutdown_wait);
                serde_json::json!({"operation":"native_runtime_shutdown","wait_error":result.as_ref().err(),"status":runtime.status(),"observations":runtime.take_events()})
            }
        };
        if let Some(error) = receipt["error"]
            .as_str()
            .or_else(|| receipt["wait_error"].as_str())
            .or_else(|| receipt["status"]["shutdown_error"].as_str())
        {
            crate::logging::warn(
                "director.native",
                &format!("native driver release failed: {error}"),
            );
        }
        Some(receipt)
    }
}
impl Drop for NativeInstance {
    fn drop(&mut self) {
        // Release the real object while its identity and service provider still
        // exist. The supervised operation has a finite deadline and cleanup.
        self.finish();
    }
}
impl DriverManager {
    pub fn empty() -> Self {
        Self {
            drivers: DriverRouter::default(),
            native: BTreeMap::new(),
            native_registry: crate::native_registry::registry(),
            journal: None,
            feedback: None,
            manifests: BTreeMap::new(),
        }
    }
    pub fn load(
        specs: Vec<DriverSpec>,
        worker: &Path,
        effects_file: Option<&Path>,
        version: c4_drivers::DriverVersionInfo,
        project_items: &[u32],
        project_database: Option<&Path>,
        project_variables: &[(u32, u32, String)],
    ) -> crate::Result<Self> {
        validate_specs(&specs, worker)?;
        let mut manager = Self::empty();
        manager.feedback = project_database
            .map(crate::driver_feedback::DriverFeedback::open)
            .transpose()?;
        manager.drivers = DriverRouter::new(c4_drivers::RouterLimits {
            max_drivers: MAX_CONFIGURED_DRIVERS,
            ..Default::default()
        })?;
        for (owner, variable, value) in project_variables {
            manager
                .drivers
                .seed_variable(*owner, *variable, value.clone())?;
        }
        crate::native_registry::set_project_items(
            &manager.native_registry,
            project_items
                .iter()
                .copied()
                .chain(specs.iter().map(|spec| spec.device_id)),
        )?;
        crate::native_registry::set_project_loading(&manager.native_registry, true)?;
        if let Some(path) = project_database {
            let source = c4_project::NativeProjectStore::open_existing(path)?;
            crate::native_registry::set_project_index(
                &manager.native_registry,
                source.project_index()?,
            )?;
            crate::native_registry::set_project_metadata(
                &manager.native_registry,
                source.project_items()?,
            )?;
        }
        if let Some(path) = effects_file {
            manager.journal = Some(Journal {
                file: OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(path)?,
                bytes: 0,
            });
        }
        // Establish every VM first, then initialize, then late-initialize.
        for mut spec in specs {
            if spec.device_id == 0
                || (manager.drivers.contains_key(spec.device_id)
                    || manager.native.contains_key(&spec.device_id))
            {
                return Err("driver identity must be nonzero and unique".into());
            }
            if let Some(mut native_spec) = spec.native {
                if native_spec.host.project_database.is_none() {
                    native_spec.host.project_database = project_database.map(Path::to_owned);
                }
                // Validate public descriptor bytes before constructing native
                // state. The service owns the startup project-loading phase.
                let descriptor = if native_spec.factory_only {
                    None
                } else {
                    Some(native_spec.descriptor_bytes()?)
                };
                if let (Some(path), Some(bytes)) = (&native_spec.descriptor, &descriptor) {
                    register_manifest(
                        &mut manager.manifests,
                        path,
                        std::str::from_utf8(bytes)?.to_owned(),
                    )?;
                }
                let (native, context) = native_spec
                    .host
                    .spawn_in_registry(manager.native_registry.clone())?;
                let mut owner = Box::new(DirectNative {
                    session: Some(native),
                    _registration: None,
                    release_attempted: false,
                });
                let report = owner.session().load(&native_spec.module)?;
                owner._registration = Some(context.register(spec.device_id)?);
                // All subsequent fallible startup work is owned by the manager,
                // including its private failure and teardown receipt journal.
                manager.native.insert(
                    spec.device_id,
                    NativeInstance {
                        execution: Some(NativeExecution::Direct(owner)),
                        initialized: false,
                        late_initialize: native_spec.late_initialize,
                        director_context: native_spec.host.director_context,
                        system_events: native_spec.host.system_events,
                        shutdown_wait: Duration::from_millis(
                            native_spec.host.operation_timeout_ms * 3 + 2500,
                        ),
                        fault_reported: false,
                    },
                );
                let driver_type = manager
                    .native
                    .get_mut(&spec.device_id)
                    .expect("inserted native owner")
                    .direct_session()?
                    .get_driver_type()?;
                if let Some(journal) = manager.journal.as_mut() {
                    journal.append(&serde_json::json!({"device_id":spec.device_id,"operation":"native_factory","initialization":report,"driver_type":driver_type,"effects_delivered_to_devices":false}))?;
                }
                if let Some(descriptor) = descriptor {
                    let native = manager
                        .native
                        .get_mut(&spec.device_id)
                        .expect("inserted native owner")
                        .direct_session()?;
                    let attempt = native.probe_initialize_with_xml(spec.device_id, &descriptor)?;
                    if let Some(journal) = manager.journal.as_mut() {
                        let variables = native
                            .events()
                            .iter()
                            .filter(|event| event["kind"] == "native-variable-registration")
                            .count();
                        let timers = native
                            .events()
                            .iter()
                            .filter(|event| event["kind"] == "native-timer-registration")
                            .count();
                        journal.append(&serde_json::json!({"device_id":spec.device_id,"operation":"native_initialize","attempt":attempt,"runtime_variable_registrations":variables,"native_timer_registrations":timers,"effects_delivered_to_devices":false}))?;
                    }
                    if attempt.native_result != 0 {
                        return Err(format!(
                            "native driver {} Initialize returned status {}",
                            spec.device_id, attempt.native_result
                        )
                        .into());
                    }
                    manager
                        .native
                        .get_mut(&spec.device_id)
                        .expect("inserted native owner")
                        .initialized = true;
                }
                manager.drivers.register_unavailable_target(
                    spec.device_id,
                    "native driver lifecycle services are unavailable".into(),
                )?;
                continue;
            }
            spec.runtime.device_id = spec.device_id;
            spec.runtime.version_info = version.clone();
            let package = DriverPackage::load(&spec.package, PackageLimits::default())?;
            register_manifest(&mut manager.manifests, &spec.package, package.manifest_xml)?;
            let metadata = package.metadata;
            let selected_worker = if metadata.script_jit {
                worker.with_file_name("c4-driver-worker-jit")
            } else {
                worker.to_owned()
            };
            let response = if metadata.script_jit {
                manager.drivers.spawn_with_jit_fallback(
                    spec.device_id,
                    &selected_worker,
                    worker,
                    &spec.package,
                    spec.runtime,
                    WorkerLimits::default(),
                )
            } else {
                manager.drivers.spawn(
                    spec.device_id,
                    worker,
                    &spec.package,
                    spec.runtime,
                    WorkerLimits::default(),
                )
            };
            manager.observe_router()?;
            let response = response?;
            if !response.ok {
                return Err(format!("driver {} failed during load; inspect the explicit private effect journal for details",spec.device_id).into());
            }
            crate::native_registry::register_lua_instance(
                &manager.native_registry,
                spec.device_id,
            )?;
        }
        let ids = manager.drivers.ids();
        for operation in ["OnDriverInit", "OnDriverLateInit"] {
            for id in &ids {
                let response = manager.drivers.lifecycle(*id, operation);
                manager.observe_router()?;
                let response = response?;
                if !response.ok {
                    return Err(format!("driver {id} failed during {operation}").into());
                }
            }
        }
        // Native LateInitialize is a separate, callback. Keep its
        // admission explicit until the required Project services are implemented.
        for (id, instance) in &mut manager.native {
            if instance.initialized && instance.late_initialize {
                let result = instance.direct_session()?.late_initialize();
                if let Some(journal) = manager.journal.as_mut() {
                    journal.append(&serde_json::json!({"device_id":id,"operation":"native_late_initialize","completed":result.is_ok(),"error":result.as_ref().err().map(ToString::to_string),"lifecycle_ready":false}))?;
                }
                result?;
            }
        }
        crate::native_registry::set_project_loading(&manager.native_registry, false)?;
        for instance in manager.native.values_mut() {
            instance.start_runtime()?;
            if instance.system_events
                && let Some(NativeExecution::Running(runtime)) = &instance.execution
            {
                // Acceptance is separate from the actual SDK response and its
                // subsequent callback dispatch, both observed by the owner.
                runtime.request_project_loaded()?;
            }
        }
        manager.observe_native()?;
        Ok(manager)
    }
    pub fn lua_count(&self) -> usize {
        self.drivers.len()
    }

    /// Only explicitly provisioned packages are visible. A protocol filename
    /// never becomes a filesystem path, and requests do not reload driver code.
    pub fn project_c4i(&self, name: &str) -> Option<&str> {
        self.manifests.get(name).map(String::as_str)
    }
    pub fn native_count(&self) -> usize {
        self.native.len()
    }
    pub fn has_lua_device(&self, id: u32) -> bool {
        self.drivers.contains_key(id)
    }
    pub fn sync_project_items(&mut self, items: &[c4_project::Item]) -> crate::Result<()> {
        crate::native_registry::sync_project_items(&self.native_registry, items)?;
        Ok(())
    }
    fn observe_router(&mut self) -> crate::Result<()> {
        // Segments are already in global dispatch order, including effects
        // produced before a nested host call and before an eventual failure.
        let mut failure = None;
        for observation in self.drivers.take_observations() {
            if observation.operation == "timers"
                && observation.phase == "completed"
                && observation.response.ok
                && observation.response.effects.is_empty()
                && observation.response.timer_expirations == Some(0)
            {
                continue;
            }
            if let Some(feedback) = self.feedback.as_mut()
                && let Err(error) =
                    feedback.observe(observation.device_id, &observation.response.effects)
            {
                self.drivers.stop(observation.device_id);
                failure.get_or_insert(error);
            }
            if let Some(journal) = self.journal.as_mut()
                && let Err(error) = journal.append(&observation)
            {
                // Preserve already observed effects even if diagnostics fail.
                failure.get_or_insert(error);
            }
            for effect in &observation.response.effects {
                match effect {
                    c4_drivers::HostEffect::DebugLog { message } => crate::logging::debug(
                        &format!("director.driver.{}", observation.device_id),
                        message,
                    ),
                    c4_drivers::HostEffect::ErrorLog { message } => crate::logging::error(
                        &format!("director.driver.{}", observation.device_id),
                        message,
                    ),
                    _ => {}
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }
    pub fn check_project_feedback(&self) -> crate::Result<()> {
        self.feedback
            .as_ref()
            .map_or(Ok(()), |feedback| feedback.check())
    }
    pub fn take_project_feedback(&mut self) -> Vec<c4_project::VariableEvent> {
        self.feedback
            .as_mut()
            .map_or_else(Vec::new, |feedback| feedback.take_events())
    }
    pub fn execute(&mut self, device_id: u32, command: DeviceCommand) -> crate::Result<()> {
        self.check_project_feedback()?;
        if self.native.contains_key(&device_id) {
            return Err("native driver lifecycle services are unavailable".into());
        }
        if !self.drivers.contains_key(device_id) {
            if let Some(journal) = self.journal.as_mut() {
                journal.append(&serde_json::json!({"device_id":device_id,"operation":"ExecuteCommand","driver_found":false,"callback_invoked":false,"physical_device_delivery":false}))?;
            }
            return Ok(());
        }
        let response = self
            .drivers
            .execute_command(device_id, &command.command, command.params);
        self.observe_router()?;
        let response = response?;
        if !response.ok {
            crate::logging::warn(
                &format!("director.driver.{device_id}"),
                response
                    .error
                    .as_deref()
                    .unwrap_or("Driver command callback failed"),
            );
        }
        // The wire acknowledgement does not carry callback success.
        // Real outcomes remain in the ordered observations and diagnostics.
        Ok(())
    }
    /// Explicit local execution needs the actual callback result. The measured
    /// network SendToDevice acknowledgement intentionally carries no such result.
    pub fn execute_program(
        &mut self,
        device_id: u32,
        command: DeviceCommand,
    ) -> crate::Result<bool> {
        self.check_project_feedback()?;
        if self.native.contains_key(&device_id) {
            return Err("native programming callbacks require lifecycle services".into());
        }
        if !self.drivers.contains_key(device_id) {
            return Err("program driver instance is not loaded".into());
        }
        let response = self
            .drivers
            .execute_command(device_id, &command.command, command.params);
        self.observe_router()?;
        Ok(response?.ok)
    }

    pub fn poll_timers(&mut self) -> crate::Result<()> {
        self.check_project_feedback()?;
        for id in self.drivers.ids() {
            if self.drivers.is_faulted(id) {
                continue;
            }
            let response = self.drivers.poll_timers(id);
            self.observe_router()?;
            if response.is_err() {
                crate::logging::warn(
                    "director.drivers",
                    &format!("driver {id} timer operation failed"),
                );
            }
        }
        self.observe_native()
    }
    fn observe_native(&mut self) -> crate::Result<()> {
        for (id, instance) in &mut self.native {
            let Some(NativeExecution::Running(runtime)) = &instance.execution else {
                continue;
            };
            for observation in runtime.take_events() {
                if let Some(journal) = self.journal.as_mut() {
                    journal.append(&serde_json::json!({"device_id":id,"native_runtime":observation,"effects_delivered_to_devices":false}))?;
                }
            }
            let status = runtime.status();
            if status.phase == crate::native_runtime::NativeRuntimePhase::Faulted
                && !instance.fault_reported
            {
                instance.fault_reported = true;
                crate::logging::warn(
                    "director.native",
                    &format!(
                        "native driver {id} runtime failed: {}",
                        status.last_error.as_deref().unwrap_or("worker unavailable")
                    ),
                );
                if let Some(journal) = self.journal.as_mut() {
                    journal.append(&serde_json::json!({"device_id":id,"operation":"native_runtime_fault","status":status}))?;
                }
            }
        }
        Ok(())
    }
    /// A committed external variable change addresses its owning Lua instance.
    /// No matching driver returns None; a missing callback returns Some(false).
    pub fn seed_variable(&mut self, owner: u32, variable: u32, value: String) -> crate::Result<()> {
        Ok(self.drivers.seed_variable(owner, variable, value)?)
    }
    pub fn remove_variable_snapshot(&mut self, owner: u32, variable: u32) {
        self.drivers.remove_variable_snapshot(owner, variable);
    }

    pub fn variable_changed(
        &mut self,
        device_id: u32,
        variable_id: u32,
        value: &str,
    ) -> crate::Result<Option<bool>> {
        self.check_project_feedback()?;
        self.drivers
            .stage_variable_change(device_id, variable_id, value)?;
        let owner = self.owning_variable_changed(device_id, variable_id, value);
        let listeners = self.drivers.flush_variable_listeners();
        self.observe_router()?;
        let owner = owner?;
        listeners?;
        Ok(owner)
    }

    fn owning_variable_changed(
        &mut self,
        device_id: u32,
        variable_id: u32,
        value: &str,
    ) -> crate::Result<Option<bool>> {
        if self.native.contains_key(&device_id) {
            return Err("native variable callbacks require lifecycle services".into());
        }
        if !self.drivers.contains_key(device_id) {
            return Ok(None);
        }
        let response = self.drivers.variable_changed(device_id, variable_id, value);
        self.observe_router()?;
        let response = response?;
        if !response.ok {
            return Err("driver variable callback failed after applying the external value".into());
        }
        Ok(Some(response.callback_invoked.unwrap_or(false)))
    }
}
impl Drop for DriverManager {
    fn drop(&mut self) {
        // A hung native destructor must not multiply its deadline by the
        // number of modules at controller shutdown. Each session still owns
        // its normal bounded Release, kill/reap, and container cleanup path.
        let native = std::mem::take(&mut self.native);
        for instance in native.values() {
            instance.request_shutdown();
        }
        let journal = std::sync::Mutex::new(self.journal.as_mut());
        std::thread::scope(|scope| {
            for (id, mut instance) in native {
                let journal = &journal;
                scope.spawn(move || {
                    if let Some(receipt) = instance.finish()
                        && let Ok(mut journal) = journal.lock()
                        && let Some(journal) = journal.as_mut()
                        && let Err(error) = journal
                            .append(&serde_json::json!({"device_id":id,"native_shutdown":receipt}))
                    {
                        crate::logging::warn(
                            "director.native",
                            &format!("native shutdown journal failed: {error}"),
                        );
                    }
                });
            }
        });
    }
}
/// Read-only package and worker admission for the whole load batch. A bad later
/// descriptor must fail before an earlier driver can execute source.
/// Use one filename namespace and capacity policy in preflight and runtime.
/// Identical packages may serve multiple devices; conflicting contents cannot.
fn register_manifest(
    manifests: &mut BTreeMap<String, String>,
    path: &Path,
    xml: String,
) -> crate::Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("driver package has no UTF-8 filename")?;
    if let Some(previous) = manifests.get(name) {
        if previous != &xml {
            return Err("configured driver filenames have conflicting manifests".into());
        }
        return Ok(());
    }
    if manifests
        .values()
        .map(String::len)
        .sum::<usize>()
        .saturating_add(xml.len())
        > 128 << 20
    {
        return Err("configured driver manifest cache exceeds 128 MiB".into());
    }
    manifests.insert(name.into(), xml);
    Ok(())
}

pub fn validate_specs(specs: &[DriverSpec], worker: &Path) -> crate::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if specs.len() > MAX_CONFIGURED_DRIVERS {
        return Err("configured driver count exceeds 1024".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut manifests = BTreeMap::new();
    for spec in specs {
        if spec.device_id == 0 || !ids.insert(spec.device_id) {
            return Err("driver identities must be nonzero and unique".into());
        }
        if let Some(native) = &spec.native {
            native.validate_descriptor()?;
            if !native.factory_only {
                let path = native.descriptor.as_ref().expect("validated descriptor");
                register_manifest(
                    &mut manifests,
                    path,
                    String::from_utf8(native.descriptor_bytes()?)?,
                )?;
            }
        } else {
            let package = DriverPackage::load(&spec.package, PackageLimits::default())?;
            let mut runtime = spec.runtime.clone();
            runtime.device_id = spec.device_id;
            c4_drivers::validate_driver_admission(&package, &runtime)?;
            register_manifest(&mut manifests, &spec.package, package.manifest_xml)?;
            // The explicit PUC fallback is always admitted. JIT launch errors
            // are classified before sending Initialize and can safely fall back;
            // requiring the JIT file here would prevent that path.
            let metadata = std::fs::metadata(worker)?;
            if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
                return Err("selected driver worker must be a regular executable file".into());
            }
        }
    }
    Ok(())
}

pub fn read_specs(path: &Path) -> crate::Result<Vec<DriverSpec>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((2 << 20) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 2 << 20 {
        return Err("driver configuration exceeds 2 MiB".into());
    }
    let mut specs: Vec<DriverSpec> = serde_json::from_slice(&bytes)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for spec in &mut specs {
        if let Some(native) = spec.native.as_mut() {
            native.resolve(parent);
        }
        if spec.package.is_relative() {
            spec.package = parent.join(&spec.package);
        }
        for directory in &mut spec.runtime.builtin_module_directories {
            if directory.is_relative() {
                *directory = parent.join(&*directory);
            }
        }
        if let Some(path) = spec.runtime.persistence_path.as_mut()
            && path.is_relative()
        {
            *path = parent.join(&*path);
        }
        if let Some(path) = spec.runtime.persistence_database.as_mut()
            && path.is_relative()
        {
            *path = parent.join(&*path);
        }
        if let Some(filesystem) = spec.runtime.filesystem.as_mut()
            && filesystem.root_directory.is_relative()
        {
            filesystem.root_directory = parent.join(&filesystem.root_directory);
        }
        if let Some(network) = spec.runtime.network.as_mut()
            && let Some(path) = network.tls_ca_file.as_mut()
            && path.is_relative()
        {
            *path = parent.join(&*path);
        }
        if let Some(credentials) = spec.runtime.encryption.as_mut() {
            for path in [
                &mut credentials.legacy_aes_key_path,
                &mut credentials.pkcs12_path,
                &mut credentials.pkcs12_password_path,
            ]
            .into_iter()
            .flatten()
            {
                if path.is_relative() {
                    *path = parent.join(&*path);
                }
            }
        }
    }
    Ok(specs)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::native_registry::{NativeContext, SharedRegistry};
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, Ordering},
        },
        time::{Instant, SystemTime, UNIX_EPOCH},
    };

    // These tests exercise actual DriverManager orchestration against a framed
    // synthetic worker. They do not load a C4L or establish native ABI parity.
    const SYNTHETIC_MANAGER_WORKER: &str = r#"
import sys,struct,json
mode,path,device=sys.argv[1],sys.argv[2],int(sys.argv[3])
def note(kind,**fields):
 with open(path,'a') as f: f.write(json.dumps(dict(kind=kind,device=device,**fields))+'\n')
def read():
 h=sys.stdin.buffer.read(16)
 if len(h)!=16: raise SystemExit(1)
 magic,version,op,ident,length=struct.unpack('>4sHHII',h)
 body=sys.stdin.buffer.read(length)
 if magic!=b'C4NW' or version!=1 or len(body)!=length: raise SystemExit(2)
 return op,ident,body
def send(op,ident,value):
 body=json.dumps(value).encode()
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,op,ident,len(body))+body)
 sys.stdout.buffer.flush()
def ask(ident,service,**fields):
 send(0x4001,ident,dict(service=service,**fields))
 op,rid,body=read()
 if op!=0x4002 or rid!=ident: raise SystemExit(3)
 note('service',service=service,reply=body.hex())
 return body
polls=0
project_pending=False
enabled=set()
while True:
 op,ident,body=read()
 note('operation',op=op)
 if op==1: send(0x8001,ident,{'ok':True,'protocol':1,'architecture':'i386','pointer_width':32})
 elif op==6:
  enabled.add(body.decode())
  send(0x8006,ident,{'ok':True,'services':[body.decode()]})
 elif op==2: send(0x8002,ident,{'ok':True,'phase':'factory-constructed','module':body.decode(),'callback_support':['GetDriverType'],'lifecycle_ready':False,'missing_services':[]})
 elif op==4:
  if mode=='type-error': send(0x8004,ident,{'ok':False,'error':'synthetic type getter failure'})
  else: send(0x8004,ident,{'ok':True,'driver_type':0})
 elif op==10:
  if 'director.context' in enabled and ask(ident,'driver.track',device_id=device)!=b'\x01': raise SystemExit(4)
  if ask(ident,'project.is_loading')!=b'\x01\x01': raise SystemExit(5)
  send(0x800a,ident,{'ok':True,'native_result':-7 if mode=='init-error' else 0,'lifecycle_ready':False,'missing_services':[]})
 elif op==19:
  if ask(ident,'project.is_loading')!=b'\x01\x01': raise SystemExit(6)
  send(0x8013,ident,{'ok':True,'late_initialize_returned':True})
 elif op==17:
  if ask(ident,'project.is_loading')!=b'\x01\x00': raise SystemExit(7)
  note('project-loaded-queued',loading=False)
  send(0x8011,ident,{'ok':True,'response_hex':b'<synthetic_project_loaded/>'.hex()})
  project_pending=True
 elif op==16:
  polls+=1
  if ask(ident,'driver.track',device_id=device)!=b'\x01': raise SystemExit(8)
  if ask(ident,'project.is_loading')!=b'\x01\x00': raise SystemExit(9)
  if project_pending:
   note('project-loaded-delivered')
   send(0x4000,ident,{'kind':'synthetic-project-loaded-delivered'})
   project_pending=False
  note('background-callback',poll=polls)
  send(0x4000,ident,{'kind':'synthetic-manager-callback','poll':polls})
  send(0x8010,ident,{'ok':True,'handlers':1,'timer_callbacks':1,'active_timers':1})
 elif op==5:
  if 'director.context' in enabled:
   if ask(ident,'driver.track',device_id=device)!=b'\x01': raise SystemExit(10)
  note('release-live')
  send(0x8005,ident,{'ok':True,'release_remaining':0})
  raise SystemExit(0)
 else: send(op|0x8000,ident,{'ok':False,'error':'unknown synthetic operation'})
"#;

    struct Fixture {
        directory: PathBuf,
        log: PathBuf,
        descriptor: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "c4-manager-synthetic-{}-{nonce}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&directory).unwrap();
            let descriptor = directory.join("synthetic.c4i");
            std::fs::write(
                &descriptor,
                b"<devicedata><name>Synthetic</name></devicedata>",
            )
            .unwrap();
            Self {
                log: directory.join("operations.jsonl"),
                directory,
                descriptor,
            }
        }
        fn spec(&self, device: u32, mode: &str, factory_only: bool, late: bool) -> DriverSpec {
            serde_json::from_value(serde_json::json!({
                "device_id":device,
                "native":{
                    "module":"synthetic.c4l", "descriptor":self.descriptor,
                    "factory_only":factory_only, "late_initialize":late,
                    "host":{
                        "command":{"program":"/usr/bin/python3","args":["-c",SYNTHETIC_MANAGER_WORKER,mode,self.log,device.to_string()]},
                        "cleanup":{"program":"/usr/bin/python3","args":["-c","import sys,json; open(sys.argv[1],'a').write(json.dumps({'kind':'cleanup','device':int(sys.argv[2])})+'\\n')",self.log,device.to_string()]},
                        "operation_timeout_ms":1000,"director_context":true,"native_timers":true,"system_events":true
                    }
                }
            })).unwrap()
        }
        fn load(&self, specs: Vec<DriverSpec>) -> crate::Result<DriverManager> {
            DriverManager::load(
                specs,
                Path::new("/unavailable/lua-worker"),
                None,
                c4_drivers::DriverVersionInfo::default(),
                &[],
                None,
                &[],
            )
        }
        fn records(&self) -> Vec<serde_json::Value> {
            std::fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        }
        fn count(&self, kind: &str, device: u32) -> usize {
            self.records()
                .iter()
                .filter(|record| record["kind"] == kind && record["device"] == device)
                .count()
        }
        fn operations(&self, device: u32) -> Vec<u64> {
            self.records()
                .iter()
                .filter(|record| record["kind"] == "operation" && record["device"] == device)
                .filter_map(|record| record["op"].as_u64())
                .collect()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
    fn wait_until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !predicate() {
            assert!(
                Instant::now() < deadline,
                "synthetic DriverManager condition timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn observer(registry: &SharedRegistry) -> NativeContext {
        NativeContext::new(registry.clone()).unwrap()
    }

    #[test]
    fn synthetic_factory_only_manager_never_polls_even_with_context_and_timers() {
        let fixture = Fixture::new();
        let mut manager = fixture
            .load(vec![fixture.spec(205, "progress", true, false)])
            .unwrap();
        let context = observer(&manager.native_registry);
        let instance = manager.native.get(&205).unwrap();
        assert!(!instance.initialized);
        assert!(matches!(
            instance.execution,
            Some(NativeExecution::Direct(_))
        ));
        assert_eq!(context.native_driver_ids().unwrap(), [205]);
        manager.poll_timers().unwrap();
        std::thread::sleep(Duration::from_millis(60));
        assert!(
            !fixture
                .operations(205)
                .iter()
                .any(|op| [10, 16, 17, 19].contains(op))
        );
        drop(manager);
        assert_eq!(
            fixture
                .operations(205)
                .iter()
                .filter(|op| **op == 5)
                .count(),
            1
        );
        assert_eq!(fixture.count("release-live", 205), 1);
        assert_eq!(fixture.count("cleanup", 205), 1);
        assert!(context.native_driver_ids().unwrap().is_empty());
        assert_eq!(
            context.track(205).unwrap(),
            c4_native::NativeDriverReference::Missing
        );
    }

    #[test]
    fn synthetic_initialized_manager_owns_background_progress_and_project_loaded_while_locked() {
        let fixture = Fixture::new();
        let mut manager = fixture
            .load(vec![fixture.spec(205, "progress", false, false)])
            .unwrap();
        let context = observer(&manager.native_registry);
        let instance = manager.native.get(&205).unwrap();
        assert!(instance.initialized);
        assert!(matches!(
            instance.execution,
            Some(NativeExecution::Running(_))
        ));
        assert!(!context.project_loading().unwrap());
        assert!(
            manager
                .execute_program(
                    205,
                    DeviceCommand {
                        command: "Synthetic".into(),
                        params: BTreeMap::new()
                    }
                )
                .is_err()
        );
        let controller = Arc::new(Mutex::new(manager));
        let guard = controller.lock().unwrap();
        let before = fixture.count("background-callback", 205);
        // No controller polling or observation-draining call runs while this
        // real manager lock is held; its owner thread keeps servicing callbacks.
        wait_until(|| fixture.count("background-callback", 205) >= before + 3);
        wait_until(|| fixture.count("project-loaded-delivered", 205) == 1);
        assert_eq!(fixture.count("project-loaded-queued", 205), 1);
        assert!(!fixture.operations(205).contains(&19)); // LateInitialize is opt-in.
        assert_eq!(context.native_driver_ids().unwrap(), [205]);
        if let Some(NativeExecution::Running(runtime)) = &guard.native.get(&205).unwrap().execution
        {
            assert!(runtime.status().project_loaded_completed);
            assert!(runtime.status().project_loaded_error.is_none());
        }
        drop(guard);
        drop(controller);
        assert_eq!(
            fixture
                .operations(205)
                .iter()
                .filter(|op| **op == 5)
                .count(),
            1
        );
        assert_eq!(fixture.count("release-live", 205), 1);
        assert_eq!(fixture.count("cleanup", 205), 1);
        assert!(context.native_driver_ids().unwrap().is_empty());
        assert_eq!(
            context.track(205).unwrap(),
            c4_native::NativeDriverReference::Missing
        );
    }

    #[test]
    fn synthetic_initialize_failure_never_starts_runtime_polling_or_project_loaded() {
        let fixture = Fixture::new();
        let error = match fixture.load(vec![fixture.spec(205, "init-error", false, false)]) {
            Ok(_) => panic!("synthetic failed Initialize unexpectedly loaded"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("Initialize returned status -7"));
        assert!(fixture.operations(205).contains(&10));
        assert!(
            !fixture
                .operations(205)
                .iter()
                .any(|op| [16, 17, 19].contains(op))
        );
        assert_eq!(fixture.count("cleanup", 205), 1);
        assert_eq!(fixture.count("release-live", 205), 1);
        assert_eq!(
            fixture
                .operations(205)
                .iter()
                .filter(|op| **op == 5)
                .count(),
            1
        );
    }

    #[test]
    fn synthetic_getter_failure_releases_factory_while_its_real_owner_is_registered() {
        let fixture = Fixture::new();
        assert!(
            fixture
                .load(vec![fixture.spec(205, "type-error", false, false)])
                .is_err()
        );
        assert_eq!(fixture.count("release-live", 205), 1);
        assert_eq!(fixture.count("cleanup", 205), 1);
        assert_eq!(
            fixture
                .operations(205)
                .iter()
                .filter(|op| **op == 5)
                .count(),
            1
        );
        assert!(
            !fixture
                .operations(205)
                .iter()
                .any(|op| [10, 16, 17, 19].contains(op))
        );
    }

    #[test]
    fn synthetic_explicit_late_initialize_waits_for_every_driver_init() {
        let fixture = Fixture::new();
        let manager = fixture
            .load(vec![
                fixture.spec(205, "progress", false, true),
                fixture.spec(206, "progress", false, true),
            ])
            .unwrap();
        let records = fixture.records();
        let last_init = records
            .iter()
            .rposition(|record| record["kind"] == "operation" && record["op"] == 10)
            .unwrap();
        let first_late = records
            .iter()
            .position(|record| record["kind"] == "operation" && record["op"] == 19)
            .unwrap();
        assert!(last_init < first_late);
        for device in [205, 206] {
            assert_eq!(
                fixture
                    .operations(device)
                    .iter()
                    .filter(|op| **op == 19)
                    .count(),
                1
            );
        }
        drop(manager);
        for device in [205, 206] {
            assert_eq!(fixture.count("release-live", device), 1);
            assert_eq!(fixture.count("cleanup", device), 1);
        }
    }
}
