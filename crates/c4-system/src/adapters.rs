//! Concrete, opt-in adapters for the MIB service. Device signaling and trap
//! delivery remain explicit application hooks; no shell/process operations run.

use crate::discovery::{DiscoveryEndpoint, DiscoveryPacket};
use crate::{ButtonState, Message, SystemAdapter};
use std::io;
use std::net::SocketAddr;

pub trait ButtonInput {
    /// Drain currently available input without blocking and honor max_bytes.
    fn drain(&mut self, max_bytes: usize) -> io::Result<usize>;
    fn state_changed(&mut self, state: ButtonState) -> io::Result<()>;
}

/// MIB discovery identification sends a caller-provisioned, validated packet.
/// The extra identify hook can notify a separately supervised discovery daemon.
/// All callbacks run synchronously and must obey the server's prompt-return
/// contract. A failed packet send still invokes the hook, matching c4server's
/// observed ordering; either failure remains visible to the MIB caller.
pub struct IoSystemAdapter<B, T, I> {
    discovery: DiscoveryEndpoint,
    identify_packet: Vec<u8>,
    destination: SocketAddr,
    button: B,
    trap_sink: T,
    identify_hook: I,
}

impl<B, T, I> IoSystemAdapter<B, T, I>
where
    B: ButtonInput,
    T: FnMut(&Message) -> io::Result<()>,
    I: FnMut() -> io::Result<()>,
{
    pub fn new(
        discovery: DiscoveryEndpoint,
        identify_packet: Vec<u8>,
        destination: SocketAddr,
        button: B,
        trap_sink: T,
        identify_hook: I,
    ) -> io::Result<Self> {
        let packet = DiscoveryPacket::parse(&identify_packet).map_err(io::Error::other)?;
        if !matches!(
            packet.kind(),
            crate::discovery::PacketKind::Alive | crate::discovery::PacketKind::Identify
        ) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "identify requires an advertisement",
            ));
        }
        Ok(Self {
            discovery,
            identify_packet,
            destination,
            button,
            trap_sink,
            identify_hook,
        })
    }

    pub fn button(&self) -> &B {
        &self.button
    }
    pub fn button_mut(&mut self) -> &mut B {
        &mut self.button
    }
}

impl<B, T, I> SystemAdapter for IoSystemAdapter<B, T, I>
where
    B: ButtonInput,
    T: FnMut(&Message) -> io::Result<()>,
    I: FnMut() -> io::Result<()>,
{
    fn broadcast_trap(&mut self, message: &Message) -> io::Result<()> {
        (self.trap_sink)(message)
    }
    fn identify_discovery(&mut self) -> io::Result<()> {
        let sent = self
            .discovery
            .send_raw(&self.identify_packet, self.destination)
            .map_err(io::Error::other);
        let hook = (self.identify_hook)();
        match (sent, hook) {
            (Err(send), Err(hook)) => Err(io::Error::other(format!(
                "discovery send: {send}; identify hook: {hook}"
            ))),
            (Err(error), _) | (_, Err(error)) => Err(error),
            _ => Ok(()),
        }
    }
    fn drain_button_input(&mut self, max_bytes: usize) -> io::Result<usize> {
        self.button.drain(max_bytes)
    }
    fn button_state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        self.button.state_changed(state)
    }
}

/// Real nonblocking input drain on a caller-supplied Unix stream. A hardware
/// supervisor can forward device events through this stream; event byte format
/// and board-specific GPIO/serial drivers remain the supervisor's responsibility.
#[cfg(unix)]
pub struct UnixButtonInput<F> {
    stream: std::os::unix::net::UnixStream,
    state_sink: F,
}

#[cfg(unix)]
impl<F: FnMut(ButtonState) -> io::Result<()>> UnixButtonInput<F> {
    pub fn new(stream: std::os::unix::net::UnixStream, state_sink: F) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self { stream, state_sink })
    }
}

#[cfg(unix)]
impl<F: FnMut(ButtonState) -> io::Result<()>> ButtonInput for UnixButtonInput<F> {
    fn drain(&mut self, max_bytes: usize) -> io::Result<usize> {
        use std::io::Read;
        let mut bytes = [0; 1024];
        let mut count = 0;
        while count < max_bytes {
            let wanted = bytes.len().min(max_bytes - count);
            match self.stream.read(&mut bytes[..wanted]) {
                Ok(0) => break,
                Ok(n) => count += n,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => break,
                Err(error) => return Err(error),
            }
        }
        Ok(count)
    }
    fn state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        (self.state_sink)(state)
    }
}
