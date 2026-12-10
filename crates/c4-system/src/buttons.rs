//! c4server Linux input-event translation and logical button state.

use crate::{Message, MessageKind};
use thiserror::Error;

pub const NATIVE_KEY_CODES: [u16; 16] = [
    60, 61, 62, 63, 1, 119, 102, 107, 104, 109, 28, 103, 108, 105, 106, 205,
];
pub const HOLD_MILLISECONDS: u64 = 5_000;
pub const REPEAT_MILLISECONDS: u64 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEventAbi {
    Linux32LittleEndian,
    Linux64LittleEndian,
}
impl InputEventAbi {
    fn size(self) -> usize {
        match self {
            Self::Linux32LittleEndian => 16,
            Self::Linux64LittleEndian => 24,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub event_type: u16,
    pub code: u16,
    pub value: i32,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum InputError {
    #[error("input event stream ended inside a record")]
    Truncated,
    #[error("input chunk exceeds 64 KiB")]
    TooLarge,
    #[error("button clock moved backwards")]
    ClockReversed,
    #[error("button clock deadline overflow")]
    ClockOverflow,
}

/// Streaming decoder with at most 23 buffered bytes and 64 KiB per input call.
/// Event timestamps are ignored: timers use the caller's monotonic clock.
pub struct InputEventDecoder {
    abi: InputEventAbi,
    pending: [u8; 24],
    used: usize,
}
impl InputEventDecoder {
    pub fn new(abi: InputEventAbi) -> Self {
        Self {
            abi,
            pending: [0; 24],
            used: 0,
        }
    }
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<Vec<InputEvent>, InputError> {
        if bytes.len() > 65536 {
            return Err(InputError::TooLarge);
        }
        let mut events = Vec::new();
        let size = self.abi.size();
        while !bytes.is_empty() {
            let count = (size - self.used).min(bytes.len());
            self.pending[self.used..self.used + count].copy_from_slice(&bytes[..count]);
            self.used += count;
            bytes = &bytes[count..];
            if self.used == size {
                let tail = &self.pending[size - 8..size];
                events.push(InputEvent {
                    event_type: u16::from_le_bytes(tail[..2].try_into().unwrap()),
                    code: u16::from_le_bytes(tail[2..4].try_into().unwrap()),
                    value: i32::from_le_bytes(tail[4..8].try_into().unwrap()),
                });
                self.used = 0;
            }
        }
        Ok(events)
    }
    pub fn finish(&self) -> Result<(), InputError> {
        if self.used == 0 {
            Ok(())
        } else {
            Err(InputError::Truncated)
        }
    }
    /// Use after the owner drains queued device bytes on a resume notification.
    pub fn discard_pending(&mut self) {
        self.used = 0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspendState {
    Normal,
    PreSuspend,
    Pending,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ButtonAction {
    Trap(Message),
    Identify,
    RebootRequested,
    PowerOffRequested,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonProfile {
    pub identify_mask: u16,
    pub reboot_mask: u16,
    pub suspend_mask: u16,
    pub power_off_mask: u16,
    pub repeat_base_mask: u16,
}
impl Default for ButtonProfile {
    fn default() -> Self {
        Self {
            identify_mask: 8,
            reboot_mask: 8,
            suspend_mask: 0,
            power_off_mask: 0,
            repeat_base_mask: 14,
        }
    }
}

pub struct ButtonMachine {
    profile: ButtonProfile,
    released: u16,
    repeat_previous: u16,
    state: SuspendState,
    next_packet: u16,
    clock: u64,
    repeat_due: u64,
    hold_due: Option<u64>,
    power_triggered: bool,
}
impl ButtonMachine {
    /// Packet-number seed is explicit; native process-global sequence startup
    /// and wrap policy are not reconstructed by this module.
    pub fn new(profile: ButtonProfile, packet_seed: u16, now_ms: u64) -> Result<Self, InputError> {
        let repeat_due = now_ms
            .checked_add(REPEAT_MILLISECONDS)
            .ok_or(InputError::ClockOverflow)?;
        Ok(Self {
            profile,
            released: u16::MAX,
            repeat_previous: 0,
            state: SuspendState::Normal,
            next_packet: packet_seed,
            clock: now_ms,
            repeat_due,
            hold_due: None,
            power_triggered: false,
        })
    }
    pub fn state(&self) -> SuspendState {
        self.state
    }
    pub fn released_mask(&self) -> u16 {
        self.released
    }
    pub fn notify_suspend(&mut self) {
        self.state = SuspendState::Complete;
    }
    /// The owner must first drain at most 1,024 bytes from its input source.
    /// Native resume changes state without resetting the pressed-button mask.
    pub fn notify_resume(&mut self) {
        self.state = SuspendState::Normal;
    }
    fn validate_clock(&self, now: u64) -> Result<(), InputError> {
        if now < self.clock {
            return Err(InputError::ClockReversed);
        }
        // Reserve both possible deadlines before mutating any state.
        now.checked_add(HOLD_MILLISECONDS)
            .ok_or(InputError::ClockOverflow)?;
        Ok(())
    }
    fn pressed(&self, mask: u16) -> bool {
        mask != 0 && !self.released & mask == mask
    }
    fn trap(&mut self, mib: &str, data: String) -> ButtonAction {
        let id = self.next_packet;
        self.next_packet = self.next_packet.wrapping_add(1);
        ButtonAction::Trap(Message {
            kind: MessageKind::Trap,
            id: id.into(),
            mib: mib.into(),
            data,
        })
    }
    pub fn button(
        &mut self,
        event: InputEvent,
        now_ms: u64,
    ) -> Result<Vec<ButtonAction>, InputError> {
        self.validate_clock(now_ms)?;
        self.clock = now_ms;
        if self.power_triggered || event.event_type != 1 {
            return Ok(Vec::new());
        }
        let Some(index) = NATIVE_KEY_CODES.iter().position(|code| *code == event.code) else {
            return Ok(Vec::new());
        };
        // Every nonzero value, including EV_KEY autorepeat, is treated
        // as a press and emits another press trap.
        let pressed = event.value != 0;
        if pressed {
            self.released &= !(1 << index);
        } else {
            self.released |= 1 << index;
        }
        if pressed {
            if self.pressed(self.profile.suspend_mask) {
                if self.state == SuspendState::Normal {
                    self.state = SuspendState::PreSuspend;
                }
            } else if self.state == SuspendState::Complete {
                self.state = SuspendState::Normal;
            }
            if self.pressed(self.profile.reboot_mask) || self.pressed(self.profile.power_off_mask) {
                self.hold_due = Some(now_ms + HOLD_MILLISECONDS);
            }
        } else {
            if self.released & self.profile.suspend_mask != 0 {
                if self.state == SuspendState::PreSuspend {
                    self.state = SuspendState::Pending;
                }
            } else {
                self.state = SuspendState::Normal;
            }
            if self.released & (self.profile.reboot_mask | self.profile.power_off_mask) != 0 {
                self.hold_due = None;
            }
        }
        let mut actions = vec![self.trap(
            "c4.bs.bc",
            format!("{:x} {}", index + 1, u8::from(!pressed)),
        )];
        if self.pressed(self.profile.identify_mask) {
            actions.push(ButtonAction::Identify);
        }
        Ok(actions)
    }
    pub fn rotary(&mut self, event: InputEvent) -> Vec<ButtonAction> {

        if event.event_type != 2 || event.code != 0 {
            return Vec::new();
        }
        let direction = match event.value {
            -1 => 0,
            1 => 1,
            _ => return Vec::new(),
        };
        vec![self.trap("c4.bs.dial", format!("0 {direction}"))]
    }
    /// Poll once per service iteration. Missed repeat intervals are not replayed.
    /// Native repeat scans indices 0..14 (index 15 has no held-repeat trap).
    pub fn poll(&mut self, now_ms: u64) -> Result<Vec<ButtonAction>, InputError> {
        self.validate_clock(now_ms)?;
        self.clock = now_ms;
        let mut actions = Vec::new();
        if self.power_triggered {
            return Ok(actions);
        }
        if now_ms >= self.repeat_due
            && self.released & self.profile.repeat_base_mask != self.profile.repeat_base_mask
        {
            self.repeat_due = now_ms + REPEAT_MILLISECONDS;
            let held = !(self.repeat_previous | self.released);
            for index in 0..15 {
                if held & (1 << index) != 0 {
                    actions.push(self.trap("c4.bs.bc", format!("{:x} 2", index + 1)));
                }
            }
            self.repeat_previous = self.released;
        }
        if self.hold_due.is_some_and(|deadline| now_ms >= deadline) {
            self.hold_due = None;
            // The native Run loop checks reboot before power-off, sharing one
            // timer. Default profile has only reboot enabled.
            if self.profile.reboot_mask != 0 {
                self.power_triggered = true;
                actions.push(ButtonAction::RebootRequested);
            } else if self.profile.power_off_mask != 0 {
                self.power_triggered = true;
                actions.push(ButtonAction::PowerOffRequested);
            }
        }
        Ok(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(code: u16, value: i32) -> InputEvent {
        InputEvent {
            event_type: 1,
            code,
            value,
        }
    }
    fn machine() -> ButtonMachine {
        ButtonMachine::new(ButtonProfile::default(), 42, 0).unwrap()
    }
    #[test]
    fn literal_press_release_vectors_and_identification() {
        let mut machine = machine();
        let press = machine.button(key(63, 1), 0).unwrap();
        let ButtonAction::Trap(message) = &press[0] else {
            panic!()
        };
        assert_eq!(message.encode(1024).unwrap(), b"0t002a c4.bs.bc 4 0\r\n");
        assert_eq!(press[1], ButtonAction::Identify);
        let release = machine.button(key(63, 0), 100).unwrap();
        let ButtonAction::Trap(message) = &release[0] else {
            panic!()
        };
        assert_eq!(message.encode(1024).unwrap(), b"0t002b c4.bs.bc 4 1\r\n");
        assert_eq!(release.len(), 1);
        let event = machine.button(key(205, 1), 101).unwrap();
        let ButtonAction::Trap(message) = &event[0] else {
            panic!()
        };
        assert_eq!(message.data, "10 0");
    }
    #[test]
    fn hold_expires_once_and_release_cancels() {
        let mut machine = machine();
        machine.button(key(63, 1), 0).unwrap();
        assert!(
            !machine
                .poll(4999)
                .unwrap()
                .contains(&ButtonAction::RebootRequested)
        );
        assert!(
            machine
                .poll(5000)
                .unwrap()
                .contains(&ButtonAction::RebootRequested)
        );
        assert!(machine.poll(6000).unwrap().is_empty());
        assert!(machine.button(key(63, 0), 6001).unwrap().is_empty());
        let mut cancelled = self::machine();
        cancelled.button(key(63, 1), 0).unwrap();
        cancelled.button(key(63, 0), 4999).unwrap();
        assert!(
            !cancelled
                .poll(5000)
                .unwrap()
                .contains(&ButtonAction::RebootRequested)
        );
    }
    #[test]
    fn autorepeat_restarts_hold_and_held_repeats_have_value_two() {
        let mut machine = machine();
        machine.button(key(63, 1), 0).unwrap();
        let actions = machine.poll(200).unwrap();
        let ButtonAction::Trap(message) = &actions[0] else {
            panic!()
        };
        assert_eq!(message.data, "4 2");
        machine.button(key(63, 2), 4500).unwrap();
        assert!(
            !machine
                .poll(5000)
                .unwrap()
                .contains(&ButtonAction::RebootRequested)
        );
        assert!(
            machine
                .poll(9500)
                .unwrap()
                .contains(&ButtonAction::RebootRequested)
        );
    }
    #[test]
    fn suspend_resume_and_configured_poweroff() {
        let mut machine = ButtonMachine::new(
            ButtonProfile {
                suspend_mask: 1,
                reboot_mask: 0,
                power_off_mask: 1,
                ..ButtonProfile::default()
            },
            0,
            0,
        )
        .unwrap();
        machine.button(key(60, 1), 0).unwrap();
        assert_eq!(machine.state(), SuspendState::PreSuspend);
        machine.button(key(60, 0), 1).unwrap();
        assert_eq!(machine.state(), SuspendState::Pending);
        machine.notify_suspend();
        assert_eq!(machine.state(), SuspendState::Complete);
        machine.notify_resume();
        assert_eq!(machine.state(), SuspendState::Normal);
        machine.button(key(60, 1), 10).unwrap();
        assert!(
            machine
                .poll(5010)
                .unwrap()
                .contains(&ButtonAction::PowerOffRequested)
        );
    }
    #[test]
    fn rotary_only_accepts_relative_axis_zero_unit_steps() {
        let mut machine = machine();
        for (value, expected) in [(-1, "0 0"), (1, "0 1")] {
            let result = machine.rotary(InputEvent {
                event_type: 2,
                code: 0,
                value,
            });
            let ButtonAction::Trap(message) = &result[0] else {
                panic!()
            };
            assert_eq!(message.mib, "c4.bs.dial");
            assert_eq!(message.data, expected);
        }
        for event in [
            InputEvent {
                event_type: 2,
                code: 1,
                value: 1,
            },
            InputEvent {
                event_type: 2,
                code: 0,
                value: 2,
            },
            key(63, 1),
        ] {
            assert!(machine.rotary(event).is_empty());
        }
    }
    #[test]
    fn clock_errors_do_not_change_button_state() {
        let mut machine = machine();
        machine.button(key(63, 1), 10).unwrap();
        let mask = machine.released_mask();
        assert_eq!(
            machine.button(key(63, 0), 9),
            Err(InputError::ClockReversed)
        );
        assert_eq!(
            machine.button(key(63, 0), u64::MAX),
            Err(InputError::ClockOverflow)
        );
        assert_eq!(machine.released_mask(), mask);
    }
    #[test]
    fn decodes_both_explicit_abis_at_every_fragment_boundary() {
        for abi in [
            InputEventAbi::Linux32LittleEndian,
            InputEventAbi::Linux64LittleEndian,
        ] {
            let mut wire = vec![0x7f; abi.size() - 8];
            wire.extend_from_slice(&[1, 0, 63, 0, 255, 255, 255, 255]);
            for split in 0..=wire.len() {
                let mut decoder = InputEventDecoder::new(abi);
                let mut events = decoder.push(&wire[..split]).unwrap();
                events.extend(decoder.push(&wire[split..]).unwrap());
                assert_eq!(events, vec![key(63, -1)]);
                decoder.finish().unwrap();
            }
            let mut decoder = InputEventDecoder::new(abi);
            decoder.push(&wire[..3]).unwrap();
            assert_eq!(decoder.finish(), Err(InputError::Truncated));
            decoder.discard_pending();
            decoder.finish().unwrap();
            assert_eq!(decoder.push(&vec![0; 65537]), Err(InputError::TooLarge));
        }
    }
}
