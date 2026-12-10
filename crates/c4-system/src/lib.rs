//! Bounded implementation of selected c4server MIB behavior.

pub mod adapters;
pub mod buttons;
pub mod c4server;
pub mod config;
pub mod director_discovery;
pub mod discovery;
pub mod input_devices;
pub mod protocol;
pub mod server;
pub mod server_discovery;
pub mod service;

pub use protocol::{FrameDecoder, Message, MessageKind, ProtocolError, Request, parse_request};
pub use server::{ServerConfig, ServerReport, SystemServer};
pub use service::{
    AdapterEvent, ButtonState, DispatchResult, EffectOutcome, RecordingAdapter, SUPPORTED_MIBS,
    ServiceError, SystemAdapter, SystemService,
};
