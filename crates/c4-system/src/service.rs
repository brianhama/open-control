use crate::protocol::{DEFAULT_MAX_FRAME_BYTES, Message, MessageKind, ProtocolError, Request};
use serde::{Deserialize, Serialize};
use std::io;
use thiserror::Error;

pub const RESUME_DRAIN_LIMIT: usize = 1024;
pub const SUPPORTED_MIBS: &[&str] = &[
    "c4.bs.ping",
    "c4.bs.gv",
    "c4.tp.ident",
    "c4.tp.setloc",
    "c4.tp.suspend",
    "c4.tp.resume",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonState {
    Normal,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AdapterEvent {
    BroadcastTrap { message: Message },
    IdentifyDiscovery,
    DrainButtonInput { max_bytes: usize },
    ButtonStateChanged { state: ButtonState },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectOutcome {
    pub effect: AdapterEvent,
    pub succeeded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_drained: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchResult {
    pub response: Option<Message>,
    pub traps: Vec<Message>,
    pub button_state: ButtonState,
    pub effects: Vec<EffectOutcome>,
}

/// Effects are explicit and implemented by the application. An implementation
/// must honor the supplied drain bound and return; no process operations are
/// implicit in the logical service.
pub trait SystemAdapter {
    fn broadcast_trap(&mut self, message: &Message) -> io::Result<()>;
    fn identify_discovery(&mut self) -> io::Result<()>;
    fn drain_button_input(&mut self, max_bytes: usize) -> io::Result<usize>;
    fn button_state_changed(&mut self, state: ButtonState) -> io::Result<()>;
}

/// Bounded, observable adapter for demos/tests. It never performs hardware I/O.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingAdapter {
    pub events: Vec<AdapterEvent>,
    pub dropped_events: u64,
    max_events: usize,
}

impl Default for RecordingAdapter {
    fn default() -> Self {
        Self::new(1024)
    }
}
impl RecordingAdapter {
    pub fn new(max_events: usize) -> Self {
        Self {
            events: Vec::new(),
            dropped_events: 0,
            max_events,
        }
    }
    fn record(&mut self, event: AdapterEvent) {
        if self.events.len() < self.max_events {
            self.events.push(event);
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }
}
impl SystemAdapter for RecordingAdapter {
    fn broadcast_trap(&mut self, message: &Message) -> io::Result<()> {
        self.record(AdapterEvent::BroadcastTrap {
            message: message.clone(),
        });
        Ok(())
    }
    fn identify_discovery(&mut self) -> io::Result<()> {
        self.record(AdapterEvent::IdentifyDiscovery);
        Ok(())
    }
    fn drain_button_input(&mut self, max_bytes: usize) -> io::Result<usize> {
        self.record(AdapterEvent::DrainButtonInput { max_bytes });
        Ok(0)
    }
    fn button_state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        self.record(AdapterEvent::ButtonStateChanged { state });
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("unsupported system MIB: {0}")]
    UnsupportedMib(String),
    #[error("version must not contain quote or frame-control characters")]
    InvalidVersion,
}

#[derive(Debug)]
pub struct SystemService {
    version: String,
    button_state: ButtonState,
    max_frame_bytes: usize,
}
impl SystemService {
    pub fn new(version: impl Into<String>) -> Result<Self, ServiceError> {
        Self::with_limit(version, DEFAULT_MAX_FRAME_BYTES)
    }
    pub fn with_limit(
        version: impl Into<String>,
        max_frame_bytes: usize,
    ) -> Result<Self, ServiceError> {
        let version = version.into();
        if version
            .bytes()
            .any(|b| matches!(b, 0 | b'\r' | b'\n' | b'"'))
        {
            return Err(ServiceError::InvalidVersion);
        }
        if version.len() > max_frame_bytes {
            return Err(ProtocolError::TooLarge(max_frame_bytes).into());
        }
        Ok(Self {
            version,
            button_state: ButtonState::Normal,
            max_frame_bytes,
        })
    }
    pub fn button_state(&self) -> ButtonState {
        self.button_state
    }
    pub fn max_frame_bytes(&self) -> usize {
        self.max_frame_bytes
    }

    pub fn handle<A: SystemAdapter>(
        &mut self,
        request: &Request,
        adapter: &mut A,
    ) -> Result<DispatchResult, ServiceError> {
        request.validate(self.max_frame_bytes)?;
        let message = |kind, data| Message {
            kind,
            id: request.id,
            mib: request.mib.clone(),
            data,
        };
        let mut result = DispatchResult {
            response: None,
            traps: Vec::new(),
            button_state: self.button_state,
            effects: Vec::new(),
        };
        match request.mib.as_str() {
            "c4.bs.ping" | "c4.bs.gv" => {
                // The leading space before the opening quote is present in the
                // native literal; the response builder adds its own separator.
                result.response = Some(message(
                    MessageKind::Response,
                    format!(" \"C4Server Version: {}\"", self.version),
                ));
            }
            "c4.tp.ident" => result
                .traps
                .push(message(MessageKind::Trap, request.data.clone())),
            "c4.tp.setloc" => {
                result
                    .traps
                    .push(message(MessageKind::Trap, request.data.clone()));
                result.response = Some(message(MessageKind::Response, request.data.clone()));
            }
            "c4.tp.suspend" | "c4.tp.resume" => {}
            _ => result.response = Some(message(MessageKind::Response, "error".into())),
        }
        // Validate everything before invoking the caller's effects.
        for output in result.response.iter().chain(result.traps.iter()) {
            output.encode(self.max_frame_bytes)?;
        }
        for trap in &result.traps {
            let effect = AdapterEvent::BroadcastTrap {
                message: trap.clone(),
            };
            result
                .effects
                .push(outcome(effect, adapter.broadcast_trap(trap), None));
        }
        match request.mib.as_str() {
            "c4.tp.ident" => result.effects.push(outcome(
                AdapterEvent::IdentifyDiscovery,
                adapter.identify_discovery(),
                None,
            )),
            "c4.tp.suspend" => {
                self.button_state = ButtonState::Complete;
                result.effects.push(outcome(
                    AdapterEvent::ButtonStateChanged {
                        state: self.button_state,
                    },
                    adapter.button_state_changed(self.button_state),
                    None,
                ));
            }
            "c4.tp.resume" => {
                let drained = adapter.drain_button_input(RESUME_DRAIN_LIMIT);
                let (io_result, count) = match drained {
                    Ok(n) if n <= RESUME_DRAIN_LIMIT => (Ok(()), Some(n)),
                    Ok(_) => (
                        Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "adapter exceeded button drain limit",
                        )),
                        None,
                    ),
                    Err(error) => (Err(error), None),
                };
                result.effects.push(outcome(
                    AdapterEvent::DrainButtonInput {
                        max_bytes: RESUME_DRAIN_LIMIT,
                    },
                    io_result,
                    count,
                ));
                // Native resets the state after the read, including read errors.
                self.button_state = ButtonState::Normal;
                result.effects.push(outcome(
                    AdapterEvent::ButtonStateChanged {
                        state: self.button_state,
                    },
                    adapter.button_state_changed(self.button_state),
                    None,
                ));
            }
            _ => {}
        }
        result.button_state = self.button_state;
        Ok(result)
    }
}
fn outcome(
    effect: AdapterEvent,
    result: io::Result<()>,
    bytes_drained: Option<usize>,
) -> EffectOutcome {
    let error = result.err().map(|e| e.to_string());
    EffectOutcome {
        effect,
        succeeded: error.is_none(),
        bytes_drained,
        error,
    }
}
