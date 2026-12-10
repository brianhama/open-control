use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{Read, Write},
    path::PathBuf,
    rc::Rc,
};

use crate::{DriverPackage, DriverRuntime, HostEffect, PackageLimits, RuntimeConfig};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_WORKER_FRAME: usize = 2 << 20;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum WorkerRequest {
    Initialize {
        path: PathBuf,
        config: Box<RuntimeConfig>,
    },
    /// Explicit factory retry in a fresh PUC process after proven JIT setup
    /// failure. The package and its manifest/encrypted source remain unchanged.
    #[doc(hidden)]
    InitializePucFallback {
        path: PathBuf,
        config: Box<RuntimeConfig>,
        reason: JitSetupFailure,
    },
    Lifecycle {
        name: String,
    },
    ExecuteCommand {
        command: String,
        params: BTreeMap<String, String>,
    },
    PropertyChanged {
        name: String,
        value: String,
    },
    ReceivedFromProxy {
        binding_id: u32,
        command: String,
        params: BTreeMap<String, String>,
    },
    VariableChanged {
        device_id: u32,
        variable_id: u32,
        value: String,
    },
    WatchedVariableChanged {
        device_id: u32,
        variable_id: u32,
        value: String,
    },
    PollTimers {
        elapsed_ms: Option<u64>,
    },
    /// Internal duplex routing reply, accepted only while a call is pending.
    #[doc(hidden)]
    HostReply {
        call_id: u64,
        outcome: crate::DeviceDelivery,
    },
    /// Internal callback into a worker suspended in a routed device call.
    #[doc(hidden)]
    ReentrantCommand {
        request_id: u64,
        command: String,
        params: BTreeMap<String, String>,
    },
    #[doc(hidden)]
    ReentrantWatchedVariable {
        request_id: u64,
        device_id: u32,
        variable_id: u32,
        value: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JitSetupFailure {
    /// No Initialize request was sent to the failed process.
    WorkerLaunch,
    /// Lua::new_with failed before any driver source or host installation.
    VmCreation,
    /// Memory setup or trusted JIT initialization failed before host/source.
    VmInitialization,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerResponse {
    pub ok: bool,
    pub callback_invoked: Option<bool>,
    pub timer_expirations: Option<u32>,
    pub effects: Vec<HostEffect>,
    pub error: Option<String>,
    /// False when initialization failed before a runtime could be retained.
    pub partial_effects_available: bool,
    /// Outbound requests are observations for routing, never delivery receipts.
    pub effects_delivered_to_devices: bool,
    /// Typed pre-source failure emitted only by the JIT worker. Missing from
    /// older peers means unknown, and never authorizes fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jit_setup_failure: Option<JitSetupFailure>,
    /// A factory-selected fresh PUC attempt, not a retry of a driver callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jit_fallback: Option<JitSetupFailure>,
}

impl WorkerResponse {
    pub(crate) fn safe_jit_fallback(&self) -> Option<JitSetupFailure> {
        if self.ok
            || self.partial_effects_available
            || !self.effects.is_empty()
            || self.callback_invoked.is_some()
            || self.timer_expirations.is_some()
            || self.effects_delivered_to_devices
            || self.jit_fallback.is_some()
        {
            return None;
        }
        match self.jit_setup_failure {
            Some(reason @ (JitSetupFailure::VmCreation | JitSetupFailure::VmInitialization)) => {
                Some(reason)
            }
            _ => None,
        }
    }
}

pub(crate) fn read_frame(reader: &mut impl Read, max: usize) -> std::io::Result<Vec<u8>> {
    let mut prefix = [0u8; 4];
    reader.read_exact(&mut prefix)?;
    let size = u32::from_le_bytes(prefix) as usize;
    if size > max {
        return Err(std::io::Error::other("worker frame limit exceeded"));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn write_frame(writer: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    let length = u32::try_from(bytes.len())
        .map_err(|_| std::io::Error::other("worker frame exceeds u32"))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}

pub(crate) fn encode_bounded(value: &impl Serialize, max: usize) -> Result<Vec<u8>, String> {
    struct Sink {
        bytes: Vec<u8>,
        max: usize,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.bytes.len().saturating_add(bytes.len()) > self.max {
                return Err(std::io::Error::other("worker frame limit exceeded"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sink = Sink {
        bytes: Vec::new(),
        max,
    };
    serde_json::to_writer(&mut sink, value).map_err(|e| e.to_string())?;
    Ok(sink.bytes)
}

/// Runs a single driver's private VM protocol. Invoke only in a child process
/// controlled by SupervisedDriver. Stdout is reserved exclusively for frames.
pub fn worker_main() -> Result<(), Box<dyn std::error::Error>> {
    let io = Rc::new(RefCell::new(crate::device_channel::WorkerIo::stdio()));
    let channel = Rc::new(crate::device_channel::DeviceChannel::new(io.clone()));
    let mut runtime: Option<DriverRuntime> = None;
    loop {
        let bytes = match io.borrow_mut().read() {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let request: WorkerRequest = serde_json::from_slice(&bytes)?;
        let mut timer_expirations = None;
        let mut jit_setup_failure = None;
        let mut jit_fallback = None;
        let (request, puc_fallback) = match request {
            WorkerRequest::InitializePucFallback {
                path,
                config,
                reason,
            } => {
                jit_fallback = Some(reason);
                (WorkerRequest::Initialize { path, config }, true)
            }
            request => (request, false),
        };
        let result = match request {
            WorkerRequest::Initialize { path, config } => {
                if runtime.is_some() {
                    Err("worker already initialized".to_owned())
                } else {
                    DriverPackage::load(path, PackageLimits::default())
                        .map_err(|e| e.to_string())
                        .and_then(|package| {
                            DriverRuntime::new_with_device_channel(
                                &package,
                                *config,
                                channel.clone(),
                                puc_fallback,
                            )
                            .map_err(|e| {
                                if cfg!(feature = "luajit") {
                                    jit_setup_failure = match &e {
                                        crate::RuntimeError::VmCreation(_) => {
                                            Some(JitSetupFailure::VmCreation)
                                        }
                                        crate::RuntimeError::VmInitialization(_) => {
                                            Some(JitSetupFailure::VmInitialization)
                                        }
                                        _ => None,
                                    };
                                }
                                e.to_string()
                            })
                        })
                        .map(|loaded| {
                            runtime = Some(loaded);
                            None
                        })
                }
            }
            WorkerRequest::PollTimers { elapsed_ms } => match runtime.as_ref() {
                None => Err("worker is not initialized".into()),
                Some(vm) => elapsed_ms
                    .map_or_else(|| vm.poll_timers(), |elapsed| vm.poll_timers_at(elapsed))
                    .map(|count| {
                        timer_expirations = Some(count);
                        None
                    })
                    .map_err(|e| e.to_string()),
            },
            request => match runtime.as_ref() {
                None => Err("worker is not initialized".into()),
                Some(vm) => {
                    let result = match request {
                        WorkerRequest::Lifecycle { name } => vm.lifecycle(&name),
                        WorkerRequest::ExecuteCommand { command, params } => {
                            vm.execute_command(&command, &params)
                        }
                        WorkerRequest::PropertyChanged { name, value } => {
                            vm.property_changed(&name, &value)
                        }
                        WorkerRequest::ReceivedFromProxy {
                            binding_id,
                            command,
                            params,
                        } => vm.received_from_proxy(binding_id, &command, &params),
                        WorkerRequest::VariableChanged {
                            device_id,
                            variable_id,
                            value,
                        } => vm.variable_changed(device_id, variable_id, &value),
                        WorkerRequest::WatchedVariableChanged {
                            device_id,
                            variable_id,
                            value,
                        } => vm.watched_variable_changed(device_id, variable_id, &value),
                        WorkerRequest::Initialize { .. }
                        | WorkerRequest::InitializePucFallback { .. }
                        | WorkerRequest::PollTimers { .. } => {
                            unreachable!()
                        }
                        WorkerRequest::HostReply { .. }
                        | WorkerRequest::ReentrantCommand { .. }
                        | WorkerRequest::ReentrantWatchedVariable { .. } => {
                            return Err("unexpected internal routing request while idle".into());
                        }
                    };
                    result.map(Some).map_err(|e| e.to_string())
                }
            },
        };
        if channel.broken() {
            return Err("device routing channel failed".into());
        }
        let response = WorkerResponse {
            ok: result.is_ok(),
            callback_invoked: result.as_ref().ok().copied().flatten(),
            timer_expirations,
            effects: runtime
                .as_ref()
                .map_or_else(Vec::new, DriverRuntime::drain_effects),
            error: result.err(),
            partial_effects_available: runtime.is_some(),
            effects_delivered_to_devices: false,
            jit_setup_failure,
            jit_fallback,
        };
        io.borrow_mut()
            .write(&encode_bounded(&response, MAX_WORKER_FRAME).map_err(std::io::Error::other)?)?;
    }
}
