use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    io::Write,
    rc::Rc,
};

use mlua::{
    ChunkMode, Function, HookTriggers, Lua, LuaOptions, LuaSerdeExt, MultiValue, StdLib, Table,
    Value, VmState,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{DriverPackage, Script};

pub const SUPPORTED_APIS: &[&str] = &[
    "GetDeviceID",
    "UpdateProperty",
    "SendToProxy",
    "DebugLog",
    "ErrorLog",
    "XmlEscapeString",
    "ParseXml",
    "Base64Encode",
    "Base64Decode",
    "Encode",
    "Decode",
    "JsonEncode",
    "JsonDecode",
    "AddVariable",
    "SetVariable",
    "DeleteVariable",
    "RegisterVariableListener",
    "UnregisterVariableListener",
    "UnregisterAllVariableListeners",
    "GetVariable",
    "GetDeviceVariable",
    "AddTimer",
    "KillTimer",
    "SetTimer",
    "SendToDevice",
    "GetDriverConfigInfo",
    "GetCapability",
    "GetVersionInfo",
    "AllowExecute",
    "SetPropertyAttribs",
    "PersistSetValue",
    "PersistGetValue",
    "PersistGetValues",
    "PersistDeleteValue",
    "PersistDeleteAll",
    "FileOpen",
    "FileClose",
    "FileIsValid",
    "FileGetName",
    "FileGetPos",
    "FileGetSize",
    "FileSetPos",
    "FileRead",
    "FileWrite",
    "FileWriteString",
    "FileGetOpenedHandles",
    "FileSetDir",
    "FileCreateDir",
    "FileExists",
    "FileDelete",
    "FileList",
    "FileFreeSpace",
    "CreateNetworkConnection",
    "GetBindingAddress",
    "SetBindingAddress",
    "NetConnect",
    "NetDisconnect",
    "SendToNetwork",
    "urlGet",
    "urlPost",
    "urlPut",
    "urlCancel",
    "urlCancelAll",
    "urlGetTickets",
    "urlSetTimeout",
    "GetSupportedDigests",
    "Hash",
    "HMAC",
    "PBKDF2",
    "GetSupportedCiphers",
    "Encrypt",
    "Decrypt",
    "CreateServer",
    "DestroyServer",
    "ServerSend",
    "ServerCloseClient",
    "CreateTCPClient",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    pub device_id: u32,
    pub memory_limit_bytes: usize,
    pub instruction_limit: u64,
    pub max_effects: usize,
    pub max_effect_bytes: usize,
    pub encryption: Option<crate::EncryptedDriverCredentials>,
    pub property_overrides: BTreeMap<String, String>,
    pub version_info: crate::DriverVersionInfo,
    pub builtin_module_directories: Vec<std::path::PathBuf>,
    /// Explicit OpenControl driver persistence database, separate from controller
    /// backup databases. Values are isolated by device ID.
    pub persistence_path: Option<std::path::PathBuf>,
    /// Existing operator-selected working state.db in the native
    /// schema. Never select an immutable backup. Mutually exclusive with the
    /// replacement-specific persistence_path backend.
    pub persistence_database: Option<std::path::PathBuf>,
    pub network: Option<crate::network::NetworkConfig>,
    pub filesystem: Option<crate::DriverFilesystemConfig>,
    /// Private worker protocol option; DriverRouter supplies the synchronous
    /// host channel. Standalone VMs cannot enable this option themselves.
    #[doc(hidden)]
    pub synchronous_device_routing: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            device_id: 1,
            memory_limit_bytes: 16 << 20,
            instruction_limit: 1_000_000,
            max_effects: 1024,
            max_effect_bytes: 1 << 20,
            encryption: None,
            property_overrides: BTreeMap::new(),
            version_info: crate::DriverVersionInfo::default(),
            builtin_module_directories: Vec::new(),
            persistence_path: None,
            persistence_database: None,
            network: None,
            filesystem: None,
            synchronous_device_routing: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostEffect {
    PropertyUpdated {
        name: String,
        value: String,
    },
    PropertyAttributesChanged {
        name: String,
        attributes: u32,
    },
    /// An outbound message request, for explicit routing by the server. Merely
    /// enqueueing this effect does not prove delivery to any real proxy.
    SendToProxy {
        binding_id: u32,
        command: String,
        params: serde_json::Value,
        message_type: Option<String>,
    },
    SendToDevice {
        device_id: u32,
        command: String,
        params: serde_json::Value,
    },
    /// Same-instance callback completion; this is separate from physical I/O.
    LocalDeviceCommand {
        device_id: u32,
        command: String,
        callback_invoked: Option<bool>,
        succeeded: bool,
    },
    /// Completed inter-instance Lua callback, separate from physical I/O.
    RemoteDeviceCommand {
        device_id: u32,
        command: String,
        found: bool,
        callback_invoked: Option<bool>,
        succeeded: bool,
        error: Option<String>,
    },
    DebugLog {
        message: String,
    },
    ErrorLog {
        message: String,
    },
    VariableAdded {
        device_id: u32,
        variable: crate::DriverVariable,
    },
    VariableChanged {
        device_id: u32,
        variable_id: u32,
        value: String,
    },
    VariableDeleted {
        device_id: u32,
        variable_id: u32,
    },
    TimerScheduled {
        timer_id: u32,
        delay_ms: u64,
        repeating: bool,
    },
    TimerCanceled {
        timer_id: u32,
    },
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("driver has no Lua script")]
    NoScript,
    #[error("encrypted driver requires explicit private credential paths (scheme {0})")]
    EncryptedScript(String),
    #[error("driver decryption: {0}")]
    Decryption(#[from] crate::DecryptionError),
    #[error("driver requests LuaJIT; select the c4-driver-worker-jit executable")]
    LuaJitNotSupported,
    #[error("Lua: {0}")]
    Lua(#[from] mlua::Error),
    /// These two variants are set only around VM creation and trusted setup,
    /// before host installation or any driver/package source can execute.
    #[error("Lua VM creation: {0}")]
    VmCreation(mlua::Error),
    #[error("Lua VM initialization: {0}")]
    VmInitialization(mlua::Error),
    #[error("invalid runtime configuration: {0}")]
    InvalidConfig(&'static str),
}

#[derive(Default)]
struct Effects {
    values: Vec<HostEffect>,
    bytes: usize,
    count: usize,
}
fn take_effects(effects: &Rc<RefCell<Effects>>) -> Vec<HostEffect> {
    let mut effects = effects.borrow_mut();
    effects.bytes = 0;
    effects.count = 0;
    std::mem::take(&mut effects.values)
}
fn flush_effects(effects: &Rc<RefCell<Effects>>) -> Vec<HostEffect> {
    // Preserve the outer operation's aggregate limits across routed calls.
    std::mem::take(&mut effects.borrow_mut().values)
}

// Check the shape before serde allocates Rust values. The Lua memory allocator
// cannot account for Rust-side serialization, and a small DAG of aliased tables
// can otherwise expand exponentially even though the Lua heap is tiny.
fn check_proxy_params(value: &Value, max_bytes: usize) -> mlua::Result<()> {
    struct Budget {
        nodes: usize,
        bytes: usize,
        active: HashSet<usize>,
    }
    fn walk(value: &Value, depth: usize, budget: &mut Budget) -> mlua::Result<()> {
        if depth > 32 || budget.nodes == 0 {
            return Err(mlua::Error::RuntimeError(
                "proxy parameter depth/node limit exceeded".into(),
            ));
        }
        budget.nodes -= 1;
        let bytes = match value {
            Value::Nil | Value::Boolean(_) | Value::Integer(_) | Value::Number(_) => 32,
            Value::String(s) => s.as_bytes().len().saturating_mul(6).saturating_add(2),
            Value::Table(_) => 2,
            _ => {
                return Err(mlua::Error::RuntimeError(
                    "unsupported proxy parameter type".into(),
                ));
            }
        };
        budget.bytes = budget.bytes.checked_sub(bytes).ok_or_else(|| {
            mlua::Error::RuntimeError("proxy parameter byte limit exceeded".into())
        })?;
        if let Value::Table(table) = value {
            let pointer = table.to_pointer() as usize;
            if !budget.active.insert(pointer) {
                return Err(mlua::Error::RuntimeError(
                    "recursive proxy parameter table".into(),
                ));
            }
            for pair in table.clone().pairs::<Value, Value>() {
                let (key, value) = pair?;
                walk(&key, depth + 1, budget)?;
                walk(&value, depth + 1, budget)?;
            }
            budget.active.remove(&pointer);
        }
        Ok(())
    }
    walk(
        value,
        0,
        &mut Budget {
            nodes: 4096,
            bytes: max_bytes,
            active: HashSet::new(),
        },
    )
}

pub struct DriverRuntime {
    lua: Lua,
    config: RuntimeConfig,
    remaining: Rc<Cell<u64>>,
    effects: Rc<RefCell<Effects>>,
    variables: Rc<RefCell<crate::variables::VariableStore>>,
    timers: Rc<RefCell<crate::timers::TimerStore>>,
    property_attributes: crate::properties::Attributes,
    network: Rc<RefCell<crate::network::NetworkStore>>,
    allow_execute: Rc<Cell<bool>>,
}

impl Drop for DriverRuntime {
    fn drop(&mut self) {
        crate::network::shutdown(&self.network);
        crate::timers::shutdown(&self.timers);
    }
}

fn install_package_modules(
    lua: &Lua,
    package: &DriverPackage,
    config: &RuntimeConfig,
) -> mlua::Result<()> {
    let package_table: Table = lua.globals().get("package")?;
    let original_loaders: Table = package_table.get("loaders")?;
    let preload_loader: Function = original_loaders.get(1)?;
    let sources: BTreeMap<String, Vec<u8>> = package
        .resources
        .iter()
        .filter(|(path, _)| path.ends_with(".lua") || path.ends_with(".lua.encrypted"))
        .map(|(path, bytes)| (path.clone(), bytes.clone()))
        .collect();
    let path_table = package_table.clone();
    let credentials = config.encryption.clone();
    let max_source_bytes = config.memory_limit_bytes;
    let builtins = crate::builtin_modules::BuiltinLibraries::new(
        &config.builtin_module_directories,
        max_source_bytes,
    )?;
    let loader = lua.create_function(move |lua, name: String| {
        if name.len() > 1024 || name.contains(['\\', '\0', ':']) {
            return Err(mlua::Error::RuntimeError(
                "invalid package-relative module name".into(),
            ));
        }
        let module = name.replace('.', "/");
        if module.starts_with('/')
            || module
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
        {
            return Err(mlua::Error::RuntimeError(
                "invalid package-relative module name".into(),
            ));
        }
        let path: String = path_table.get("path")?;
        if path.len() > 4096 {
            return Err(mlua::Error::RuntimeError(
                "package path limit exceeded".into(),
            ));
        }
        let mut builtin_candidates = Vec::new();
        for template in path.split(';').take(32) {
            let candidate = template.replace('?', &module);
            if candidate.starts_with('/')
                || candidate.contains(['\\', '\0', ':'])
                || candidate
                    .split('/')
                    .any(|p| p.is_empty() || p == "." || p == "..")
            {
                continue;
            }
            if let Some(source) = sources.get(&candidate) {
                let function = lua
                    .load(source)
                    .set_name(format!("@{candidate}"))
                    .set_mode(ChunkMode::Text)
                    .into_function()?;
                return Ok(Value::Function(function));
            }
            if let Some(ciphertext) = sources.get(&format!("{candidate}.encrypted")) {
                let credentials = credentials.as_ref().ok_or_else(|| {
                    mlua::Error::RuntimeError(
                        "encrypted Lua module requires private PKCS12 credentials".into(),
                    )
                })?;
                let source =
                    crate::encryption::decrypt_module(ciphertext, credentials, max_source_bytes)
                        .map_err(mlua::Error::external)?;
                let function = lua
                    .load(source.as_slice())
                    .set_name(format!("@{candidate}"))
                    .set_mode(ChunkMode::Text)
                    .into_function()?;
                return Ok(Value::Function(function));
            }
            builtin_candidates.push(candidate);
        }
        for candidate in builtin_candidates {
            if let Some(source) = builtins.load(&candidate)? {
                let function = lua
                    .load(source.as_slice())
                    .set_name(format!("@{candidate}"))
                    .set_mode(ChunkMode::Text)
                    .into_function()?;
                return Ok(Value::Function(function));
            }
        }
        Ok(Value::String(lua.create_string(format!(
            "\n\tno package-relative Lua module '{name}'"
        ))?))
    })?;
    let loaders = lua.create_table()?;
    loaders.set(1, preload_loader)?;
    loaders.set(2, loader)?;
    package_table.set("loaders", loaders)?;
    package_table.set("path", "?.lua;?/init.lua")?;
    package_table.set("cpath", "")?;
    package_table.set("loadlib", Value::Nil)?;
    // The standard Lua 5.1 require implements cache, sentinel/cycle handling,
    // preload, module() and package.loaded semantics; only its source loader is
    // replaced. No filesystem or native C module loader remains reachable.
    Ok(())
}

fn effect_sink(
    effects: &Rc<RefCell<Effects>>,
    config: &RuntimeConfig,
    effect: HostEffect,
) -> mlua::Result<()> {
    let mut sink = effects.borrow_mut();
    if sink.count >= config.max_effects {
        return Err(mlua::Error::RuntimeError(
            "driver host effect limit exceeded".into(),
        ));
    }
    struct Counter {
        remaining: usize,
        written: usize,
    }
    impl Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.remaining {
                return Err(std::io::Error::other("host effect limit"));
            }
            self.remaining -= bytes.len();
            self.written += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // Count the escaped JSON representation without first allocating an
    // unbounded temporary output Vec outside the Lua allocator.
    let mut counter = Counter {
        remaining: config.max_effect_bytes.saturating_sub(sink.bytes),
        written: 0,
    };
    serde_json::to_writer(&mut counter, &effect)
        .map_err(|_| mlua::Error::RuntimeError("driver host effect limit exceeded".into()))?;
    sink.bytes += counter.written;
    sink.count += 1;
    sink.values.push(effect);
    Ok(())
}

impl DriverRuntime {
    pub fn new(package: &DriverPackage, config: RuntimeConfig) -> Result<Self, RuntimeError> {
        Self::build(package, config, false, None, false)
    }

    /// Internal worker entry point. Protected calls and coroutines require the
    /// external supervisor's uncatchable process deadline; use SupervisedDriver.
    #[doc(hidden)]
    pub fn new_in_supervised_worker(
        package: &DriverPackage,
        config: RuntimeConfig,
    ) -> Result<Self, RuntimeError> {
        Self::build(package, config, true, None, false)
    }

    pub(crate) fn new_with_device_channel(
        package: &DriverPackage,
        config: RuntimeConfig,
        channel: Rc<crate::device_channel::DeviceChannel>,
        puc_fallback: bool,
    ) -> Result<Self, RuntimeError> {
        let channel = config.synchronous_device_routing.then_some(channel);
        Self::build(package, config, true, channel, puc_fallback)
    }

    fn build(
        package: &DriverPackage,
        config: RuntimeConfig,
        supervised: bool,
        device_channel: Option<Rc<crate::device_channel::DeviceChannel>>,
        puc_fallback: bool,
    ) -> Result<Self, RuntimeError> {
        if config.synchronous_device_routing && device_channel.is_none() {
            return Err(RuntimeError::InvalidConfig(
                "synchronous device routing requires DriverRouter",
            ));
        }
        if config.instruction_limit < 1000 {
            return Err(RuntimeError::InvalidConfig(
                "instruction limit must be at least 1000",
            ));
        }
        if config.memory_limit_bytes < (1 << 20) {
            return Err(RuntimeError::InvalidConfig(
                "memory limit must be at least 1 MiB",
            ));
        }
        // Select the VM before reading credentials or decrypting package bytes.
        // A worker cannot load the other VM's packages even when the source is
        // portable or its credentials have not yet been provisioned.
        if puc_fallback && (!supervised || cfg!(feature = "luajit") || !package.metadata.script_jit)
        {
            return Err(RuntimeError::InvalidConfig(
                "PUC fallback requires the supervised Lua 5.1 worker",
            ));
        }
        if package.metadata.script_jit && !cfg!(feature = "luajit") && !puc_fallback {
            return Err(RuntimeError::LuaJitNotSupported);
        }
        if !package.metadata.script_jit && cfg!(feature = "luajit") {
            return Err(RuntimeError::InvalidConfig(
                "driver requires the Lua 5.1 worker profile",
            ));
        }
        if cfg!(feature = "luajit") && !supervised {
            return Err(RuntimeError::InvalidConfig(
                "LuaJIT requires a supervised worker process",
            ));
        }
        let decrypted;
        let source: &[u8] = match &package.script {
            Script::Embedded(s) | Script::File { source: s, .. } => s.as_bytes(),
            Script::Encrypted { scheme, .. } => {
                let credentials = config
                    .encryption
                    .as_ref()
                    .ok_or_else(|| RuntimeError::EncryptedScript(scheme.clone()))?;
                decrypted =
                    crate::encryption::decrypt(package, credentials, config.memory_limit_bytes)?;
                &decrypted
            }
            Script::None => return Err(RuntimeError::NoScript),
        };
        let libraries = StdLib::TABLE | StdLib::STRING | StdLib::MATH;
        #[cfg(feature = "luajit")]
        let libraries = libraries | StdLib::JIT | StdLib::BIT;
        let lua = Lua::new_with(
            if supervised {
                libraries | StdLib::PACKAGE
            } else {
                libraries
            },
            LuaOptions::default(),
        )
        .map_err(RuntimeError::VmCreation)?;
        lua.set_memory_limit(config.memory_limit_bytes)
            .map_err(RuntimeError::VmInitialization)?;
        #[cfg(feature = "luajit")]
        crate::jit::install(&lua).map_err(RuntimeError::VmInitialization)?;
        // Lua errors can be caught by pcall/xpcall and hooks on child coroutines
        // can differ from the parent. These facilities stay excluded until a
        // process-level watchdog can enforce an uncatchable execution deadline.
        for name in [
            "io",
            "os",
            "debug",
            "dofile",
            "loadfile",
            "load",
            "loadstring",
            "collectgarbage",
            "newproxy",
        ] {
            lua.globals().set(name, Value::Nil)?;
        }
        if !supervised {
            for name in ["package", "require", "coroutine", "pcall", "xpcall"] {
                lua.globals().set(name, Value::Nil)?;
            }
        } else {
            install_package_modules(&lua, package, &config)?;
        }
        let remaining = Rc::new(Cell::new(config.instruction_limit));
        let hook_remaining = remaining.clone();
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(1000),
            move |_, _| {
                let n = hook_remaining.get();
                if n <= 1000 {
                    return Err(mlua::Error::RuntimeError(
                        "driver instruction limit exceeded".into(),
                    ));
                }
                hook_remaining.set(n - 1000);
                Ok(VmState::Continue)
            },
        )?;
        let properties = lua.create_table()?;
        for property in &package.metadata.properties {
            properties.set(property.name.as_str(), property.default.as_str())?;
        }
        for (name, value) in &config.property_overrides {
            if !package.metadata.properties.iter().any(|p| &p.name == name) {
                return Err(RuntimeError::InvalidConfig(
                    "initial property is absent from the driver manifest",
                ));
            }
            properties.set(name.as_str(), value.as_str())?;
        }
        lua.globals().set("Properties", properties.clone())?;
        lua.globals().set("Variables", lua.create_table()?)?;
        let effects = Rc::new(RefCell::new(Effects::default()));
        let c4 = lua.create_table()?;
        let device_id = config.device_id;
        c4.set(
            "GetDeviceID",
            lua.create_function(move |_, _: Table| Ok(device_id))?,
        )?;
        let version_info = config.version_info.clone();
        c4.set(
            "GetVersionInfo",
            lua.create_function(move |lua, _this: Table| {
                let table = lua.create_table()?;
                table.set("version", version_info.version.as_str())?;
                table.set("buildtype", version_info.buildtype.as_str())?;
                table.set("builddate", version_info.builddate.as_str())?;
                table.set("buildtime", version_info.buildtime.as_str())?;
                Ok(table)
            })?,
        )?;
        let allow_execute = Rc::new(Cell::new(!matches!(
            package.script,
            Script::Encrypted { .. }
        )));
        let allow_flag = allow_execute.clone();
        c4.set(
            "AllowExecute",
            lua.create_function(move |_, (_this, allow): (Table, bool)| {
                allow_flag.set(allow);
                Ok(())
            })?,
        )?;
        let update_effects = effects.clone();
        let update_config = config.clone();
        c4.set(
            "UpdateProperty",
            lua.create_function(move |_, (_this, name, value): (Table, String, String)| {
                if !properties.contains_key(name.as_str())? {

                    return Ok(());
                }
                // Check effect capacity before mutating the property table.
                effect_sink(
                    &update_effects,
                    &update_config,
                    HostEffect::PropertyUpdated {
                        name: name.clone(),
                        value: value.clone(),
                    },
                )?;
                properties.set(name, value)?;
                Ok(())
            })?,
        )?;
        let proxy_effects = effects.clone();
        let proxy_config = config.clone();
        c4.set(
            "SendToProxy",
            lua.create_function(
                move |lua,
                      (_this, binding_id, command, params, message_type): (
                    Table,
                    u32,
                    String,
                    Option<Table>,
                    Option<String>,
                )| {
                    let params = match params {
                        Some(t) => {
                            let value = Value::Table(t);
                            check_proxy_params(&value, proxy_config.max_effect_bytes)?;
                            lua.from_value_with(
                                value,
                                mlua::DeserializeOptions::new().detect_mixed_tables(true),
                            )?
                        }
                        None => serde_json::Value::Object(Default::default()),
                    };
                    effect_sink(
                        &proxy_effects,
                        &proxy_config,
                        HostEffect::SendToProxy {
                            binding_id,
                            command,
                            params,
                            message_type,
                        },
                    )
                },
            )?,
        )?;
        let device_effects = effects.clone();
        let device_config = config.clone();
        let device_execute_flag = allow_execute.clone();
        let listener_snapshot = effects.clone();
        let listener_drain = effects.clone();
        let listener_errors = effects.clone();
        let listener_config = config.clone();
        let listener_notify = crate::listeners::install(
            &lua,
            &c4,
            crate::listeners::ListenerHost {
                self_id: config.device_id,
                channel: device_channel.clone(),
                snapshot: Rc::new(move || listener_snapshot.borrow().values.clone()),
                drain: Rc::new(move || flush_effects(&listener_drain)),
                allow_execute: allow_execute.clone(),
                max_bytes: config.max_effect_bytes,
                source_limit: config.memory_limit_bytes,
                sink: Rc::new(move |effect| {
                    effect_sink(&listener_errors, &listener_config, effect)
                }),
            },
        )?;
        let device_depth = Rc::new(Cell::new(0usize));
        c4.set(
            "SendToDevice",
            lua.create_function(
                move |lua, (_this, device_id, command, params): (Table, u32, String, Table)| {
                    check_proxy_params(
                        &Value::Table(params.clone()),
                        device_config.max_effect_bytes,
                    )?;
                    let params = crate::routing::parameters(lua, params)?;
                    effect_sink(
                        &device_effects,
                        &device_config,
                        HostEffect::SendToDevice {
                            device_id,
                            command: command.clone(),
                            params: serde_json::to_value(&params).map_err(mlua::Error::external)?,
                        },
                    )?;
                    if device_id == device_config.device_id {
                        if device_depth.get() >= 32 {
                            return Err(mlua::Error::RuntimeError(
                                "local device command recursion limit exceeded".into(),
                            ));
                        }
                        device_depth.set(device_depth.get() + 1);
                        let result = crate::routing::execute(
                            lua,
                            &command,
                            &params,
                            device_execute_flag.get(),
                            device_config.memory_limit_bytes,
                        );
                        device_depth.set(device_depth.get() - 1);
                        let succeeded = result.is_ok();
                        let invoked = result.as_ref().ok().copied();
                        if let Err(error) = result {

                            effect_sink(
                                &device_effects,
                                &device_config,
                                HostEffect::ErrorLog {
                                    message: format!("Local ExecuteCommand failed: {error}"),
                                },
                            )?;
                        }
                        effect_sink(
                            &device_effects,
                            &device_config,
                            HostEffect::LocalDeviceCommand {
                                device_id,
                                command,
                                callback_invoked: invoked,
                                succeeded,
                            },
                        )?;
                    } else if let Some(channel) = device_channel.as_ref() {
                        let prepared = channel.prepare(
                            device_id,
                            command.clone(),
                            params,
                            device_effects.borrow().values.clone(),
                        )?;
                        flush_effects(&device_effects);
                        let outcome = channel.exchange(prepared, |callback| {
                            let result = crate::listeners::reenter(
                                lua,
                                callback,
                                device_execute_flag.get(),
                                device_config.memory_limit_bytes,
                                device_config.max_effect_bytes,
                            );
                            crate::WorkerResponse {
                                ok: result.is_ok(),
                                callback_invoked: result.as_ref().ok().copied(),
                                timer_expirations: None,
                                effects: flush_effects(&device_effects),
                                error: result.err().map(|e| e.to_string()),
                                partial_effects_available: true,
                                effects_delivered_to_devices: false,
                                jit_setup_failure: None,
                                jit_fallback: None,
                            }
                        })?;
                        effect_sink(
                            &device_effects,
                            &device_config,
                            HostEffect::RemoteDeviceCommand {
                                device_id,
                                command,
                                found: outcome.found,
                                callback_invoked: outcome.callback_invoked,
                                succeeded: outcome.succeeded,
                                error: outcome.error,
                            },
                        )?;
                    }
                    Ok(())
                },
            )?,
        )?;
        let manifest = package.manifest_xml.clone();
        c4.set(
            "GetDriverConfigInfo",
            lua.create_function(move |_, (_this, name): (Table, String)| {
                let doc = roxmltree::Document::parse(&manifest).map_err(mlua::Error::external)?;
                Ok(doc
                    .root_element()
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == name)
                    .map(|node| {
                        let mut children = node.children();
                        match children.next() {
                            None => String::new(),
                            Some(first) => {
                                let start = first.range().start;
                                let end = children.next_back().unwrap_or(first).range().end;
                                manifest[start..end].to_owned()
                            }
                        }
                    })
                    .unwrap_or_default())
            })?,
        )?;
        let manifest = package.manifest_xml.clone();
        c4.set(
            "GetCapability",
            lua.create_function(move |lua, (_this, name): (Table, String)| {
                let doc = roxmltree::Document::parse(&manifest).map_err(mlua::Error::external)?;
                let value = doc
                    .root_element()
                    .children()
                    .find(|n| n.has_tag_name("capabilities"))
                    .and_then(|n| {
                        n.children()
                            .find(|n| n.is_element() && n.tag_name().name() == name)
                    })
                    .map(|n| n.text().unwrap_or("").to_owned());
                match value {
                    Some(value) => Ok(mlua::MultiValue::from_vec(vec![Value::String(
                        lua.create_string(value)?,
                    )])),
                    None => Ok(mlua::MultiValue::new()),
                }
            })?,
        )?;
        let log_effects = effects.clone();
        let log_config = config.clone();
        c4.set(
            "DebugLog",
            lua.create_function(move |_, (_this, message): (Table, String)| {
                effect_sink(&log_effects, &log_config, HostEffect::DebugLog { message })
            })?,
        )?;
        let error_effects = effects.clone();
        let error_config = config.clone();
        c4.set(
            "ErrorLog",
            lua.create_function(move |_, (_this, message): (Table, String)| {
                effect_sink(
                    &error_effects,
                    &error_config,
                    HostEffect::ErrorLog { message },
                )
            })?,
        )?;
        let attribute_effects = effects.clone();
        let attribute_config = config.clone();
        let property_attributes = crate::properties::install(
            &lua,
            &c4,
            &package.metadata,
            Rc::new(move |effect| effect_sink(&attribute_effects, &attribute_config, effect)),
            config.max_effect_bytes,
        )?;
        crate::utility::install(&lua, &c4, config.max_effect_bytes)?;
        crate::crypto_api::install(&lua, &c4, config.max_effect_bytes)?;
        if config.persistence_database.is_some() && config.persistence_path.is_some() {
            return Err(RuntimeError::InvalidConfig(
                "select only one driver persistence backend",
            ));
        }
        if config.persistence_database.is_some() {
            crate::native_persistence::install(&lua, &c4, &config)?;
        } else {
            crate::persistence::install(&lua, &c4, &config)?;
        }
        crate::filesystem::install(&lua, &c4, config.filesystem.as_ref(), config.device_id)?;
        let network = crate::network::install(&lua, &c4, config.network.as_ref())?;
        let variable_effects = effects.clone();
        let variable_config = config.clone();
        let variables = crate::variables::install(
            &lua,
            &c4,
            config.device_id,
            Rc::new(move |effect| effect_sink(&variable_effects, &variable_config, effect)),
            config.max_effect_bytes,
            listener_notify,
        )?;
        let timer_effects = effects.clone();
        let timer_config = config.clone();
        let timers = crate::timers::install(
            &lua,
            &c4,
            Rc::new(move |effect| effect_sink(&timer_effects, &timer_config, effect)),
        )?;
        // print() is captured as a bounded host effect rather than writing
        // potentially sensitive driver state directly to the process console.
        let print_effects = effects.clone();
        let print_config = config.clone();
        lua.globals().set(
            "print",
            lua.create_function(move |lua, args: MultiValue| {
                let tostring: Function = lua.globals().get("tostring")?;
                let mut message = String::new();
                for (index, value) in args.into_iter().enumerate() {
                    // tostring returns a Lua-owned handle. Check its size before
                    // cloning into the Rust heap, including repeated aliases.
                    let value = tostring.call::<mlua::String>(value)?;
                    let needed = value
                        .as_bytes()
                        .len()
                        .saturating_add(usize::from(index > 0));
                    if message.len().saturating_add(needed) > print_config.max_effect_bytes {
                        return Err(mlua::Error::RuntimeError(
                            "driver host effect limit exceeded".into(),
                        ));
                    }
                    if index > 0 {
                        message.push('\t');
                    }
                    message.push_str(&value.to_str()?);
                }
                effect_sink(
                    &print_effects,
                    &print_config,
                    HostEffect::DebugLog { message },
                )
            })?,
        )?;
        let metatable = lua.create_table()?;
        metatable.set(
            "__index",
            lua.create_function(|_, (_this, api): (Table, String)| -> mlua::Result<Value> {
                Err(mlua::Error::RuntimeError(format!(
                    "unsupported Control4 API: C4:{api}"
                )))
            })?,
        )?;
        c4.set_metatable(Some(metatable))?;
        lua.globals().set("C4", c4)?;
        let runtime = Self {
            lua,
            config,
            remaining,
            effects,
            variables,
            timers,
            property_attributes,
            network,
            allow_execute,
        };
        runtime
            .lua
            .load(source)
            .set_name("driver")
            .set_mode(ChunkMode::Text)
            .exec()?;
        Ok(runtime)
    }

    fn reset_budget(&self) {
        self.remaining.set(self.config.instruction_limit);
    }

    /// Calls an optional DriverWorks lifecycle callback. The boolean distinguishes
    /// a missing callback from one that executed successfully.
    pub fn lifecycle(&self, callback: &str) -> Result<bool, RuntimeError> {
        self.reset_budget();
        match self.lua.globals().get::<Value>(callback)? {
            Value::Nil => Ok(false),
            Value::Function(f) => {
                f.call::<()>(())?;
                Ok(true)
            }
            _ => Err(
                mlua::Error::RuntimeError(format!("callback {callback} is not a function")).into(),
            ),
        }
    }

    pub fn execute_command(
        &self,
        command: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<bool, RuntimeError> {
        self.reset_budget();
        crate::routing::execute(
            &self.lua,
            command,
            params,
            self.allow_execute.get(),
            self.config.memory_limit_bytes,
        )
        .map_err(Into::into)
    }

    /// Updates the property before invoking OnPropertyChanged, matching the
    /// convention used by drivers that read Properties[name].
    pub fn property_changed(&self, name: &str, value: &str) -> Result<bool, RuntimeError> {
        let props: Table = self.lua.globals().get("Properties")?;
        if !props.contains_key(name)? {
            return Err(
                mlua::Error::RuntimeError(format!("unknown driver property: {name}")).into(),
            );
        }
        props.set(name, value)?;
        self.reset_budget();
        match self.lua.globals().get::<Value>("OnPropertyChanged")? {
            Value::Nil => Ok(false),
            Value::Function(f) => {
                f.call::<()>(name)?;
                Ok(true)
            }
            _ => {
                Err(mlua::Error::RuntimeError("OnPropertyChanged is not a function".into()).into())
            }
        }
    }

    pub fn received_from_proxy(
        &self,
        binding_id: u32,
        command: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<bool, RuntimeError> {
        self.reset_budget();
        match self.lua.globals().get::<Value>("ReceivedFromProxy")? {
            Value::Nil => Ok(false),
            Value::Function(f) => {
                f.call::<()>((binding_id, command, self.lua.to_value(params)?))?;
                Ok(true)
            }
            _ => {
                Err(mlua::Error::RuntimeError("ReceivedFromProxy is not a function".into()).into())
            }
        }
    }

    /// Deliver an external change only to the variable's owning driver.
    /// The native C4BaseDriver filters device identity before dispatching;
    /// DriverWorks OnVariableChanged receives the declared name and reads the
    /// new value from Variables. Self writes keep their existing no-callback path.
    /// https://snap-one.github.io/docs-driverworks-api/#onvariablechanged
    pub fn variable_changed(
        &self,
        device_id: u32,
        variable_id: u32,
        value: &str,
    ) -> Result<bool, RuntimeError> {
        if device_id != self.config.device_id {
            return Ok(false);
        }
        let name = {
            let store = self.variables.borrow();
            let Some(variable) = store.values.get(&variable_id) else {
                return Ok(false);
            };
            if value.len() > self.config.max_effect_bytes
                || !crate::variables::valid(value, &variable.kind)
            {
                return Err(mlua::Error::RuntimeError(
                    "invalid external driver variable value".into(),
                )
                .into());
            }
            variable.name.clone()
        };
        // Release the Rust store borrow before Lua can reenter C4:GetVariable.
        self.reset_budget();
        let variables: Table = self.lua.globals().get("Variables")?;
        variables.set(name.as_str(), value)?;
        let mut store = self.variables.borrow_mut();
        let variable = store
            .values
            .get_mut(&variable_id)
            .filter(|v| v.name == name)
            .ok_or_else(|| {
                mlua::Error::RuntimeError("variable was removed or replaced during delivery".into())
            })?;
        variable.value = value.into();
        drop(store);
        match self.lua.globals().get::<Value>("OnVariableChanged")? {
            Value::Nil => Ok(false),
            Value::Function(callback) => {
                callback.call::<()>(name)?;
                Ok(true)
            }
            _ => {
                Err(mlua::Error::RuntimeError("OnVariableChanged is not a function".into()).into())
            }
        }
    }

    pub fn property(&self, name: &str) -> Result<Option<String>, RuntimeError> {
        Ok(self.lua.globals().get::<Table>("Properties")?.get(name)?)
    }

    pub fn watched_variable_changed(
        &self,
        device_id: u32,
        variable_id: u32,
        value: &str,
    ) -> Result<bool, RuntimeError> {
        self.reset_budget();
        crate::listeners::watched(
            &self.lua,
            device_id,
            variable_id,
            value,
            self.config.max_effect_bytes,
        )
        .map_err(Into::into)
    }

    /// Current raw DriverWorks property attributes. Attribute 1 hides the
    /// declared property in Composer; other bits are retained without assigning
    /// unverified meanings. Captured updates are not UI delivery receipts.
    pub fn property_attributes(&self, name: &str) -> Option<u32> {
        self.property_attributes.borrow().get(name).copied()
    }

    pub fn drain_effects(&self) -> Vec<HostEffect> {
        take_effects(&self.effects)
    }

    pub fn variables(&self) -> Vec<crate::DriverVariable> {
        self.variables.borrow().values.values().cloned().collect()
    }

    /// Serves due legacy and modern timer callbacks from the host event loop. Scheduling
    /// is real VM state; callers must drive this method while the driver lives.
    pub fn poll_timers(&self) -> Result<u32, RuntimeError> {
        self.poll_network()?;
        self.reset_budget();
        let now = self.timers.borrow().current_ms();
        crate::timers::poll(&self.lua, &self.timers, now, true).map_err(Into::into)
    }

    /// Explicit elapsed clock injection for deterministic compatibility probes.
    pub fn poll_timers_at(&self, elapsed_ms: u64) -> Result<u32, RuntimeError> {
        self.poll_network()?;
        self.reset_budget();
        crate::timers::poll(&self.lua, &self.timers, elapsed_ms, false).map_err(Into::into)
    }

    /// Poll explicitly enabled network connections and invoke their callbacks.
    pub fn poll_network(&self) -> Result<u32, RuntimeError> {
        self.reset_budget();
        crate::network::poll(&self.lua, &self.network).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PackageLimits;

    fn package(source: &str) -> DriverPackage {
        DriverPackage::from_xml(&format!("<devicedata><config><properties><property><name>Status</name><default>Idle</default></property></properties><script><![CDATA[{source}]]></script></config></devicedata>"), PackageLimits::default()).unwrap()
    }

    #[test]
    fn executes_real_lua51_lifecycle_and_proxy_callback() {
        let p = package(
            "assert(_VERSION == 'Lua 5.1'); function OnDriverInit() C4:UpdateProperty('Status', tostring(C4:GetDeviceID())) end; function ReceivedFromProxy(id, command, params) C4:SendToProxy(id, command, params, 'NOTIFY') end",
        );
        let runtime = DriverRuntime::new(
            &p,
            RuntimeConfig {
                device_id: 42,
                ..RuntimeConfig::default()
            },
        )
        .unwrap();
        assert!(runtime.lifecycle("OnDriverInit").unwrap());
        assert_eq!(runtime.property("Status").unwrap().as_deref(), Some("42"));
        assert!(!runtime.lifecycle("OnDriverLateInit").unwrap());
        runtime
            .received_from_proxy(
                5001,
                "ON",
                &BTreeMap::from([("LEVEL".into(), "100".into())]),
            )
            .unwrap();
        let effects = runtime.drain_effects();
        assert!(
            matches!(&effects[1], HostEffect::SendToProxy { binding_id: 5001, params, .. } if params["LEVEL"] == "100")
        );
    }

    #[test]
    fn missing_api_fails_and_encrypted_source_never_executes() {
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() C4:MediaSearch() end"),
            RuntimeConfig::default(),
        )
        .unwrap();
        assert!(
            runtime
                .lifecycle("OnDriverInit")
                .unwrap_err()
                .to_string()
                .contains("unsupported Control4 API: C4:MediaSearch")
        );
        let p = DriverPackage::from_xml(
            "<devicedata><config><script file='driver.lua' encryption='2'/></config></devicedata>",
            PackageLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            DriverRuntime::new(&p, RuntimeConfig::default()),
            Err(RuntimeError::EncryptedScript(_))
        ));
    }

    #[test]
    fn bounds_instructions_host_effects_and_lua_memory() {
        let cfg = RuntimeConfig {
            instruction_limit: 10_000,
            ..RuntimeConfig::default()
        };
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() while true do end end"),
            cfg.clone(),
        )
        .unwrap();
        assert!(
            runtime
                .lifecycle("OnDriverInit")
                .unwrap_err()
                .to_string()
                .contains("instruction limit")
        );
        let cfg = RuntimeConfig {
            max_effects: 2,
            ..cfg
        };
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() for i=1,3 do C4:DebugLog('hello') end end"),
            cfg,
        )
        .unwrap();
        assert!(
            runtime
                .lifecycle("OnDriverInit")
                .unwrap_err()
                .to_string()
                .contains("effect limit")
        );
        let cfg = RuntimeConfig {
            memory_limit_bytes: 1 << 20,
            ..RuntimeConfig::default()
        };
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() local x = string.rep('x', 4000000) end"),
            cfg,
        )
        .unwrap();
        assert!(runtime.lifecycle("OnDriverInit").is_err());
    }

    #[test]
    fn isolates_globals_and_blocks_host_access() {
        let source = "assert(io == nil and os == nil and package == nil and debug == nil); assert(pcall == nil and coroutine == nil); function OnDriverInit() C4:UpdateProperty('Status', 'Changed') end";
        let a = DriverRuntime::new(&package(source), RuntimeConfig::default()).unwrap();
        let b = DriverRuntime::new(&package(source), RuntimeConfig::default()).unwrap();
        a.lifecycle("OnDriverInit").unwrap();
        assert_eq!(b.property("Status").unwrap().as_deref(), Some("Idle"));
    }

    #[test]
    fn delivers_updated_property_and_command_parameters_to_callbacks() {
        let source = "function OnPropertyChanged(name) C4:DebugLog(name .. '=' .. Properties[name]) end; function ExecuteCommand(command, params) C4:SendToProxy(5001, command, params) end";
        let runtime = DriverRuntime::new(&package(source), RuntimeConfig::default()).unwrap();
        assert!(runtime.property_changed("Status", "Ready").unwrap());
        assert!(
            runtime
                .execute_command(
                    "SET_LEVEL",
                    &BTreeMap::from([("LEVEL".into(), "37".into())])
                )
                .unwrap()
        );
        let effects = runtime.drain_effects();
        assert_eq!(
            effects[0],
            HostEffect::DebugLog {
                message: "Status=Ready".into()
            }
        );
        assert!(
            matches!(&effects[1], HostEffect::SendToProxy { command, params, message_type: None, .. } if command == "SET_LEVEL" && params["LEVEL"] == "37")
        );
        assert!(runtime.property_changed("Missing", "x").is_err());
    }

    #[test]
    fn bounds_source_execution_and_host_payload_bytes() {
        let cfg = RuntimeConfig {
            instruction_limit: 10_000,
            ..RuntimeConfig::default()
        };
        let error = DriverRuntime::new(&package("while true do end"), cfg)
            .err()
            .unwrap();
        assert!(error.to_string().contains("instruction limit"));
        let cfg = RuntimeConfig {
            max_effect_bytes: 10,
            ..RuntimeConfig::default()
        };
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() C4:DebugLog('a message too long') end"),
            cfg,
        )
        .unwrap();
        assert!(
            runtime
                .lifecycle("OnDriverInit")
                .unwrap_err()
                .to_string()
                .contains("effect limit")
        );
        assert!(runtime.drain_effects().is_empty());
    }

    #[test]
    fn rejects_luajit_requests_and_serialization_amplification() {
        let p = DriverPackage::from_xml(
            "<devicedata><config><script jit='1'>return</script></config></devicedata>",
            PackageLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            DriverRuntime::new(&p, RuntimeConfig::default()),
            Err(RuntimeError::LuaJitNotSupported)
        ));
        let encrypted_jit = DriverPackage::from_xml(
            "<devicedata><config><script jit='1' encryption='1'>unused</script></config></devicedata>",
            PackageLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            DriverRuntime::new(&encrypted_jit, RuntimeConfig::default()),
            Err(RuntimeError::LuaJitNotSupported)
        ));
        for (source, expected) in [
            (
                "function OnDriverInit() local t = {}; for i=1,25 do t={a=t,b=t} end; C4:SendToProxy(5001, 'x', t) end",
                "depth/node limit",
            ),
            (
                "function OnDriverInit() local t = {}; for i=1,100 do t={a=t} end; C4:SendToProxy(5001, 'x', t) end",
                "depth/node limit",
            ),
            (
                "function OnDriverInit() local t = {}; t.a=t; C4:SendToProxy(5001, 'x', t) end",
                "recursive proxy parameter",
            ),
        ] {
            let runtime = DriverRuntime::new(&package(source), RuntimeConfig::default()).unwrap();
            let error = runtime.lifecycle("OnDriverInit").unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
            assert!(runtime.drain_effects().is_empty());
        }
        let cfg = RuntimeConfig {
            max_effect_bytes: 100,
            ..RuntimeConfig::default()
        };
        let runtime = DriverRuntime::new(
            &package("function OnDriverInit() local s=string.rep('x', 60); print(s,s,s,s) end"),
            cfg,
        )
        .unwrap();
        assert!(
            runtime
                .lifecycle("OnDriverInit")
                .unwrap_err()
                .to_string()
                .contains("effect limit")
        );
        assert!(runtime.drain_effects().is_empty());
    }
}
