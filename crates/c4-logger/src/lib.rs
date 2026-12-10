#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

pub mod config;
pub mod layout;
mod level;
mod logger;
mod rotation;
pub mod syslog;

pub use config::{
    AppenderConfig, ConfigError, ConfigSource, Configuration, Discovery, LoggerConfig,
    MAX_BACKUP_INDEX, MAX_ROTATION_BYTES, Output, Rotation, SelectedConfig,
};
pub use layout::{LayoutError, PatternLayout};
pub use level::{LogLevel, ParseLevelError, log_level_to_lx, log_level_to_string, log_lx_to_level};
#[cfg(unix)]
pub use logger::SighupReload;
pub use logger::{AppenderFailure, Delivery, Logger, LoggerError};

use std::time::SystemTime;

/// Context belonging to this record. Missing fields produce explicit errors
/// when a pattern needs them; historical/remote records never borrow the
/// receiving thread's identity or assume UTC was the sender's local timezone.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecordContext<'a> {
    pub hostname: Option<&'a str>,
    pub process_id: Option<u32>,
    pub thread_id: Option<&'a str>,
    pub utc_offset_seconds: Option<i32>,
    pub timezone_name: Option<&'a str>,
}

/// A caller-supplied timestamp/thread name permits deterministic formatting.
#[derive(Clone, Debug)]
pub struct Record<'a> {
    pub level: LogLevel,
    pub logger: &'a str,
    pub message: &'a str,
    pub timestamp: SystemTime,
    pub thread: &'a str,
}

pub const MAX_RECORD_BYTES: usize = 1024 * 1024;
pub const MAX_CATEGORY_BYTES: usize = 4096;
pub const MAX_DELIVERY_BYTES: usize = 8 * 1024 * 1024;
