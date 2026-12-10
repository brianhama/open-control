//! A bounded supervisor for a separate i386 process that executes native C4Ls.
//!
//! The worker loads real modules and invokes proven ABI callbacks. A successful
//! factory is distinct from a functioning lifecycle: missing controller services
//! remain explicit, and `initialize` returns an error until real services exist.
//! This crate never maps native driver code into the Rust controller process.
#![forbid(unsafe_code)]

pub mod bindings;
pub mod command;
pub mod project;
pub mod variables;
pub use command::{NativeCommand, NativeCommandParameter, NativeCommandReport, NativeCommandValue};
pub use project::NativeProjectItem;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const MAGIC: &[u8; 4] = b"C4NW";
const VERSION: u16 = 1;
const MAX_PAYLOAD: usize = 1024 * 1024;
const EVENT: u16 = 0x4000;
const SERVICE_REQUEST: u16 = 0x4001;
const SERVICE_REPLY: u16 = 0x4002;
const UNSUPPORTED_SERVICE: u16 = 0x4003;

/// A native read can find SQL NULL and leave the caller's existing string intact.
/// `Value(Vec::new())` instead replaces that string with an empty value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersistenceReadOutcome {
    Missing,
    Value(Vec<u8>),
    Unchanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistenceReadProbe {
    pub present: bool,
    pub output: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePollReport {
    pub handlers: usize,
    pub timer_callbacks: usize,
    pub active_timers: usize,
}

/// A real controller service implementation. It must not reacquire a controller
/// lock held by its caller. Calls run on a separate bounded-channel thread; a
/// deadline abandons the native operation but cannot forcibly cancel Rust code.
pub trait HostServices: Send + 'static {
    fn persistence_read(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<Option<Vec<u8>>, String>;
    fn persistence_read_outcome(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<PersistenceReadOutcome, String> {
        self.persistence_read(device_id, key, encrypted)
            .map(|value| match value {
                Some(value) => PersistenceReadOutcome::Value(value),
                None => PersistenceReadOutcome::Missing,
            })
    }
    /// Persistence slot6. Implementations must select an explicit
    /// writable working store; the default cannot mutate controller state.
    fn persistence_write(
        &mut self,
        _device_id: u32,
        _key: &[u8],
        _value: &[u8],
        _encrypted: bool,
    ) -> Result<bool, String> {
        Err("native persistence writes are unavailable".into())
    }
    fn track_native_driver(&mut self, _device_id: u32) -> Result<NativeDriverReference, String> {
        Err("native driver tracking provider is unavailable".into())
    }
    fn register_binding(&mut self, _definition: NativeBindingDefinition) -> Result<i32, String> {
        Err("native binding registration provider is unavailable".into())
    }
    fn add_binding_class(&mut self, _definition: NativeBindingClass) -> Result<i32, String> {
        Err("native binding class provider is unavailable".into())
    }
    fn project_loading(&mut self) -> Result<bool, String> {
        Err("native project lifecycle provider is unavailable".into())
    }
    fn din_rail_arc_fault(&mut self) -> Result<bool, String> {
        Err("native project arc-fault getter is unavailable".into())
    }
    fn keycap_finish(&mut self) -> Result<i32, String> {
        Err("native project keycap getter is unavailable".into())
    }
    fn keypad_color(&mut self, _index: u32) -> Result<Vec<u8>, String> {
        Err("native project keypad color getter is unavailable".into())
    }
    fn items_by_control_tag(&mut self, _tag: &[u8]) -> Result<Vec<u32>, String> {
        Err("native project control-tag traversal is unavailable".into())
    }
    /// Project slot58: type9 items whose actual loaded DriverItem
    /// reports exactly lua_gen. This returns values, never native pointers.
    fn lua_agent_items(&mut self) -> Result<Vec<NativeProjectItem>, String> {
        Err("native Project agent-item query is unavailable".into())
    }
    /// ISystemItem slot8 / Project slot57: root first, then every
    /// descendant in retained native parent-index order. Missing root is empty.
    fn project_item_subtree_ids(&mut self, _device_id: u32) -> Result<Vec<u32>, String> {
        Err("native Project item-subtree query is unavailable".into())
    }
    fn native_driver_ids(&mut self) -> Result<Vec<u32>, String> {
        Err("native interface graph registry is unavailable".into())
    }
    fn project_item_exists(&mut self, _device_id: u32) -> Result<bool, String> {
        Err("native project item lookup provider is unavailable".into())
    }
    fn register_variable(&mut self, _definition: NativeVariableDefinition) -> Result<i32, String> {
        Err("native runtime variable provider is unavailable".into())
    }
    fn persistence_delete(&mut self, _device_id: u32, _key: &[u8]) -> Result<bool, String> {
        Err("native persistence delete provider is unavailable".into())
    }
    fn persistence_clear(&mut self, _device_id: u32) -> Result<bool, String> {
        Err("native persistence clear provider is unavailable".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeVariableDefinition {
    pub device_id: u32,
    pub variable_id: u32,
    pub name: Vec<u8>,
    pub variable_type: i32,
    pub value: Vec<u8>,
    pub readonly: bool,
    pub hidden: bool,
    pub extra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeBindingClass {
    pub device_id: u32,
    pub binding_id: u32,
    pub name: Vec<u8>,
    pub opaque_word: u32,
    pub auto_bind: bool,
    pub exclude_id: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeBindingDefinition {
    pub device_id: u32,
    pub binding_id: u32,
    pub binding_type: i32,
    pub name: Vec<u8>,
    pub provider: bool,

    pub hidden: u32,
    pub auto_bind_key: Vec<u8>,
    pub extra_info: Vec<u8>,
}

/// References to native objects in another process must fail explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeDriverReference {
    Missing,
    CurrentDriver,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverTrackingReport {
    pub context_matches: bool,
    pub weak_entries: usize,
    pub live_entries: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownReport {
    pub release_remaining: Option<u32>,
    #[serde(default)]
    pub tracked_weak_entries: Option<usize>,
    #[serde(default)]
    pub tracked_live_entries: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializationAttempt {
    pub native_result: i32,
    pub lifecycle_ready: bool,
    pub missing_services: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "service")]
enum WireHostRequest {
    #[serde(rename = "persistence.delete")]
    PersistenceDelete { device_id: u32, key_hex: String },
    #[serde(rename = "persistence.clear")]
    PersistenceClear { device_id: u32 },
    #[serde(rename = "persistence.write")]
    PersistenceWrite {
        device_id: u32,
        key_hex: String,
        value_hex: String,
        encrypted: bool,
    },
    #[serde(rename = "persistence.read")]
    PersistenceRead {
        device_id: u32,
        key_hex: String,
        encrypted: bool,
    },
    #[serde(rename = "driver.track")]
    DriverTrack { device_id: u32 },
    #[serde(rename = "binding.register")]
    BindingRegister {
        device_id: u32,
        binding_id: u32,
        binding_type: i32,
        name_hex: String,
        provider: bool,
        hidden: u32,
        auto_bind_key_hex: String,
        extra_info_hex: String,
    },
    #[serde(rename = "binding.add_class")]
    BindingAddClass {
        device_id: u32,
        binding_id: u32,
        name_hex: String,
        opaque_word: u32,
        auto_bind: bool,
        exclude_id_hex: String,
    },
    #[serde(rename = "project.is_loading")]
    ProjectLoading,
    #[serde(rename = "project.setting.arc_fault")]
    ProjectArcFault,
    #[serde(rename = "project.setting.keycap_finish")]
    ProjectKeycapFinish,
    #[serde(rename = "project.setting.keypad_color")]
    ProjectKeypadColor { index: u32 },
    #[serde(rename = "project.items_by_control_tag")]
    ItemsByControlTag { tag_hex: String },
    #[serde(rename = "project.lua_agents")]
    LuaAgentItems,
    #[serde(rename = "project.item_subtree")]
    ProjectItemSubtree { device_id: u32 },
    #[serde(rename = "driver.ids")]
    NativeDriverIds,
    #[serde(rename = "project.item_exists")]
    ProjectItemExists { device_id: u32 },
    #[serde(rename = "variable.register")]
    VariableRegister {
        device_id: u32,
        variable_id: u32,
        name_hex: String,
        variable_type: i32,
        value_hex: String,
        readonly: bool,
        hidden: bool,
        extra_hex: String,
    },
}
enum HostRequest {
    LuaAgentItems,
    ProjectItemSubtree {
        device_id: u32,
    },
    NativeDriverIds,
    ProjectArcFault,
    ProjectKeycapFinish,
    ProjectKeypadColor {
        index: u32,
    },
    ItemsByControlTag {
        tag: Vec<u8>,
    },
    PersistenceDelete {
        device_id: u32,
        key: Vec<u8>,
    },
    PersistenceClear {
        device_id: u32,
    },
    PersistenceWrite {
        device_id: u32,
        key: Vec<u8>,
        value: Vec<u8>,
        encrypted: bool,
    },
    PersistenceRead {
        device_id: u32,
        key: Vec<u8>,
        encrypted: bool,
    },
    DriverTrack {
        device_id: u32,
    },
    BindingRegister(NativeBindingDefinition),
    BindingAddClass(NativeBindingClass),
    ProjectLoading,
    ProjectItemExists {
        device_id: u32,
    },
    VariableRegister(NativeVariableDefinition),
}
struct HostBroker {
    requests: mpsc::SyncSender<HostRequest>,
    replies: mpsc::Receiver<Result<PersistenceReadOutcome, String>>,
}

#[derive(Clone, Debug)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Only these environment entries are passed when `clear_environment` is true.
    pub environment: Vec<(OsString, OsString)>,
    pub clear_environment: bool,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            environment: Vec::new(),
            clear_environment: true,
        }
    }
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        if self.clear_environment {
            command.env_clear();
        }
        command.envs(self.environment.iter().cloned());
        command
    }
}

#[derive(Clone, Debug)]
pub struct WorkerConfig {
    pub command: CommandSpec,
    /// Required for a container launcher whose child process can outlive its CLI.
    /// For example, `docker stop --time 1 <unique-container-name>`.
    pub cleanup: Option<CommandSpec>,
    pub operation_timeout: Duration,
    pub max_frame_bytes: usize,
    pub max_events_per_operation: usize,
    pub max_event_bytes_per_operation: usize,
    pub max_stderr_bytes: usize,
}

impl WorkerConfig {
    pub fn new(command: CommandSpec) -> Self {
        Self {
            command,
            cleanup: None,
            operation_timeout: Duration::from_secs(5),
            max_frame_bytes: MAX_PAYLOAD,
            max_events_per_operation: 1024,
            max_event_bytes_per_operation: 4 * MAX_PAYLOAD,
            max_stderr_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InitializationPhase {
    FactoryConstructed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializationReport {
    pub phase: InitializationPhase,
    pub module: String,
    pub callback_support: Vec<String>,
    pub lifecycle_ready: bool,
    pub missing_services: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum NativeError {
    #[error("native worker I/O: {0}")]
    Io(#[from] io::Error),
    #[error("native worker protocol: {0}")]
    Protocol(String),
    #[error("native worker operation deadline exceeded")]
    Timeout,
    #[error("native worker exited before replying: {0}")]
    WorkerExited(String),
    #[error("native worker stderr limit exceeded")]
    StderrLimit,
    #[error("native operation failed: {0}")]
    Operation(String),
    #[error("native service {service} slot {slot} is not implemented")]
    UnsupportedService { service: String, slot: u32 },
    #[error("native lifecycle unavailable: {0:?}")]
    LifecycleUnavailable(InitializationReport),
}

#[derive(Debug)]
struct Packet {
    operation: u16,
    id: u32,
    payload_bytes: usize,
    value: Value,
}

fn read_packet(reader: &mut impl Read, limit: usize) -> Result<Packet, NativeError> {
    let mut header = [0u8; 16];
    reader.read_exact(&mut header)?;
    let version = u16::from_be_bytes([header[4], header[5]]);
    if &header[..4] != MAGIC || version != VERSION {
        return Err(NativeError::Protocol("invalid magic or version".into()));
    }
    let operation = u16::from_be_bytes([header[6], header[7]]);
    let id = u32::from_be_bytes(header[8..12].try_into().expect("four bytes"));
    let length = u32::from_be_bytes(header[12..16].try_into().expect("four bytes")) as usize;
    if id == 0 || length > limit || length > MAX_PAYLOAD {
        return Err(NativeError::Protocol(
            "zero request id or oversized frame".into(),
        ));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let value = serde_json::from_slice(&body).map_err(|e| NativeError::Protocol(e.to_string()))?;
    Ok(Packet {
        operation,
        id,
        payload_bytes: length,
        value,
    })
}

fn encode_request(operation: u16, id: u32, payload: &[u8]) -> Result<Vec<u8>, NativeError> {
    // Current operations have no payload or one restricted <=255-byte basename.
    if id == 0 || operation >= EVENT || payload.len() > MAX_PAYLOAD {
        return Err(NativeError::Protocol("invalid request".into()));
    }
    let mut output = Vec::with_capacity(16 + payload.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&VERSION.to_be_bytes());
    output.extend_from_slice(&operation.to_be_bytes());
    output.extend_from_slice(&id.to_be_bytes());
    output.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    output.extend_from_slice(payload);
    Ok(output)
}

fn valid_module(module: &str) -> bool {
    module.len() > 4
        && module.len() <= 255
        && module.ends_with(".c4l")
        && !module.contains("..")
        && module
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn decode_service_hex(value: &str) -> Result<Vec<u8>, NativeError> {
    decode_service_hex_limited(value, 65536)
}

fn decode_service_hex_limited(value: &str, max_bytes: usize) -> Result<Vec<u8>, NativeError> {
    if value.len() / 2 > max_bytes || !value.len().is_multiple_of(2) {
        return Err(NativeError::Protocol(
            "invalid or oversized native byte field".into(),
        ));
    }
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let digit = |c: u8| match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                _ => None,
            };
            digit(pair[0])
                .zip(digit(pair[1]))
                .map(|(a, b)| a * 16 + b)
                .ok_or_else(|| NativeError::Protocol("invalid native byte field hex".into()))
        })
        .collect()
}

pub struct NativeSession {
    config: WorkerConfig,
    child: Child,
    writes: Option<mpsc::SyncSender<Vec<u8>>>,
    write_results: mpsc::Receiver<io::Result<()>>,
    packets: mpsc::Receiver<Result<Packet, NativeError>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    stderr_overflow: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    next_id: u32,
    report: Option<InitializationReport>,
    events: Vec<Value>,
    finished: bool,
    cleanup_ran: bool,
    provider: Option<HostBroker>,
    shutdown_report: Option<ShutdownReport>,
    director_context: bool,
    binding_manager: bool,
    system_events: bool,
    variable_manager: bool,
    get_items: bool,
    driver_manager: bool,
    project_service: bool,
}

impl NativeSession {
    pub fn spawn(config: WorkerConfig) -> Result<Self, NativeError> {
        Self::spawn_internal(config, None)
    }

    pub fn spawn_with_services(
        config: WorkerConfig,
        services: Box<dyn HostServices>,
    ) -> Result<Self, NativeError> {
        Self::spawn_internal(config, Some(services))
    }

    fn spawn_internal(
        config: WorkerConfig,
        services: Option<Box<dyn HostServices>>,
    ) -> Result<Self, NativeError> {
        if config.operation_timeout.is_zero()
            || config.max_frame_bytes == 0
            || config.max_frame_bytes > MAX_PAYLOAD
            || config.max_events_per_operation == 0
            || config.max_events_per_operation > 4096
            || config.max_stderr_bytes == 0
            || config.max_event_bytes_per_operation == 0
            || config.max_event_bytes_per_operation > 16 * MAX_PAYLOAD
            || config.max_stderr_bytes > 16 * MAX_PAYLOAD
        {
            return Err(NativeError::Protocol("invalid supervisor limits".into()));
        }
        let mut child = config
            .command
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().expect("piped stdin");
        let mut output = child.stdout.take().expect("piped stdout");
        let mut error = child.stderr.take().expect("piped stderr");
        let stopped = Arc::new(AtomicBool::new(false));
        let reader_stop = Arc::clone(&stopped);
        let (writes, requests) = mpsc::sync_channel::<Vec<u8>>(1);
        let (write_sender, write_results) = mpsc::sync_channel(1);
        thread::spawn(move || {
            while let Ok(bytes) = requests.recv() {
                let result = input.write_all(&bytes).and_then(|()| input.flush());
                let failed = result.is_err();
                if write_sender.send(result).is_err() || failed {
                    return;
                }
            }
        });
        let (sender, packets) = mpsc::sync_channel(1);
        let frame_limit = config.max_frame_bytes;
        thread::spawn(move || {
            loop {
                let packet = read_packet(&mut output, frame_limit);
                let terminal = packet.is_err();
                let mut pending = packet;
                loop {
                    if reader_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match sender.try_send(pending) {
                        Ok(()) => break,
                        Err(mpsc::TrySendError::Disconnected(_)) => return,
                        Err(mpsc::TrySendError::Full(value)) => {
                            pending = value;
                            thread::sleep(Duration::from_millis(2));
                        }
                    }
                }
                if terminal {
                    return;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let stderr_sink = Arc::clone(&stderr);
        let stderr_overflow = Arc::new(AtomicBool::new(false));
        let overflow = Arc::clone(&stderr_overflow);
        let stderr_limit = config.max_stderr_bytes;
        thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match error.read(&mut buffer) {
                    Ok(0) | Err(_) => return,
                    Ok(count) => {
                        if let Ok(mut sink) = stderr_sink.lock() {
                            let available = stderr_limit.saturating_sub(sink.len());
                            sink.extend_from_slice(&buffer[..count.min(available)]);
                            if count > available {
                                overflow.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
        });
        let provider = services.map(|mut services| {
            let (requests, receive) = mpsc::sync_channel::<HostRequest>(1);
            let (send, replies) = mpsc::sync_channel(1);
            thread::spawn(move || {
                while let Ok(request) = receive.recv() {
                    let result = match request {
                        HostRequest::LuaAgentItems => {
                            services.lua_agent_items().and_then(|items| {
                                project::encode_items(items, frame_limit.saturating_sub(1))
                                    .map(PersistenceReadOutcome::Value)
                            })
                        }
                        HostRequest::ProjectItemSubtree { device_id } => services
                            .project_item_subtree_ids(device_id)
                            .and_then(|ids| {
                                project::encode_subtree(
                                    device_id,
                                    ids,
                                    frame_limit.saturating_sub(1),
                                )
                                .map(PersistenceReadOutcome::Value)
                            }),
                        HostRequest::NativeDriverIds => {
                            services.native_driver_ids().and_then(|ids| {
                                if ids.len() > 65536 {
                                    return Err("native driver result limit exceeded".into());
                                }
                                Ok(PersistenceReadOutcome::Value(
                                    ids.into_iter().flat_map(u32::to_be_bytes).collect(),
                                ))
                            })
                        }
                        HostRequest::ProjectArcFault => services
                            .din_rail_arc_fault()
                            .map(|value| PersistenceReadOutcome::Value(vec![u8::from(value)])),
                        HostRequest::ProjectKeycapFinish => services.keycap_finish().map(|value| {
                            PersistenceReadOutcome::Value(value.to_be_bytes().to_vec())
                        }),
                        HostRequest::ProjectKeypadColor { index } => {
                            services.keypad_color(index).and_then(|value| {
                                if value.len() > 65536 {
                                    Err("native keypad color output limit exceeded".into())
                                } else {
                                    Ok(PersistenceReadOutcome::Value(value))
                                }
                            })
                        }
                        HostRequest::ItemsByControlTag { tag } => {
                            services.items_by_control_tag(&tag).and_then(|ids| {
                                if ids.len() > 65536 {
                                    return Err("native control-tag result limit exceeded".into());
                                }
                                Ok(PersistenceReadOutcome::Value(
                                    ids.into_iter().flat_map(u32::to_be_bytes).collect(),
                                ))
                            })
                        }
                        HostRequest::PersistenceDelete { device_id, key } => services
                            .persistence_delete(device_id, &key)
                            .map(|deleted| PersistenceReadOutcome::Value(vec![u8::from(deleted)])),
                        HostRequest::PersistenceClear { device_id } => services
                            .persistence_clear(device_id)
                            .map(|cleared| PersistenceReadOutcome::Value(vec![u8::from(cleared)])),
                        HostRequest::PersistenceWrite {
                            device_id,
                            key,
                            value,
                            encrypted,
                        } => services
                            .persistence_write(device_id, &key, &value, encrypted)
                            .map(|written| PersistenceReadOutcome::Value(vec![u8::from(written)])),
                        HostRequest::PersistenceRead {
                            device_id,
                            key,
                            encrypted,
                        } => services.persistence_read_outcome(device_id, &key, encrypted),
                        HostRequest::DriverTrack { device_id } => services
                            .track_native_driver(device_id)
                            .map(|reference| match reference {
                                NativeDriverReference::Missing => PersistenceReadOutcome::Missing,
                                NativeDriverReference::CurrentDriver => {
                                    PersistenceReadOutcome::Value(Vec::new())
                                }
                            }),
                        HostRequest::BindingRegister(definition) => {
                            services.register_binding(definition).map(|result| {
                                PersistenceReadOutcome::Value(result.to_be_bytes().to_vec())
                            })
                        }
                        HostRequest::BindingAddClass(definition) => {
                            services.add_binding_class(definition).map(|result| {
                                PersistenceReadOutcome::Value(result.to_be_bytes().to_vec())
                            })
                        }
                        HostRequest::ProjectLoading => services
                            .project_loading()
                            .map(|loading| PersistenceReadOutcome::Value(vec![u8::from(loading)])),
                        HostRequest::ProjectItemExists { device_id } => services
                            .project_item_exists(device_id)
                            .map(|exists| PersistenceReadOutcome::Value(vec![u8::from(exists)])),
                        HostRequest::VariableRegister(definition) => {
                            services.register_variable(definition).map(|result| {
                                PersistenceReadOutcome::Value(result.to_be_bytes().to_vec())
                            })
                        }
                    };
                    if send.send(result).is_err() {
                        return;
                    }
                }
            });
            HostBroker { requests, replies }
        });
        let mut session = Self {
            config,
            child,
            writes: Some(writes),
            write_results,
            packets,
            stderr,
            stderr_overflow,
            stopped,
            next_id: 1,
            report: None,
            events: Vec::new(),
            finished: false,
            cleanup_ran: false,
            provider,
            shutdown_report: None,
            director_context: false,
            binding_manager: false,
            system_events: false,
            variable_manager: false,
            get_items: false,
            driver_manager: false,
            project_service: false,
        };
        let hello = session.request(1, &[])?;
        if hello.get("protocol").and_then(Value::as_u64) != Some(1)
            || hello.get("architecture").and_then(Value::as_str) != Some("i386")
            || hello.get("pointer_width").and_then(Value::as_u64) != Some(32)
        {
            return Err(NativeError::Protocol(
                "worker ABI handshake mismatch".into(),
            ));
        }
        if session.provider.is_some() {
            let configured = session.request(6, b"persistence.read")?;
            if configured.get("services") != Some(&serde_json::json!(["persistence.read"])) {
                return Err(NativeError::Protocol(
                    "worker service configuration mismatch".into(),
                ));
            }
        }
        Ok(session)
    }

    pub fn load(&mut self, module: &str) -> Result<InitializationReport, NativeError> {
        if !valid_module(module) || self.report.is_some() {
            return Err(NativeError::Protocol(
                "invalid module or already loaded".into(),
            ));
        }
        let value = self.request(2, module.as_bytes())?;
        let report: InitializationReport =
            serde_json::from_value(value).map_err(|e| NativeError::Protocol(e.to_string()))?;
        if report.module != module
            || report.lifecycle_ready
            || report.callback_support != ["GetDriverType"]
        {
            return Err(NativeError::Protocol(
                "unsupported worker capability report".into(),
            ));
        }
        self.report = Some(report.clone());
        Ok(report)
    }

    pub fn initialization_report(&self) -> Option<&InitializationReport> {
        self.report.as_ref()
    }

    pub fn enable_director_context(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() {
            return Err(NativeError::Operation(
                "Director context requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"director.context")?;
        if reply.get("services") != Some(&serde_json::json!(["director.context"])) {
            return Err(NativeError::Protocol(
                "Director context configuration mismatch".into(),
            ));
        }
        self.director_context = true;
        Ok(())
    }

    /// Expose only the BindingManager registration method. Descriptor
    /// definitions belong to a real runtime map, not fabricated SQL relations.
    pub fn enable_binding_manager(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() {
            return Err(NativeError::Operation(
                "BindingManager requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"binding.register")?;
        if reply.get("services") != Some(&serde_json::json!(["binding.register"])) {
            return Err(NativeError::Protocol(
                "BindingManager configuration mismatch".into(),
            ));
        }
        self.binding_manager = true;
        Ok(())
    }

    /// Enable a genuine local native node map and void unregister7.
    /// Node registration and MIB transport remain explicit unsupported methods.
    pub fn enable_mib_manager(&mut self) -> Result<(), NativeError> {
        if self.report.is_some() {
            return Err(NativeError::Operation(
                "MIBManager must be configured before loading".into(),
            ));
        }
        let reply = self.request(6, b"mib.unregister")?;
        if reply.get("services") != Some(&serde_json::json!(["mib.unregister"])) {
            return Err(NativeError::Protocol(
                "MIBManager configuration mismatch".into(),
            ));
        }
        Ok(())
    }

    /// Enable actual native callback registration and removal. This does not
    /// claim event payload construction or lifecycle readiness.
    pub fn enable_system_events(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() || self.system_events {
            return Err(NativeError::Operation(
                "SystemEventManager requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"system_events.register")?;
        if reply.get("services") != Some(&serde_json::json!(["system_events.register"])) {
            return Err(NativeError::Protocol(
                "SystemEventManager configuration mismatch".into(),
            ));
        }
        self.system_events = true;
        Ok(())
    }

    /// Enable runtime variable registration with real native callback
    /// retention. Change/listener delivery methods require their own contracts.
    pub fn enable_variable_manager(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() || self.variable_manager {
            return Err(NativeError::Operation(
                "VariableManager requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"variable.register")?;
        if reply.get("services") != Some(&serde_json::json!(["variable.register"])) {
            return Err(NativeError::Protocol(
                "VariableManager configuration mismatch".into(),
            ));
        }
        self.variable_manager = true;
        Ok(())
    }

    /// Use the worker's real steady timers and genuine native callback objects.
    /// Expirations run during explicit bounded `poll` transactions.
    pub fn enable_get_items(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() || self.get_items {
            return Err(NativeError::Operation(
                "IGetItems requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"project.items_by_control_tag")?;
        if reply.get("services") != Some(&serde_json::json!(["project.items_by_control_tag"])) {
            return Err(NativeError::Protocol(
                "IGetItems configuration mismatch".into(),
            ));
        }
        self.get_items = true;
        Ok(())
    }

    /// Enable interface queries against actual native objects in this worker.
    /// IDs belonging to another worker cannot be represented by C++ proxies.
    pub fn enable_driver_manager(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none() || self.report.is_some() || self.driver_manager {
            return Err(NativeError::Operation(
                "DriverManager requires a provider before loading".into(),
            ));
        }
        let reply = self.request(6, b"driver.interfaces")?;
        if reply.get("services") != Some(&serde_json::json!(["driver.interfaces"])) {
            return Err(NativeError::Protocol(
                "DriverManager configuration mismatch".into(),
            ));
        }
        self.driver_manager = true;
        Ok(())
    }

    /// Enable the Project58 and ISystemItem3/8 methods. The worker
    /// owns real shared objects; this does not enable unrelated Project slots.
    pub fn enable_project_service(&mut self) -> Result<(), NativeError> {
        if self.provider.is_none()
            || !self.director_context
            || self.report.is_some()
            || self.project_service
        {
            return Err(NativeError::Operation(
                "Project requires a provider and Director context before loading".into(),
            ));
        }
        let reply = self.request(6, b"project.native_items")?;
        if reply.get("services") != Some(&serde_json::json!(["project.native_items"])) {
            return Err(NativeError::Protocol(
                "Project configuration mismatch".into(),
            ));
        }
        self.project_service = true;
        Ok(())
    }

    /// Probe the real initialized driver's control-tag callback, preserving its
    /// original string bytes. This is not inferred from a library filename.
    pub fn probe_control_tag(&mut self) -> Result<Vec<u8>, NativeError> {
        let reply = self.request(18, &[])?;
        let hex = reply
            .get("tag_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid native control tag".into()))?;
        decode_service_hex(hex)
    }

    pub fn enable_native_timers(&mut self) -> Result<(), NativeError> {
        if !self.director_context || self.report.is_some() {
            return Err(NativeError::Operation(
                "native timers require Director context before loading".into(),
            ));
        }
        let reply = self.request(6, b"timers.native")?;
        if reply.get("services") != Some(&serde_json::json!(["timers.native"])) {
            return Err(NativeError::Protocol(
                "native timer configuration mismatch".into(),
            ));
        }
        Ok(())
    }

    pub fn poll(&mut self, duration: Duration) -> Result<NativePollReport, NativeError> {
        if !self.director_context || duration > Duration::from_secs(1) {
            return Err(NativeError::Operation(
                "native poll requires Director context and duration <=1 second".into(),
            ));
        }
        let reply = self.request(16, &(duration.as_millis() as u32).to_be_bytes())?;
        serde_json::from_value(reply).map_err(|error| NativeError::Protocol(error.to_string()))
    }

    /// Queue the zero-payload ProjectLoaded event using a real native
    /// SDK IResponse and SystemEventData base layout. The real host
    /// project must already have left its loading phase. Poll dispatches it.
    pub fn queue_project_loaded(&mut self) -> Result<Vec<u8>, NativeError> {
        if !self.director_context || !self.system_events {
            return Err(NativeError::Operation(
                "ProjectLoaded requires Director and SystemEventManager".into(),
            ));
        }
        let reply = self.request(17, &[])?;
        let hex = reply
            .get("response_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid native event serialization".into()))?;
        decode_service_hex_limited(hex, MAX_PAYLOAD)
    }

    /// Diagnostic: invoke Director slot55 and compare its actual
    /// io_context reference with slot143; report the native weak-ref graph.
    pub fn probe_driver_tracking(
        &mut self,
        device_id: u32,
    ) -> Result<DriverTrackingReport, NativeError> {
        let reply = self.request(9, &device_id.to_be_bytes())?;
        serde_json::from_value(reply).map_err(|e| NativeError::Protocol(e.to_string()))
    }
    pub fn events(&self) -> &[Value] {
        &self.events
    }
    /// Drain receipts exactly once, including partial output from a failed
    /// operation. This also prevents stale receipts after a failed write.
    pub fn take_events(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.events)
    }
    pub fn stderr(&self) -> Vec<u8> {
        self.stderr.lock().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn shutdown_report(&self) -> Option<&ShutdownReport> {
        self.shutdown_report.as_ref()
    }

    pub fn get_driver_type(&mut self) -> Result<i32, NativeError> {
        if self.report.is_none() {
            return Err(NativeError::Operation(
                "no native object constructed".into(),
            ));
        }
        let value = self.request(4, &[])?;
        value
            .get("driver_type")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| NativeError::Protocol("invalid native driver type".into()))
    }

    pub fn initialize(&mut self) -> Result<InitializationReport, NativeError> {
        let report = self
            .report
            .clone()
            .ok_or_else(|| NativeError::Operation("no native object constructed".into()))?;
        // The current worker cannot execute Initialize with an incomplete set of
        // required services. Surface that contract without an invented callback.
        match self.request(3, &[]) {
            Err(NativeError::Operation(message))
                if message == "native lifecycle services unavailable" =>
            {
                Err(NativeError::LifecycleUnavailable(report))
            }
            Err(error) => Err(error),
            Ok(_) => Err(NativeError::Protocol(
                "unexpected unsupported lifecycle success".into(),
            )),
        }
    }

    pub fn probe_initialize_with_xml(
        &mut self,
        device_id: u32,
        xml: &[u8],
    ) -> Result<InitializationAttempt, NativeError> {
        if self.report.is_none()
            || xml.is_empty()
            || xml.len() > self.config.max_frame_bytes.saturating_sub(4)
        {
            return Err(NativeError::Operation(
                "Initialize probe needs a native object and bounded XML".into(),
            ));
        }
        let mut payload = device_id.to_be_bytes().to_vec();
        payload.extend_from_slice(xml);
        let reply = self.request(10, &payload)?;
        let report: InitializationAttempt =
            serde_json::from_value(reply).map_err(|e| NativeError::Protocol(e.to_string()))?;
        if report.lifecycle_ready {
            return Err(NativeError::Protocol(
                "unproven lifecycle readiness in diagnostic".into(),
            ));
        }
        Ok(report)
    }

    /// Invoke actual callback slot26, `void LateInitialize()`, after a returned
    /// successful Initialize. The worker permits one attempt and reports only
    /// completion of that callback; this does not promote lifecycle readiness.
    pub fn late_initialize(&mut self) -> Result<(), NativeError> {
        if self.report.is_none() {
            return Err(NativeError::Operation(
                "LateInitialize requires a native object".into(),
            ));
        }
        let reply = self.request(19, &[])?;
        if reply
            .get("late_initialize_returned")
            .and_then(Value::as_bool)
            != Some(true)
        {
            return Err(NativeError::Protocol(
                "invalid native LateInitialize result".into(),
            ));
        }
        Ok(())
    }

    /// Construct a genuine SDK CCmdMessage and serialize its actual parameters.
    /// This diagnostic does not call a native driver or acknowledge a command.
    pub fn probe_command_message(
        &mut self,
        command: &NativeCommand,
    ) -> Result<Vec<u8>, NativeError> {
        if !self.variable_manager {
            return Err(NativeError::Operation(
                "native command message requires VariableManager".into(),
            ));
        }
        let payload = command.encode(self.config.max_frame_bytes)?;
        let reply = self.request(21, &payload)?;
        let hex = reply
            .get("message_xml_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid native command message result".into()))?;
        decode_service_hex_limited(hex, MAX_PAYLOAD / 2 - 128)
    }

    pub fn execute_command(
        &mut self,
        command: &NativeCommand,
    ) -> Result<NativeCommandReport, NativeError> {
        if self.report.is_none() || !self.variable_manager {
            return Err(NativeError::Operation(
                "native command requires a native object and VariableManager".into(),
            ));
        }
        let payload = command.encode(self.config.max_frame_bytes)?;
        let reply = self.request(20, &payload)?;
        let native_result = reply
            .get("native_result")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| {
                NativeError::Protocol("invalid native command callback result".into())
            })?;
        let hex = reply
            .get("return_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid native command return string".into()))?;
        Ok(NativeCommandReport {
            native_result,
            return_bytes: decode_service_hex_limited(hex, MAX_PAYLOAD / 2 - 128)?,
        })
    }

    /// Exercise the actual native partial IPersistence slot3 adapter. This is a
    /// diagnostic ABI call; it does not initialize a driver or claim lifecycle
    /// readiness. Exact output bytes, including embedded NULs, are retained.
    pub fn probe_persistence_read(
        &mut self,
        device_id: u32,
        key: &str,
    ) -> Result<Option<Vec<u8>>, NativeError> {
        self.probe_persistence_read_bytes(device_id, key.as_bytes())
    }

    pub fn probe_persistence_read_bytes(
        &mut self,
        device_id: u32,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, NativeError> {
        self.probe_persistence_read_encrypted_bytes(device_id, key, false)
    }

    /// Invokes the worker's actual Persistence slot6 using bounded
    /// binary input. Host errors remain errors; `false` is not a write receipt.
    pub fn probe_persistence_write(
        &mut self,
        device_id: u32,
        key: &[u8],
        value: &[u8],
        encrypted: bool,
    ) -> Result<bool, NativeError> {
        if self.provider.is_none() || key.len() > 65536 || value.len() > 256 * 1024 {
            return Err(NativeError::Operation(
                "persistence write provider missing or input limit".into(),
            ));
        }
        let mut payload = Vec::with_capacity(9 + key.len() + value.len());
        payload.extend_from_slice(&device_id.to_be_bytes());
        payload.push(u8::from(encrypted));
        payload.extend_from_slice(&(key.len() as u32).to_be_bytes());
        payload.extend_from_slice(key);
        payload.extend_from_slice(value);
        let reply = self.request(12, &payload)?;
        reply
            .get("written")
            .and_then(Value::as_bool)
            .ok_or_else(|| NativeError::Protocol("invalid persistence write result".into()))
    }

    pub fn probe_persistence_delete(
        &mut self,
        device_id: u32,
        key: &[u8],
    ) -> Result<bool, NativeError> {
        if self.provider.is_none() || key.len() > 65536 {
            return Err(NativeError::Operation(
                "persistence provider missing or key too long".into(),
            ));
        }
        let mut payload = device_id.to_be_bytes().to_vec();
        payload.extend_from_slice(key);
        let reply = self.request(13, &payload)?;
        reply
            .get("deleted")
            .and_then(Value::as_bool)
            .ok_or_else(|| NativeError::Protocol("invalid persistence delete result".into()))
    }

    pub fn probe_persistence_clear(&mut self, device_id: u32) -> Result<bool, NativeError> {
        if self.provider.is_none() {
            return Err(NativeError::Operation(
                "persistence provider missing".into(),
            ));
        }
        let reply = self.request(14, &device_id.to_be_bytes())?;
        reply
            .get("cleared")
            .and_then(Value::as_bool)
            .ok_or_else(|| NativeError::Protocol("invalid persistence clear result".into()))
    }

    /// Exercise native slot3 with a preexisting output string. This distinguishes
    /// a present SQL NULL from an empty string and from an absent row.
    pub fn probe_persistence_read_into_bytes(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
        initial: &[u8],
    ) -> Result<PersistenceReadProbe, NativeError> {
        if self.provider.is_none() || key.len() > 65536 || initial.len() > 256 * 1024 {
            return Err(NativeError::Operation(
                "persistence provider missing or read probe input too long".into(),
            ));
        }
        let mut payload = device_id.to_be_bytes().to_vec();
        payload.push(u8::from(encrypted));
        payload.extend_from_slice(&(key.len() as u32).to_be_bytes());
        payload.extend_from_slice(key);
        payload.extend_from_slice(initial);
        let reply = self.request(15, &payload)?;
        let present = reply
            .get("present")
            .and_then(Value::as_bool)
            .ok_or_else(|| NativeError::Protocol("invalid persistence presence".into()))?;
        let value = reply
            .get("value_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid persistence output".into()))?;
        Ok(PersistenceReadProbe {
            present,
            output: decode_service_hex_limited(value, MAX_PAYLOAD)?,
        })
    }

    /// Exercise the same actual native slot3 with an explicit encrypted flag.
    /// The real host provider owns its authorized codec/key policy.
    pub fn probe_persistence_read_encrypted_bytes(
        &mut self,
        device_id: u32,
        key: &[u8],
        encrypted: bool,
    ) -> Result<Option<Vec<u8>>, NativeError> {
        if self.provider.is_none() || key.len() > 65536 {
            return Err(NativeError::Operation(
                "persistence provider missing or key too long".into(),
            ));
        }
        let mut payload = device_id.to_be_bytes().to_vec();
        if encrypted {
            payload.push(1);
        }
        payload.extend_from_slice(key);
        let reply = self.request(if encrypted { 11 } else { 7 }, &payload)?;
        let present = reply
            .get("present")
            .and_then(Value::as_bool)
            .ok_or_else(|| NativeError::Protocol("invalid persistence presence".into()))?;
        let hex = reply
            .get("value_hex")
            .and_then(Value::as_str)
            .ok_or_else(|| NativeError::Protocol("invalid persistence bytes".into()))?;
        if !present {
            return if hex.is_empty() {
                Ok(None)
            } else {
                Err(NativeError::Protocol(
                    "absent persistence value has bytes".into(),
                ))
            };
        }
        if hex.len() % 2 != 0 {
            return Err(NativeError::Protocol(
                "invalid persistence byte encoding".into(),
            ));
        }
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().as_chunks::<2>().0 {
            let digit = |value: u8| match value {
                b'0'..=b'9' => Some(value - b'0'),
                b'a'..=b'f' => Some(value - b'a' + 10),
                _ => None,
            };
            bytes.push(
                digit(pair[0])
                    .zip(digit(pair[1]))
                    .map(|(a, b)| a * 16 + b)
                    .ok_or_else(|| NativeError::Protocol("invalid persistence hex digit".into()))?,
            );
        }
        Ok(Some(bytes))
    }

    /// Verify that a partial facet's unsupported method terminates explicitly.
    /// This diagnostic deliberately ends the native worker session.
    pub fn probe_unsupported_persistence_slot(&mut self, slot: u32) -> Result<(), NativeError> {
        if self.provider.is_none() || slot < 2 || slot == 3 || (6..=8).contains(&slot) || slot >= 14
        {
            return Err(NativeError::Operation(
                "invalid unsupported Persistence slot probe".into(),
            ));
        }
        self.request(8, &slot.to_be_bytes()).map(|_| ())
    }

    pub fn shutdown(&mut self) -> Result<(), NativeError> {
        if self.finished {
            return if self.shutdown_report.is_some() {
                Ok(())
            } else {
                Err(NativeError::WorkerExited(
                    "worker stopped without a completed native Release".into(),
                ))
            };
        }
        let reply = self.request(5, &[])?;
        if reply.get("release_remaining").is_none() {
            return Err(NativeError::Protocol(
                "missing native Release result".into(),
            ));
        }
        let report: ShutdownReport =
            serde_json::from_value(reply).map_err(|e| NativeError::Protocol(e.to_string()))?;
        self.writes.take();
        let deadline = Instant::now() + self.config.operation_timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                self.finished = true;
                self.stopped.store(true, Ordering::Relaxed);
                self.cleanup_once();
                if status.success() {
                    self.shutdown_report = Some(report);
                }
                return if status.success() {
                    Ok(())
                } else {
                    Err(NativeError::WorkerExited(status.to_string()))
                };
            }
            if Instant::now() >= deadline {
                self.terminate();
                return Err(NativeError::Timeout);
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn request(&mut self, operation: u16, payload: &[u8]) -> Result<Value, NativeError> {
        let result = self.request_inner(operation, payload);
        if result
            .as_ref()
            .is_err_and(|error| !matches!(error, NativeError::Operation(_)))
        {
            self.terminate();
        }
        result
    }

    fn request_inner(&mut self, operation: u16, payload: &[u8]) -> Result<Value, NativeError> {
        if self.finished {
            return Err(NativeError::Operation(
                "native worker already stopped".into(),
            ));
        }
        // One absolute deadline covers queueing, potentially blocked pipe writes,
        // flush, all events and the final reply. No untrusted I/O runs here.
        let deadline = Instant::now() + self.config.operation_timeout;
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| NativeError::Protocol("request id exhausted".into()))?;
        let bytes = encode_request(operation, id, payload)?;
        self.write_packet(bytes, deadline)?;
        self.events.clear();
        let mut event_bytes: usize = 0;
        let mut service_count: usize = 0;
        loop {
            if self.stderr_overflow.load(Ordering::Relaxed) {
                return Err(NativeError::StderrLimit);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NativeError::Timeout);
            }
            let packet = match self
                .packets
                .recv_timeout(remaining.min(Duration::from_millis(10)))
            {
                Ok(packet) => packet?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(NativeError::WorkerExited("protocol stream closed".into()));
                }
            };
            if packet.id != id {
                return Err(NativeError::Protocol("response request id mismatch".into()));
            }
            if packet.operation == SERVICE_REQUEST {
                service_count += 1;
                event_bytes = event_bytes
                    .checked_add(packet.payload_bytes)
                    .ok_or_else(|| NativeError::Protocol("service byte overflow".into()))?;
                if service_count > self.config.max_events_per_operation
                    || event_bytes > self.config.max_event_bytes_per_operation
                {
                    return Err(NativeError::Protocol(
                        "service request limit exceeded".into(),
                    ));
                }
                self.service_reply(id, packet.value, deadline)?;
                continue;
            }
            if packet.operation == UNSUPPORTED_SERVICE {
                let service = packet
                    .value
                    .get("service")
                    .and_then(Value::as_str)
                    .ok_or_else(|| NativeError::Protocol("invalid unsupported service".into()))?;
                let slot = packet
                    .value
                    .get("slot")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| {
                        NativeError::Protocol("invalid unsupported service slot".into())
                    })?;
                return Err(NativeError::UnsupportedService {
                    service: service.into(),
                    slot,
                });
            }
            if packet.operation == EVENT {
                if self.events.len() >= self.config.max_events_per_operation {
                    return Err(NativeError::Protocol("event count limit exceeded".into()));
                }
                event_bytes = event_bytes
                    .checked_add(packet.payload_bytes)
                    .ok_or_else(|| NativeError::Protocol("event bytes overflow".into()))?;
                if event_bytes > self.config.max_event_bytes_per_operation {
                    return Err(NativeError::Protocol("event byte limit exceeded".into()));
                }
                self.events.push(packet.value);
                continue;
            }
            if packet.operation != operation | 0x8000 {
                return Err(NativeError::Protocol("response operation mismatch".into()));
            }
            match packet.value.get("ok").and_then(Value::as_bool) {
                Some(true) => return Ok(packet.value),
                Some(false) => {
                    return Err(NativeError::Operation(
                        packet
                            .value
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("unspecified native operation failure")
                            .into(),
                    ));
                }
                None => return Err(NativeError::Protocol("missing response status".into())),
            }
        }
    }

    fn write_packet(&mut self, bytes: Vec<u8>, deadline: Instant) -> Result<(), NativeError> {
        let writes = self
            .writes
            .as_ref()
            .ok_or_else(|| NativeError::Operation("native worker input closed".into()))?;
        writes
            .try_send(bytes)
            .map_err(|_| NativeError::Protocol("worker write queue unavailable".into()))?;
        loop {
            if self.stderr_overflow.load(Ordering::Relaxed) {
                return Err(NativeError::StderrLimit);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NativeError::Timeout);
            }
            match self
                .write_results
                .recv_timeout(remaining.min(Duration::from_millis(10)))
            {
                Ok(result) => {
                    result?;
                    return Ok(());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(NativeError::WorkerExited(
                        "worker input stream closed".into(),
                    ));
                }
            }
        }
    }

    fn service_reply(
        &mut self,
        id: u32,
        value: Value,
        deadline: Instant,
    ) -> Result<(), NativeError> {
        let request: WireHostRequest =
            serde_json::from_value(value).map_err(|e| NativeError::Protocol(e.to_string()))?;
        if matches!(
            &request,
            WireHostRequest::DriverTrack { .. }
                | WireHostRequest::ProjectLoading
                | WireHostRequest::ProjectArcFault
                | WireHostRequest::ProjectKeycapFinish
                | WireHostRequest::ProjectKeypadColor { .. }
        ) && !self.director_context
            || matches!(
                &request,
                WireHostRequest::BindingRegister { .. } | WireHostRequest::BindingAddClass { .. }
            ) && !self.binding_manager
            || matches!(&request, WireHostRequest::ProjectItemExists { .. }) && !self.system_events
            || matches!(&request, WireHostRequest::VariableRegister { .. })
                && !self.variable_manager
            || matches!(&request, WireHostRequest::ItemsByControlTag { .. }) && !self.get_items
            || matches!(&request, WireHostRequest::NativeDriverIds) && !self.driver_manager
            || matches!(
                &request,
                WireHostRequest::LuaAgentItems | WireHostRequest::ProjectItemSubtree { .. }
            ) && !self.project_service
        {
            return Err(NativeError::Protocol(
                "worker requested a disabled host service".into(),
            ));
        }
        let request = match request {
            WireHostRequest::LuaAgentItems => HostRequest::LuaAgentItems,
            WireHostRequest::ProjectItemSubtree { device_id } => {
                HostRequest::ProjectItemSubtree { device_id }
            }
            WireHostRequest::NativeDriverIds => HostRequest::NativeDriverIds,
            WireHostRequest::ProjectArcFault => HostRequest::ProjectArcFault,
            WireHostRequest::ProjectKeycapFinish => HostRequest::ProjectKeycapFinish,
            WireHostRequest::ProjectKeypadColor { index } => {
                HostRequest::ProjectKeypadColor { index }
            }
            WireHostRequest::ItemsByControlTag { tag_hex } => HostRequest::ItemsByControlTag {
                tag: decode_service_hex(&tag_hex)?,
            },
            WireHostRequest::VariableRegister {
                device_id,
                variable_id,
                name_hex,
                variable_type,
                value_hex,
                readonly,
                hidden,
                extra_hex,
            } => HostRequest::VariableRegister(NativeVariableDefinition {
                device_id,
                variable_id,
                name: decode_service_hex(&name_hex)?,
                variable_type,
                value: decode_service_hex_limited(&value_hex, 256 * 1024)?,
                readonly,
                hidden,
                extra: decode_service_hex(&extra_hex)?,
            }),
            WireHostRequest::PersistenceDelete { device_id, key_hex } => {
                HostRequest::PersistenceDelete {
                    device_id,
                    key: decode_service_hex(&key_hex)?,
                }
            }
            WireHostRequest::PersistenceClear { device_id } => {
                HostRequest::PersistenceClear { device_id }
            }
            WireHostRequest::ProjectLoading => HostRequest::ProjectLoading,
            WireHostRequest::ProjectItemExists { device_id } => {
                HostRequest::ProjectItemExists { device_id }
            }
            WireHostRequest::PersistenceWrite {
                device_id,
                key_hex,
                value_hex,
                encrypted,
            } => HostRequest::PersistenceWrite {
                device_id,
                key: decode_service_hex(&key_hex)?,
                value: decode_service_hex_limited(&value_hex, 256 * 1024)?,
                encrypted,
            },
            WireHostRequest::DriverTrack { device_id } => HostRequest::DriverTrack { device_id },
            WireHostRequest::BindingAddClass {
                device_id,
                binding_id,
                name_hex,
                opaque_word,
                auto_bind,
                exclude_id_hex,
            } => HostRequest::BindingAddClass(NativeBindingClass {
                device_id,
                binding_id,
                name: decode_service_hex(&name_hex)?,
                opaque_word,
                auto_bind,
                exclude_id: decode_service_hex(&exclude_id_hex)?,
            }),
            WireHostRequest::BindingRegister {
                device_id,
                binding_id,
                binding_type,
                name_hex,
                provider,
                hidden,
                auto_bind_key_hex,
                extra_info_hex,
            } => HostRequest::BindingRegister(NativeBindingDefinition {
                device_id,
                binding_id,
                binding_type,
                name: decode_service_hex(&name_hex)?,
                provider,
                hidden,
                auto_bind_key: decode_service_hex(&auto_bind_key_hex)?,
                extra_info: decode_service_hex(&extra_info_hex)?,
            }),
            WireHostRequest::PersistenceRead {
                device_id,
                key_hex,
                encrypted,
            } => {
                if key_hex.len() > 131072 || key_hex.len() % 2 != 0 {
                    return Err(NativeError::Protocol(
                        "invalid or oversized persistence key".into(),
                    ));
                }
                let key = key_hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        let digit = |c: u8| match c {
                            b'0'..=b'9' => Some(c - b'0'),
                            b'a'..=b'f' => Some(c - b'a' + 10),
                            _ => None,
                        };
                        digit(pair[0])
                            .zip(digit(pair[1]))
                            .map(|(a, b)| a * 16 + b)
                            .ok_or_else(|| {
                                NativeError::Protocol("invalid persistence key hex".into())
                            })
                    })
                    .collect::<Result<Vec<u8>, _>>()?;
                HostRequest::PersistenceRead {
                    device_id,
                    key,
                    encrypted,
                }
            }
        };
        let provider = self.provider.as_mut().ok_or_else(|| {
            NativeError::Protocol("worker requested an unavailable host service".into())
        })?;
        provider
            .requests
            .try_send(request)
            .map_err(|_| NativeError::Protocol("host provider queue unavailable".into()))?;
        let result = loop {
            if self.stderr_overflow.load(Ordering::Relaxed) {
                return Err(NativeError::StderrLimit);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NativeError::Timeout);
            }
            match provider
                .replies
                .recv_timeout(remaining.min(Duration::from_millis(10)))
            {
                Ok(result) => break result,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(NativeError::WorkerExited("host provider stopped".into()));
                }
            }
        };
        let mut payload = match result {
            Ok(PersistenceReadOutcome::Missing) => vec![0],
            Ok(PersistenceReadOutcome::Unchanged) => vec![3],
            Ok(PersistenceReadOutcome::Value(bytes)) => {
                if bytes.len() >= self.config.max_frame_bytes || bytes.len() >= MAX_PAYLOAD {
                    return Err(NativeError::Protocol(
                        "host service response limit exceeded".into(),
                    ));
                }
                let mut value = vec![1];
                value.extend_from_slice(&bytes);
                value
            }
            Err(message) => {
                if message.len() >= self.config.max_frame_bytes || message.len() >= MAX_PAYLOAD {
                    return Err(NativeError::Protocol(
                        "host service error limit exceeded".into(),
                    ));
                }
                let mut value = vec![2];
                value.extend_from_slice(message.as_bytes());
                value
            }
        };
        if payload.len() > self.config.max_frame_bytes || payload.len() > MAX_PAYLOAD {
            return Err(NativeError::Protocol(
                "host service response limit exceeded".into(),
            ));
        }
        let mut bytes = Vec::with_capacity(16 + payload.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_be_bytes());
        bytes.extend_from_slice(&SERVICE_REPLY.to_be_bytes());
        bytes.extend_from_slice(&id.to_be_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        bytes.append(&mut payload);
        self.write_packet(bytes, deadline)
    }

    fn terminate(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.writes.take();
        self.cleanup_once();
        if self.finished {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.finished = true;
    }

    fn cleanup_once(&mut self) {
        if self.cleanup_ran {
            return;
        }
        self.cleanup_ran = true;
        // A Docker CLI kill alone does not stop its container. The caller must
        // supply its unique cleanup command; it is itself bounded by a deadline.
        if let Some(cleanup) = &self.config.cleanup
            && let Ok(mut child) = cleanup
                .command()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        {
            let deadline =
                Instant::now() + self.config.operation_timeout.min(Duration::from_secs(2));
            while child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        self.terminate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn frame(operation: u16, id: u32, value: &str) -> Vec<u8> {
        let mut bytes = encode_request(1, id, value.as_bytes()).unwrap();
        bytes[6..8].copy_from_slice(&operation.to_be_bytes());
        bytes
    }
    #[test]
    fn bounded_decoder_rejects_before_allocating() {
        let mut bytes = frame(0x8001, 1, "{}");
        bytes[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(
            read_packet(&mut Cursor::new(bytes), MAX_PAYLOAD),
            Err(NativeError::Protocol(_))
        ));
    }
    #[test]
    fn decoder_handles_truncation_and_invalid_metadata() {
        let valid = frame(0x8001, 1, "{\"ok\":true}");
        for end in 0..valid.len() {
            assert!(read_packet(&mut Cursor::new(&valid[..end]), MAX_PAYLOAD).is_err());
        }
        for offset in [0, 5, 8, 11] {
            let mut bad = valid.clone();
            bad[offset] ^= 1;
            if offset == 8 || offset == 11 {
                bad[8..12].fill(0);
            }
            assert!(read_packet(&mut Cursor::new(bad), MAX_PAYLOAD).is_err());
        }
        let packet = read_packet(&mut Cursor::new(valid), MAX_PAYLOAD).unwrap();
        assert_eq!((packet.operation, packet.id), (0x8001, 1));
    }
    #[test]
    fn module_names_cannot_escape_staged_directory() {
        assert!(valid_module("av_gen.c4l"));
        for name in [
            "../roomdevice.c4l",
            "/roomdevice.c4l",
            "x.c4l/other",
            "a..b.c4l",
            ".c4l",
            "a\0.c4l",
            "é.c4l",
        ] {
            assert!(!valid_module(name), "{name:?}");
        }
    }
    #[test]
    fn actual_worker_report_remains_lifecycle_incomplete() {
        let evidence: Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/native-drivers/worker-av-gen.json"
        ))
        .unwrap();
        let report: InitializationReport =
            serde_json::from_value(evidence["cases"][1]["response"].clone()).unwrap();
        assert_eq!(report.phase, InitializationPhase::FactoryConstructed);
        assert_eq!(report.callback_support, ["GetDriverType"]);
        assert_eq!(report.missing_services.len(), 11);
        assert!(!report.lifecycle_ready);
        assert_eq!(evidence["cases"][2]["response"]["driver_type"], 2);
        assert_eq!(evidence["cases"][4]["response"]["release_remaining"], 0);
    }

    #[cfg(unix)]
    fn broken_worker(mode: &str) -> WorkerConfig {
        let source = r#"import sys,time,struct
mode=sys.argv[1]
if mode=='timeout': time.sleep(10)
elif mode=='truncated': sys.stdout.buffer.write(b'C4NW');sys.stdout.buffer.flush()
else:
 h=sys.stdin.buffer.read(16); ident=struct.unpack('>I',h[8:12])[0]
 if mode=='stderr': sys.stderr.buffer.write(b'x'*8192);sys.stderr.buffer.flush();time.sleep(.1)
 body=b'{"ok":true,"protocol":1,"architecture":"i386","pointer_width":32}'
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,0x8001,ident+(mode=='bad-sequence'),len(body))+body);sys.stdout.buffer.flush()
 if mode!='exit': time.sleep(10)
"#;
        let mut command = CommandSpec::new("/usr/bin/python3");
        command.args = ["-c", source, mode].into_iter().map(Into::into).collect();
        let mut config = WorkerConfig::new(command);
        config.operation_timeout = Duration::from_secs(2);
        config
    }

    #[cfg(unix)]
    #[test]
    fn supervisor_enforces_deadlines_and_sequence_and_reaps_workers() {
        let start = Instant::now();
        let mut timeout = broken_worker("timeout");
        timeout.operation_timeout = Duration::from_millis(500);
        assert!(matches!(
            NativeSession::spawn(timeout),
            Err(NativeError::Timeout)
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
        let error = NativeSession::spawn(broken_worker("bad-sequence"))
            .err()
            .expect("bad sequence must fail");
        assert!(matches!(error, NativeError::Protocol(_)), "{error}");
        assert!(NativeSession::spawn(broken_worker("truncated")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn supervisor_limits_untrusted_native_logging() {
        let mut config = broken_worker("stderr");
        config.max_stderr_bytes = 32;
        assert!(matches!(
            NativeSession::spawn(config),
            Err(NativeError::StderrLimit)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn absolute_deadline_also_covers_a_backpressured_writer() {
        let mut session = NativeSession::spawn(broken_worker("backpressure")).unwrap();
        session.config.operation_timeout = Duration::from_millis(100);

        session
            .writes
            .as_ref()
            .unwrap()
            .send(vec![0; 1024 * 1024])
            .unwrap();
        thread::sleep(Duration::from_millis(20));
        let start = Instant::now();
        assert!(matches!(session.request(1, &[]), Err(NativeError::Timeout)));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn an_unexpected_successful_process_exit_still_runs_cleanup() {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("c4-native-cleanup-{}-{suffix}", std::process::id()));
        let mut config = broken_worker("exit");
        let mut cleanup = CommandSpec::new("/bin/sh");
        cleanup.args = [
            OsString::from("-c"),
            OsString::from("printf cleaned > \"$1\""),
            OsString::from("c4-native-cleanup"),
            path.clone().into_os_string(),
        ]
        .into();
        config.cleanup = Some(cleanup);
        let mut session = NativeSession::spawn(config).unwrap();
        assert!(session.load("av_gen.c4l").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"cleaned");
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    fn service_oracle() -> WorkerConfig {
        let source = r#"import sys,time,struct,json
def read():
 h=sys.stdin.buffer.read(16)
 if len(h)!=16: raise SystemExit(1)
 magic,version,op,ident,length=struct.unpack('>4sHHII',h)
 return op,ident,sys.stdin.buffer.read(length)
def send(op,ident,value):
 body=json.dumps(value).encode()
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,op,ident,len(body))+body);sys.stdout.buffer.flush()
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'protocol':1,'architecture':'i386','pointer_width':32})
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'services':['persistence.read']})
op,ident,body=read()
send(0x4001,ident,{'service':'persistence.read','device_id':42,'key_hex':b'[:default:]'.hex(),'encrypted':False})
replyop,replyid,body=read()
if replyop!=0x4002 or replyid!=ident: raise SystemExit(2)
if body[0]==2:send(op|0x8000,ident,{'ok':False,'error':'host persistence provider: '+body[1:].decode()})
else:send(op|0x8000,ident,{'ok':True,'present':body[0]==1,'value_hex':body[1:].hex()})
time.sleep(10)
"#;
        let mut command = CommandSpec::new("/usr/bin/python3");
        command.args = ["-c", source].into_iter().map(Into::into).collect();
        let mut config = WorkerConfig::new(command);
        config.operation_timeout = Duration::from_secs(2);
        config
    }

    #[cfg(unix)]
    fn registry_oracle(service: Value, configure: bool) -> WorkerConfig {
        registry_oracle_configurations(service, usize::from(configure))
    }

    #[cfg(unix)]
    fn registry_oracle_configurations(service: Value, configurations: usize) -> WorkerConfig {
        let source = r#"import sys,struct,json,time
def read():
 h=sys.stdin.buffer.read(16)
 if len(h)!=16: raise SystemExit(1)
 magic,version,op,ident,length=struct.unpack('>4sHHII',h)
 return op,ident,sys.stdin.buffer.read(length)
def send(op,ident,value):
 body=json.dumps(value).encode()
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,op,ident,len(body))+body);sys.stdout.buffer.flush()
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'protocol':1,'architecture':'i386','pointer_width':32})
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'services':['persistence.read']})
for _ in range(int(sys.argv[2])):
 op,ident,body=read();send(op|0x8000,ident,{'ok':True,'services':[body.decode()]})
op,ident,body=read();send(0x4001,ident,json.loads(sys.argv[1]))
replyop,replyid,body=read()
if replyop!=0x4002 or replyid!=ident: raise SystemExit(2)
if body[0]==2:send(op|0x8000,ident,{'ok':False,'error':body[1:].decode()})
else:send(op|0x8000,ident,{'ok':True,'payload_hex':body.hex()})
time.sleep(10)
"#;
        let mut command = CommandSpec::new("/usr/bin/python3");
        command.args = [
            "-c".into(),
            source.into(),
            service.to_string().into(),
            configurations.to_string().into(),
        ]
        .into();
        WorkerConfig::new(command)
    }

    #[cfg(unix)]
    #[test]
    fn project_rpc_uses_real_values_and_gates_provider_calls_before_configuration() {
        struct Provider {
            calls: Arc<std::sync::atomic::AtomicUsize>,
            unavailable: bool,
        }
        impl HostServices for Provider {
            fn persistence_read(
                &mut self,
                _: u32,
                _: &[u8],
                _: bool,
            ) -> Result<Option<Vec<u8>>, String> {
                Err("unexpected state read".into())
            }
            fn lua_agent_items(&mut self) -> Result<Vec<NativeProjectItem>, String> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                if self.unavailable {
                    return Err("actual loaded control tag unavailable".into());
                }
                Ok(vec![NativeProjectItem {
                    id: 9,
                    name: vec![0xff, 0x80],
                }])
            }
            fn project_item_subtree_ids(&mut self, id: u32) -> Result<Vec<u32>, String> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                assert_eq!(id, u32::MAX);
                Ok(vec![id, 9, 3])
            }
        }
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for (service, expected) in [
            (
                serde_json::json!({"service":"project.lua_agents"}),
                "01000000010000000900000002ff80",
            ),
            (
                serde_json::json!({"service":"project.item_subtree","device_id":u32::MAX}),
                "01ffffffff0000000900000003",
            ),
        ] {
            let mut session = NativeSession::spawn_with_services(
                registry_oracle_configurations(service, 2),
                Box::new(Provider {
                    calls: Arc::clone(&calls),
                    unavailable: false,
                }),
            )
            .unwrap();
            assert!(session.enable_project_service().is_err());
            session.enable_director_context().unwrap();
            session.enable_project_service().unwrap();
            assert!(session.enable_project_service().is_err());
            assert_eq!(session.request(19, &[]).unwrap()["payload_hex"], expected);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let mut disabled = NativeSession::spawn_with_services(
            registry_oracle_configurations(serde_json::json!({"service":"project.lua_agents"}), 1),
            Box::new(Provider {
                calls: Arc::clone(&calls),
                unavailable: false,
            }),
        )
        .unwrap();
        disabled.enable_director_context().unwrap();
        assert!(matches!(
            disabled.request(19, &[]),
            Err(NativeError::Protocol(_))
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let mut unavailable = NativeSession::spawn_with_services(
            registry_oracle_configurations(serde_json::json!({"service":"project.lua_agents"}), 2),
            Box::new(Provider {
                calls: Arc::clone(&calls),
                unavailable: true,
            }),
        )
        .unwrap();
        unavailable.enable_director_context().unwrap();
        unavailable.enable_project_service().unwrap();
        assert!(
            matches!(unavailable.request(19,&[]),Err(NativeError::Operation(message)) if message=="actual loaded control tag unavailable")
        );
    }

    #[cfg(unix)]
    #[test]
    fn registry_rpc_bounds_identity_bytes_and_rejects_disabled_capabilities() {
        struct Provider {
            calls: Arc<std::sync::atomic::AtomicUsize>,
            oversized: bool,
        }
        impl HostServices for Provider {
            fn persistence_read(
                &mut self,
                _: u32,
                _: &[u8],
                _: bool,
            ) -> Result<Option<Vec<u8>>, String> {
                Err("unexpected state read".into())
            }
            fn native_driver_ids(&mut self) -> Result<Vec<u32>, String> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                Ok(if self.oversized {
                    vec![1; 65537]
                } else {
                    vec![u32::MAX, 0, 1]
                })
            }
            fn items_by_control_tag(&mut self, tag: &[u8]) -> Result<Vec<u32>, String> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                assert_eq!(tag, [0, 255, 128]);
                Ok(vec![301, 7])
            }
        }
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut session = NativeSession::spawn_with_services(
            registry_oracle(serde_json::json!({"service":"driver.ids"}), true),
            Box::new(Provider {
                calls: Arc::clone(&calls),
                oversized: false,
            }),
        )
        .unwrap();
        session.enable_driver_manager().unwrap();
        assert_eq!(
            session.request(19, &[]).unwrap()["payload_hex"],
            "01ffffffff0000000000000001"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let mut session = NativeSession::spawn_with_services(
            registry_oracle(
                serde_json::json!({"service":"project.items_by_control_tag","tag_hex":"00ff80"}),
                true,
            ),
            Box::new(Provider {
                calls: Arc::clone(&calls),
                oversized: false,
            }),
        )
        .unwrap();
        session.enable_get_items().unwrap();
        assert_eq!(
            session.request(19, &[]).unwrap()["payload_hex"],
            "010000012d00000007"
        );
        let mut session = NativeSession::spawn_with_services(
            registry_oracle(serde_json::json!({"service":"driver.ids"}), false),
            Box::new(Provider {
                calls: Arc::clone(&calls),
                oversized: false,
            }),
        )
        .unwrap();
        assert!(matches!(
            session.request(19, &[]),
            Err(NativeError::Protocol(_))
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let mut session = NativeSession::spawn_with_services(
            registry_oracle(serde_json::json!({"service":"driver.ids"}), true),
            Box::new(Provider {
                calls,
                oversized: true,
            }),
        )
        .unwrap();
        session.enable_driver_manager().unwrap();
        assert!(
            matches!(session.request(19,&[]),Err(NativeError::Operation(message))if message=="native driver result limit exceeded")
        );
    }

    #[cfg(unix)]
    struct TestProvider {
        delay: Duration,
        result: Result<Option<Vec<u8>>, String>,
    }
    #[cfg(unix)]
    impl HostServices for TestProvider {
        fn persistence_read(
            &mut self,
            device: u32,
            key: &[u8],
            encrypted: bool,
        ) -> Result<Option<Vec<u8>>, String> {
            assert_eq!(
                (device, key, encrypted),
                (42, b"[:default:]".as_slice(), false)
            );
            thread::sleep(self.delay);
            self.result.clone()
        }
    }

    #[cfg(unix)]
    #[test]
    fn host_rpc_preserves_binary_empty_absent_and_real_errors() {
        for expected in [Some(vec![0, 255, 128, 10]), Some(Vec::new()), None] {
            let provider = TestProvider {
                delay: Duration::ZERO,
                result: Ok(expected.clone()),
            };
            let mut session =
                NativeSession::spawn_with_services(service_oracle(), Box::new(provider)).unwrap();
            assert_eq!(
                session.probe_persistence_read(42, "[:default:]").unwrap(),
                expected
            );
        }
        let provider = TestProvider {
            delay: Duration::ZERO,
            result: Err("read failed".into()),
        };
        let mut session =
            NativeSession::spawn_with_services(service_oracle(), Box::new(provider)).unwrap();
        assert!(
            matches!(session.probe_persistence_read(42,"[:default:]"),Err(NativeError::Operation(message)) if message=="host persistence provider: read failed")
        );
    }

    #[cfg(unix)]
    #[test]
    fn host_rpc_null_read_has_distinct_preserve_output_status() {
        struct NullProvider;
        impl HostServices for NullProvider {
            fn persistence_read(
                &mut self,
                _: u32,
                _: &[u8],
                _: bool,
            ) -> Result<Option<Vec<u8>>, String> {
                panic!("the outcome override must be used");
            }
            fn persistence_read_outcome(
                &mut self,
                device: u32,
                key: &[u8],
                encrypted: bool,
            ) -> Result<PersistenceReadOutcome, String> {
                assert_eq!(
                    (device, key, encrypted),
                    (42, b"[:default:]".as_slice(), false)
                );
                Ok(PersistenceReadOutcome::Unchanged)
            }
        }
        let mut config = service_oracle();

        let source = config.command.args[1].to_str().unwrap().replace(
            "else:send(op|0x8000,ident,{'ok':True,'present':body[0]==1,'value_hex':body[1:].hex()})",
            "else:\n assert body==b'\\x03'\n send(op|0x8000,ident,{'ok':True,'present':True,'value_hex':'00ff80'})",
        );
        config.command.args[1] = source.into();
        let mut session =
            NativeSession::spawn_with_services(config, Box::new(NullProvider)).unwrap();
        assert_eq!(
            session.probe_persistence_read(42, "[:default:]").unwrap(),
            Some(vec![0, 255, 128])
        );
    }

    #[cfg(unix)]
    #[test]
    fn host_rpc_provider_work_and_output_share_operation_limits() {
        let provider = TestProvider {
            delay: Duration::from_millis(200),
            result: Ok(None),
        };
        let mut session =
            NativeSession::spawn_with_services(service_oracle(), Box::new(provider)).unwrap();
        session.config.operation_timeout = Duration::from_millis(50);
        let start = Instant::now();
        assert!(matches!(
            session.probe_persistence_read(42, "[:default:]"),
            Err(NativeError::Timeout)
        ));
        assert!(start.elapsed() < Duration::from_secs(1));
        let provider = TestProvider {
            delay: Duration::ZERO,
            result: Ok(Some(vec![0; 4096])),
        };
        let mut session =
            NativeSession::spawn_with_services(service_oracle(), Box::new(provider)).unwrap();
        session.config.max_frame_bytes = 1024;
        assert!(matches!(
            session.probe_persistence_read(42, "[:default:]"),
            Err(NativeError::Protocol(_))
        ));
    }

    #[cfg(unix)]
    fn write_oracle() -> WorkerConfig {
        let source = r#"import sys,struct,json,time
def read():
 h=sys.stdin.buffer.read(16)
 if len(h)!=16: raise SystemExit(1)
 magic,version,op,ident,length=struct.unpack('>4sHHII',h)
 return op,ident,sys.stdin.buffer.read(length)
def send(op,ident,value):
 body=json.dumps(value).encode()
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,op,ident,len(body))+body);sys.stdout.buffer.flush()
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'protocol':1,'architecture':'i386','pointer_width':32})
op,ident,body=read();send(op|0x8000,ident,{'ok':True,'services':['persistence.read']})
op,ident,body=read()
device=struct.unpack('>I',body[:4])[0];length=struct.unpack('>I',body[5:9])[0]
send(0x4001,ident,{'service':'persistence.write','device_id':device,'key_hex':body[9:9+length].hex(),'value_hex':body[9+length:].hex(),'encrypted':bool(body[4])})
replyop,replyid,body=read()
if replyop!=0x4002 or replyid!=ident: raise SystemExit(2)
if body[0]==2:send(op|0x8000,ident,{'ok':False,'error':body[1:].decode()})
else:send(op|0x8000,ident,{'ok':True,'written':body==b'\x01\x01'})
time.sleep(10)
"#;
        let mut command = CommandSpec::new("/usr/bin/python3");
        command.args = ["-c", source].into_iter().map(Into::into).collect();
        WorkerConfig::new(command)
    }

    #[cfg(unix)]
    struct WriteProvider(Result<bool, String>);
    #[cfg(unix)]
    impl HostServices for WriteProvider {
        fn persistence_read(
            &mut self,
            _: u32,
            _: &[u8],
            _: bool,
        ) -> Result<Option<Vec<u8>>, String> {
            Err("unexpected read".into())
        }
        fn persistence_write(
            &mut self,
            device: u32,
            key: &[u8],
            value: &[u8],
            encrypted: bool,
        ) -> Result<bool, String> {
            assert_eq!(
                (device, key, value, encrypted),
                (
                    u32::MAX,
                    [0, 255].as_slice(),
                    [0, 128, 255, 10].as_slice(),
                    true
                )
            );
            self.0.clone()
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_writer_rpc_preserves_bytes_false_errors_and_admission_bounds() {
        for expected in [
            Ok(true),
            Ok(false),
            Err("explicit writer failure".to_string()),
        ] {
            let mut session = NativeSession::spawn_with_services(
                write_oracle(),
                Box::new(WriteProvider(expected.clone())),
            )
            .unwrap();
            assert!(
                session
                    .probe_persistence_write(1, b"key", &vec![0; 256 * 1024 + 1], false)
                    .is_err()
            );
            match (
                session.probe_persistence_write(u32::MAX, &[0, 255], &[0, 128, 255, 10], true),
                expected,
            ) {
                (Ok(actual), Ok(expected)) => assert_eq!(actual, expected),
                (Err(NativeError::Operation(actual)), Err(expected)) => {
                    assert_eq!(actual, expected)
                }
                (actual, expected) => panic!("writer result differs: {actual:?} / {expected:?}"),
            }
        }
    }
}
