//! Private synchronous host-call transport. All native Lua state stays in its
//! owning worker, including during a routed A -> B -> A callback.
use crate::{
    HostEffect, WorkerRequest, WorkerResponse,
    worker::{MAX_WORKER_FRAME, encode_bounded, read_frame, write_frame},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::{Read, Write},
    rc::Rc,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceDelivery {
    pub found: bool,
    pub succeeded: bool,
    pub callback_invoked: Option<bool>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variable_value: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum DeviceCallOperation {
    #[default]
    Command,
    RegisterVariable {
        variable_id: u32,
    },
    UnregisterVariable {
        variable_id: u32,
    },
    UnregisterAllVariables,
    PublishVariable {
        variable_id: u32,
    },
}

pub(crate) enum ReentrantCallback {
    Command {
        command: String,
        params: BTreeMap<String, String>,
    },
    WatchedVariable {
        device_id: u32,
        variable_id: u32,
        value: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeviceCall {
    pub call_id: u64,
    pub device_id: u32,
    pub command: String,
    pub params: BTreeMap<String, String>,
    pub effects: Vec<HostEffect>,
    #[serde(default)]
    pub operation: DeviceCallOperation,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CallFrame {
    pub host_call: DeviceCall,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReentrantResponse {
    pub request_id: u64,
    pub response: WorkerResponse,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReentrantFrame {
    pub reentrant_response: ReentrantResponse,
}
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum WorkerPacket {
    Call(CallFrame),
    Reentrant(ReentrantFrame),
    Response(WorkerResponse),
}

pub(crate) struct WorkerIo {
    input: Box<dyn Read>,
    output: Box<dyn Write>,
}
impl WorkerIo {
    pub fn stdio() -> Self {
        Self {
            input: Box::new(std::io::stdin()),
            output: Box::new(std::io::stdout()),
        }
    }
    pub fn read(&mut self) -> std::io::Result<Vec<u8>> {
        read_frame(&mut self.input, MAX_WORKER_FRAME)
    }
    pub fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        write_frame(&mut self.output, bytes)
    }
}
pub(crate) struct DeviceChannel {
    pub io: Rc<RefCell<WorkerIo>>,
    next_call: Cell<u64>,
    broken: Cell<bool>,
}
pub(crate) struct PreparedCall {
    id: u64,
    bytes: Vec<u8>,
}
impl DeviceChannel {
    pub fn new(io: Rc<RefCell<WorkerIo>>) -> Self {
        Self {
            io,
            next_call: Cell::new(0),
            broken: Cell::new(false),
        }
    }
    pub fn broken(&self) -> bool {
        self.broken.get()
    }
    /// Serialize before the caller drains its effects. Admission failure leaves
    /// every previously observed effect available in the ordinary final reply.
    pub fn prepare(
        &self,
        device_id: u32,
        command: String,
        params: BTreeMap<String, String>,
        effects: Vec<HostEffect>,
    ) -> mlua::Result<PreparedCall> {
        self.prepare_operation(
            device_id,
            command,
            params,
            effects,
            DeviceCallOperation::Command,
        )
    }

    pub fn prepare_operation(
        &self,
        device_id: u32,
        command: String,
        params: BTreeMap<String, String>,
        effects: Vec<HostEffect>,
        operation: DeviceCallOperation,
    ) -> mlua::Result<PreparedCall> {
        let id = self.next_call.get().checked_add(1).ok_or_else(|| {
            mlua::Error::RuntimeError("device host-call identifier exhausted".into())
        })?;
        let bytes = encode_bounded(
            &CallFrame {
                host_call: DeviceCall {
                    call_id: id,
                    device_id,
                    command,
                    params,
                    effects,
                    operation,
                },
            },
            MAX_WORKER_FRAME,
        )
        .map_err(mlua::Error::RuntimeError)?;
        self.next_call.set(id);
        Ok(PreparedCall { id, bytes })
    }
    pub fn exchange(
        &self,
        call: PreparedCall,
        mut reenter: impl FnMut(ReentrantCallback) -> WorkerResponse,
    ) -> mlua::Result<DeviceDelivery> {
        let result = (|| -> Result<DeviceDelivery, Box<dyn std::error::Error>> {
            self.io.borrow_mut().write(&call.bytes)?;
            for _ in 0..1024 {
                let bytes = self.io.borrow_mut().read()?;
                match serde_json::from_slice::<WorkerRequest>(&bytes)? {
                    WorkerRequest::HostReply { call_id, outcome } if call_id == call.id => {
                        return Ok(outcome);
                    }
                    WorkerRequest::ReentrantCommand {
                        request_id,
                        command,
                        params,
                    } if request_id != 0 => {
                        let response = reenter(ReentrantCallback::Command { command, params });
                        let bytes = encode_bounded(
                            &ReentrantFrame {
                                reentrant_response: ReentrantResponse {
                                    request_id,
                                    response,
                                },
                            },
                            MAX_WORKER_FRAME,
                        )
                        .map_err(std::io::Error::other)?;
                        self.io.borrow_mut().write(&bytes)?;
                    }
                    WorkerRequest::ReentrantWatchedVariable {
                        request_id,
                        device_id,
                        variable_id,
                        value,
                    } if request_id != 0 => {
                        let response = reenter(ReentrantCallback::WatchedVariable {
                            device_id,
                            variable_id,
                            value,
                        });
                        let bytes = encode_bounded(
                            &ReentrantFrame {
                                reentrant_response: ReentrantResponse {
                                    request_id,
                                    response,
                                },
                            },
                            MAX_WORKER_FRAME,
                        )
                        .map_err(std::io::Error::other)?;
                        self.io.borrow_mut().write(&bytes)?;
                    }
                    _ => {
                        return Err("unexpected request while a device host call is pending".into());
                    }
                }
            }
            Err("device host-call message limit exceeded".into())
        })();
        result.map_err(|error| {
            self.broken.set(true);
            mlua::Error::RuntimeError(format!("synchronous device transport failed: {error}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_ambiguous_host_call_cannot_fall_back_to_an_ordinary_response() {
        let bytes=br#"{"host_call":{"call_id":1,"device_id":2,"command":"test","params":{},"effects":[]},"ok":true,"callback_invoked":null,"timer_expirations":null,"effects":[],"error":null,"partial_effects_available":true,"effects_delivered_to_devices":false}"#;
        assert!(serde_json::from_slice::<WorkerPacket>(bytes).is_err());
    }
    #[test]
    fn mismatched_reply_ids_poison_the_channel_without_executing_an_unrelated_callback() {
        let mut input = Vec::new();
        write_frame(
            &mut input,
            &serde_json::to_vec(&WorkerRequest::HostReply {
                call_id: 77,
                outcome: DeviceDelivery {
                    found: false,
                    succeeded: false,
                    callback_invoked: None,
                    error: None,
                    variable_value: None,
                },
            })
            .unwrap(),
        )
        .unwrap();
        let channel = DeviceChannel::new(Rc::new(RefCell::new(WorkerIo {
            input: Box::new(std::io::Cursor::new(input)),
            output: Box::new(Vec::new()),
        })));
        let prepared = channel
            .prepare(2, "test".into(), BTreeMap::new(), Vec::new())
            .unwrap();
        assert!(
            channel
                .exchange(prepared, |_| panic!("unrelated callback executed"))
                .is_err()
        );
        assert!(channel.broken());
    }
    #[test]
    fn oversized_host_calls_fail_admission_before_writing_or_poisoning_a_channel() {
        let channel = DeviceChannel::new(Rc::new(RefCell::new(WorkerIo {
            input: Box::new(std::io::empty()),
            output: Box::new(Vec::new()),
        })));
        assert!(
            channel
                .prepare(
                    2,
                    "test".into(),
                    BTreeMap::new(),
                    vec![HostEffect::DebugLog {
                        message: "x".repeat(MAX_WORKER_FRAME)
                    }]
                )
                .is_err()
        );
        assert!(!channel.broken());
        let accepted = channel
            .prepare(2, "test".into(), BTreeMap::new(), Vec::new())
            .unwrap();
        assert_eq!(accepted.id, 1);
        assert!(accepted.bytes.len() < MAX_WORKER_FRAME);
    }
}
