#![forbid(unsafe_code)]

pub mod commands;
pub mod composer;
pub mod compression;
pub mod device_command;
pub mod events;
pub mod gzip;
mod json;
mod legacy_xml;
pub mod message;
pub mod protobuf;
pub mod readonly;
pub mod response;
pub mod transport;
pub mod transport_response;
pub mod variable_lifecycle;
pub mod variable_notification;

pub use message::{Message, MessageError, Parameter, ValueType};
pub use transport::{FrameDecoder, FrameError, encode_frame};
