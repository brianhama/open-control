//! Explicit nonblocking input sources for the button/rotary machine.
//!
//! Linux evdev character devices and regular offline event files are accepted.
//! Device discovery, permissions changes and power commands are not performed.
//! The caller must dispatch returned actions and supply milliseconds elapsed
//! since opening. Packet numbers start at zero as a Rust process-local policy.

use crate::ButtonState;
use crate::buttons::{
    ButtonAction, ButtonMachine, ButtonProfile, InputEventAbi, InputEventDecoder,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const READ_LIMIT: usize = 1024;

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InputAbi {
    Linux32,
    Linux64,
}
impl Default for InputAbi {
    fn default() -> Self {
        if cfg!(target_pointer_width = "64") {
            Self::Linux64
        } else {
            Self::Linux32
        }
    }
}
impl InputAbi {
    fn event_abi(self) -> InputEventAbi {
        match self {
            Self::Linux32 => InputEventAbi::Linux32LittleEndian,
            Self::Linux64 => InputEventAbi::Linux64LittleEndian,
        }
    }
    fn size(self) -> usize {
        match self {
            Self::Linux32 => 16,
            Self::Linux64 => 24,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputProfileConfig {
    pub identify_mask: Option<u16>,
    pub reboot_mask: Option<u16>,
    pub suspend_mask: Option<u16>,
    pub power_off_mask: Option<u16>,
    pub repeat_base_mask: Option<u16>,
}
impl InputProfileConfig {
    pub fn profile(&self) -> ButtonProfile {
        let defaults = ButtonProfile::default();
        ButtonProfile {
            identify_mask: self.identify_mask.unwrap_or(defaults.identify_mask),
            reboot_mask: self.reboot_mask.unwrap_or(defaults.reboot_mask),
            suspend_mask: self.suspend_mask.unwrap_or(defaults.suspend_mask),
            power_off_mask: self.power_off_mask.unwrap_or(defaults.power_off_mask),
            repeat_base_mask: self.repeat_base_mask.unwrap_or(defaults.repeat_base_mask),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputDeviceConfig {
    pub buttons: Option<PathBuf>,
    pub rotary: Option<PathBuf>,
    #[serde(default)]
    pub abi: InputAbi,
    #[serde(default)]
    pub profile: InputProfileConfig,
}
impl InputDeviceConfig {
    /// Inspect configuration and file metadata without opening an input stream.
    /// Symlinks are permitted for Linux /dev/input/by-path device names.
    pub fn validate(&self) -> io::Result<()> {
        if self.buttons.is_none() && self.rotary.is_none() {
            return Err(invalid("configure at least one button or rotary input"));
        }
        for path in self.buttons.iter().chain(self.rotary.iter()) {
            if path.as_os_str().is_empty() {
                return Err(invalid("input path is empty"));
            }
            validate_file_type(&fs::metadata(path)?)?;
        }
        if let (Some(buttons), Some(rotary)) = (&self.buttons, &self.rotary) {
            if buttons == rotary || fs::canonicalize(buttons)? == fs::canonicalize(rotary)? {
                return Err(invalid("button and rotary inputs must be different files"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let first = fs::metadata(buttons)?;
                let second = fs::metadata(rotary)?;
                if first.dev() == second.dev() && first.ino() == second.ino() {
                    return Err(invalid("button and rotary inputs alias the same file"));
                }
            }
        }
        Ok(())
    }
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn validate_file_type(metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if metadata.is_file() || metadata.file_type().is_char_device() {
            return Ok(());
        }
    }
    #[cfg(not(unix))]
    if metadata.is_file() {
        return Ok(());
    }
    Err(invalid(
        "input must be a regular event file or a character device",
    ))
}

struct EventSource {
    reader: Box<dyn Read + Send>,
    decoder: InputEventDecoder,
    event_size: usize,
    offset: usize,
    skip: usize,
    eof: bool,
}
impl EventSource {
    fn new(reader: Box<dyn Read + Send>, abi: InputAbi) -> Self {
        Self {
            reader,
            decoder: InputEventDecoder::new(abi.event_abi()),
            event_size: abi.size(),
            offset: 0,
            skip: 0,
            eof: false,
        }
    }
    fn poll(&mut self) -> io::Result<Vec<crate::buttons::InputEvent>> {
        if self.eof {
            return Ok(Vec::new());
        }
        let mut bytes = [0; READ_LIMIT];
        let size = match self.reader.read(&mut bytes) {
            Ok(0) => {
                self.eof = true;
                self.decoder.finish().map_err(io::Error::other)?;
                return Ok(Vec::new());
            }
            Ok(size) => size,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        self.offset = (self.offset + size) % self.event_size;
        let skipped = self.skip.min(size);
        self.skip -= skipped;
        self.decoder
            .push(&bytes[skipped..size])
            .map_err(io::Error::other)
    }
    fn drain(&mut self, max_bytes: usize) -> io::Result<usize> {
        self.decoder.discard_pending();
        let mut bytes = [0; READ_LIMIT];
        let mut count = 0;
        let limit = max_bytes.min(READ_LIMIT);
        let result = (|| {
            while count < limit && !self.eof {
                let size = match self.reader.read(&mut bytes[..limit - count]) {
                    Ok(0) => {
                        self.eof = true;
                        break;
                    }
                    Ok(size) => size,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) =>
                    {
                        break;
                    }
                    Err(error) => return Err(error),
                };
                self.offset = (self.offset + size) % self.event_size;
                count += size;
            }
            Ok(count)
        })();
        // A bounded drain can stop halfway through a 24-byte or fragmented
        // record. Discard its remaining bytes on the next poll, preserving the
        // alignment of subsequent events rather than decoding a shifted stream.
        self.skip = (self.event_size - self.offset) % self.event_size;
        result
    }
}

pub struct InputDevices {
    buttons: Option<EventSource>,
    rotary: Option<EventSource>,
    machine: ButtonMachine,
    last_poll_ms: u64,
}
impl InputDevices {
    pub fn open(config: InputDeviceConfig) -> io::Result<Self> {
        config.validate()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
            fn open(path: &Path) -> io::Result<fs::File> {
                let file = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(path)?;
                validate_file_type(&file.metadata()?)?;
                Ok(file)
            }
            let buttons = config.buttons.as_deref().map(open).transpose()?;
            let rotary = config.rotary.as_deref().map(open).transpose()?;
            if let (Some(first), Some(second)) = (&buttons, &rotary) {
                let first = first.metadata()?;
                let second = second.metadata()?;
                if first.dev() == second.dev() && first.ino() == second.ino() {
                    return Err(invalid("button and rotary inputs alias the same open file"));
                }
            }
            Self::from_readers(
                config.abi,
                config.profile.profile(),
                buttons.map(|file| Box::new(file) as Box<dyn Read + Send>),
                rotary.map(|file| Box::new(file) as Box<dyn Read + Send>),
            )
        }
        #[cfg(not(unix))]
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nonblocking input files require Unix",
        ))
    }
    /// Embedding/test hook. Readers must return promptly, obey Read's size
    /// contract, and use WouldBlock when temporarily idle. One read per source
    /// per poll is attempted; the module cannot preempt a blocking custom reader.
    pub fn from_readers(
        abi: InputAbi,
        profile: ButtonProfile,
        buttons: Option<Box<dyn Read + Send>>,
        rotary: Option<Box<dyn Read + Send>>,
    ) -> io::Result<Self> {
        if buttons.is_none() && rotary.is_none() {
            return Err(invalid("configure at least one input reader"));
        }
        Ok(Self {
            buttons: buttons.map(|reader| EventSource::new(reader, abi)),
            rotary: rotary.map(|reader| EventSource::new(reader, abi)),
            machine: ButtonMachine::new(profile, 0, 0).map_err(io::Error::other)?,
            last_poll_ms: 0,
        })
    }
    pub fn poll(&mut self, now_ms: u64) -> io::Result<Vec<ButtonAction>> {
        if now_ms < self.last_poll_ms {
            return Err(invalid("input clock moved backwards"));
        }
        now_ms
            .checked_add(crate::buttons::HOLD_MILLISECONDS)
            .ok_or_else(|| invalid("input clock deadline overflow"))?;
        self.last_poll_ms = now_ms;
        let mut actions = Vec::new();
        if let Some(source) = self.buttons.as_mut() {
            for event in source.poll()? {
                actions.extend(
                    self.machine
                        .button(event, now_ms)
                        .map_err(io::Error::other)?,
                );
            }
        }
        if let Some(source) = self.rotary.as_mut() {
            for event in source.poll()? {
                actions.extend(self.machine.rotary(event));
            }
        }
        actions.extend(self.machine.poll(now_ms).map_err(io::Error::other)?);
        Ok(actions)
    }
    /// Drain only button bytes, as native NotifyResume does. The returned count
    /// excludes already-buffered bytes; at most min(max_bytes, 1,024) are read.
    pub fn drain(&mut self, max_bytes: usize) -> io::Result<usize> {
        self.buttons
            .as_mut()
            .map_or(Ok(0), |source| source.drain(max_bytes))
    }
    pub fn state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        match state {
            ButtonState::Normal => self.machine.notify_resume(),
            ButtonState::Complete => self.machine.notify_suspend(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fn event(event_type: u16, code: u16, value: i32) -> Vec<u8> {
        let mut bytes = vec![0; 8];
        bytes.extend(event_type.to_le_bytes());
        bytes.extend(code.to_le_bytes());
        bytes.extend(value.to_le_bytes());
        bytes
    }
    struct Chunks(VecDeque<Vec<u8>>);
    impl Read for Chunks {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            let Some(chunk) = self.0.front_mut() else {
                return Ok(0);
            };
            let count = output.len().min(chunk.len());
            output[..count].copy_from_slice(&chunk[..count]);
            chunk.drain(..count);
            if chunk.is_empty() {
                self.0.pop_front();
            }
            Ok(count)
        }
    }
    fn input(bytes: Vec<u8>) -> InputDevices {
        InputDevices::from_readers(
            InputAbi::Linux32,
            ButtonProfile::default(),
            Some(Box::new(Cursor::new(bytes))),
            None,
        )
        .unwrap()
    }
    #[test]
    fn fragments_and_eof_are_handled_without_losing_records() {
        let bytes = event(1, 63, 1);
        let mut input = InputDevices::from_readers(
            InputAbi::Linux32,
            ButtonProfile::default(),
            Some(Box::new(Chunks(
                [bytes[..3].to_vec(), bytes[3..].to_vec()].into(),
            ))),
            None,
        )
        .unwrap();
        assert!(input.poll(0).unwrap().is_empty());
        let actions = input.poll(1).unwrap();
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[1], ButtonAction::Identify);
        assert!(input.poll(2).unwrap().is_empty());
        let mut truncated = self::input(event(1, 63, 1)[..15].to_vec());
        assert!(truncated.poll(0).unwrap().is_empty());
        assert!(truncated.poll(1).is_err());
    }
    #[test]
    fn poll_and_drain_are_bounded_and_drain_preserves_alignment() {
        let mut wire = Vec::new();
        for _ in 0..70 {
            wire.extend(event(1, 60, 1));
        }
        let mut input = input(wire);
        assert_eq!(input.poll(0).unwrap().len(), 64);
        assert_eq!(input.poll(1).unwrap().len(), 6);
        let mut input = self::input([event(1, 60, 1), event(1, 61, 1)].concat());
        assert_eq!(input.drain(3).unwrap(), 3);
        let actions = input.poll(0).unwrap();
        assert_eq!(actions.len(), 1);
        let ButtonAction::Trap(message) = &actions[0] else {
            panic!()
        };
        assert_eq!(message.data, "2 0");
        let mut large = self::input(vec![0; 2000]);
        assert_eq!(large.drain(usize::MAX).unwrap(), READ_LIMIT);
    }
    #[test]
    fn rotary_reader_and_state_notifications() {
        let mut input = InputDevices::from_readers(
            InputAbi::Linux32,
            ButtonProfile::default(),
            None,
            Some(Box::new(Cursor::new(event(2, 0, -1)))),
        )
        .unwrap();
        let actions = input.poll(0).unwrap();
        let ButtonAction::Trap(message) = &actions[0] else {
            panic!()
        };
        assert_eq!(message.mib, "c4.bs.dial");
        assert_eq!(message.data, "0 0");
        assert_eq!(input.drain(1024).unwrap(), 0);
        input.state_changed(ButtonState::Complete).unwrap();
        assert_eq!(
            input.machine.state(),
            crate::buttons::SuspendState::Complete
        );
        input.state_changed(ButtonState::Normal).unwrap();
        assert_eq!(input.machine.state(), crate::buttons::SuspendState::Normal);
    }
    #[test]
    fn temporary_idle_and_invalid_clock_do_not_consume_future_events() {
        struct IdleThenEvent {
            idle: bool,
            event: Cursor<Vec<u8>>,
        }
        impl Read for IdleThenEvent {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                if self.idle {
                    self.idle = false;
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                self.event.read(bytes)
            }
        }
        let reader = IdleThenEvent {
            idle: true,
            event: Cursor::new(event(1, 60, 1)),
        };
        let mut input = InputDevices::from_readers(
            InputAbi::Linux32,
            ButtonProfile::default(),
            Some(Box::new(reader)),
            None,
        )
        .unwrap();
        assert!(input.poll(10).unwrap().is_empty());
        assert!(input.poll(9).is_err());
        assert!(input.poll(u64::MAX).is_err());
        assert_eq!(input.poll(11).unwrap().len(), 1);
    }

    #[test]
    fn configuration_is_strict_and_masks_default_to_native() {
        let config: InputDeviceConfig =
            serde_json::from_str(r#"{"buttons":null,"profile":{"reboot_mask":0}}"#).unwrap();
        assert_eq!(config.profile.profile().reboot_mask, 0);
        assert_eq!(config.profile.profile().identify_mask, 8);
        assert!(config.validate().is_err());
        assert!(
            serde_json::from_str::<InputDeviceConfig>(r#"{"buttons":"x","abi":"automatic"}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<InputDeviceConfig>(r#"{"buttons":"x","extra":1}"#).is_err());
        assert!(
            serde_json::from_str::<InputDeviceConfig>(r#"{"buttons":"x","profile":{"extra":1}}"#)
                .is_err()
        );
    }
    #[test]
    #[cfg(unix)]
    fn reads_real_file_and_rejects_aliases_and_directories() {
        let root = std::env::temp_dir().join(format!(
            "c4-input-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let path = root.join("events");
        fs::write(&path, event(1, 63, 0)).unwrap();
        let mut config = InputDeviceConfig {
            buttons: Some(path.clone()),
            rotary: None,
            abi: InputAbi::Linux32,
            profile: InputProfileConfig::default(),
        };
        let mut input = InputDevices::open(config.clone()).unwrap();
        assert_eq!(input.poll(0).unwrap().len(), 1);
        assert!(input.poll(1).unwrap().is_empty());
        config.rotary = Some(path.clone());
        assert!(config.validate().is_err());
        let alias = root.join("alias");
        fs::hard_link(&path, &alias).unwrap();
        config.rotary = Some(alias);
        assert!(config.validate().is_err());
        config.rotary = None;
        config.buttons = Some(root);
        assert!(config.validate().is_err());
    }
}
