//! Bounded datagram codecs, expiring discovery state and explicit UDP I/O.
//!
//! SSDP and SDDP notification formats are described in the crate README.
//! These are unauthenticated advertisements, never authorization or delivery
//! receipts. Multicast membership and every send are opt-in caller operations.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;
use thiserror::Error;

pub const SSDP_MULTICAST: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
pub const SDDP_MULTICAST: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1902);
pub const MAX_DATAGRAM_BYTES: usize = 8 * 1024;
pub const MAX_HEADERS: usize = 64;
pub const MAX_HEADER_BYTES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryProtocol {
    Sddp,
    Ssdp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PacketKind {
    Search,
    Response,
    Alive,
    Offline,
    Identify,
}

/// Header values retain their wire representation, including SDDP quotes.
/// Names are normalized to lowercase and duplicate names are rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryPacket {
    protocol: DiscoveryProtocol,
    kind: PacketKind,
    target: Option<String>,
    headers: BTreeMap<String, String>,
}

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("discovery datagram exceeds its bound")]
    TooLarge,
    #[error("invalid discovery datagram: {0}")]
    Invalid(&'static str),
    #[error("missing or invalid discovery header: {0}")]
    Header(&'static str),
    #[error("discovery cache is at capacity")]
    Capacity,
    #[error("discovery clock moved backwards")]
    ClockReversed,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl DiscoveryPacket {
    pub fn new(
        protocol: DiscoveryProtocol,
        kind: PacketKind,
        target: Option<&str>,
    ) -> Result<Self, DiscoveryError> {
        if kind == PacketKind::Search {
            let target = target.ok_or(DiscoveryError::Invalid("missing search target"))?;
            if target.is_empty()
                || target.len() > MAX_HEADER_BYTES
                || !target.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(DiscoveryError::Invalid("invalid search target"));
            }
        } else if target.is_some() {
            return Err(DiscoveryError::Invalid("unexpected search target"));
        }
        if protocol == DiscoveryProtocol::Ssdp && kind == PacketKind::Identify {
            return Err(DiscoveryError::Invalid(
                "SSDP identify uses an alive header",
            ));
        }
        let mut packet = Self {
            protocol,
            kind,
            target: target.map(str::to_owned),
            headers: BTreeMap::new(),
        };
        if protocol == DiscoveryProtocol::Ssdp {
            match kind {
                PacketKind::Search => packet.insert_header("ST", target.unwrap())?,
                PacketKind::Alive => packet.insert_header("NTS", "ssdp:alive")?,
                PacketKind::Offline => packet.insert_header("NTS", "ssdp:byebye")?,
                _ => {}
            }
        }
        Ok(packet)
    }

    pub fn protocol(&self) -> DiscoveryProtocol {
        self.protocol
    }

    pub fn kind(&self) -> PacketKind {
        self.kind
    }

    pub fn target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// Decode a quoted SDDP string or return the unquoted SSDP value.
    pub fn text_header(&self, name: &str) -> Option<String> {
        let value = self.header(name)?;
        if self.protocol == DiscoveryProtocol::Sddp {
            serde_json::from_str::<String>(value).ok()
        } else {
            Some(value.to_owned())
        }
    }

    pub fn insert_text_header(&mut self, name: &str, value: &str) -> Result<(), DiscoveryError> {
        if value.chars().any(char::is_control) {
            return Err(DiscoveryError::Invalid("control character in header"));
        }
        let wire = if self.protocol == DiscoveryProtocol::Sddp {
            serde_json::to_string(value).map_err(|_| DiscoveryError::Invalid("header string"))?
        } else {
            value.to_owned()
        };
        self.insert_header(name, &wire)
    }

    /// Insert one raw header. Replacing a header requires constructing a new
    /// packet, preventing case variants from silently changing its meaning.
    pub fn insert_header(&mut self, name: &str, value: &str) -> Result<(), DiscoveryError> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || value.bytes().any(|b| b < 0x20 || b == 0x7f)
        {
            return Err(DiscoveryError::Invalid("invalid header"));
        }
        if name.len() + value.len() + 2 > MAX_HEADER_BYTES || self.headers.len() >= MAX_HEADERS {
            return Err(DiscoveryError::TooLarge);
        }
        let name = name.to_ascii_lowercase();
        if self.headers.contains_key(&name) {
            return Err(DiscoveryError::Invalid("duplicate header"));
        }
        self.headers.insert(name, value.to_owned());
        Ok(())
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, DiscoveryError> {
        if bytes.len() > MAX_DATAGRAM_BYTES {
            return Err(DiscoveryError::TooLarge);
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| DiscoveryError::Invalid("datagram must be UTF-8"))?;
        let text = text
            .strip_suffix("\r\n")
            .ok_or(DiscoveryError::Invalid("missing CRLF"))?;
        let text = text.strip_suffix("\r\n").unwrap_or(text);
        let mut lines = text.split("\r\n");
        let first = lines
            .next()
            .ok_or(DiscoveryError::Invalid("missing statement"))?;
        let (protocol, kind, target) = match first {
            "NOTIFY ALIVE SDDP/1.0" => (DiscoveryProtocol::Sddp, PacketKind::Alive, None),
            "NOTIFY OFFLINE SDDP/1.0" => (DiscoveryProtocol::Sddp, PacketKind::Offline, None),
            "NOTIFY IDENTIFY SDDP/1.0" => (DiscoveryProtocol::Sddp, PacketKind::Identify, None),
            "SDDP/1.0 200 OK" => (DiscoveryProtocol::Sddp, PacketKind::Response, None),
            "NOTIFY * HTTP/1.1" => (DiscoveryProtocol::Ssdp, PacketKind::Alive, None),
            "HTTP/1.1 200 OK" => (DiscoveryProtocol::Ssdp, PacketKind::Response, None),
            "M-SEARCH * HTTP/1.1" => (DiscoveryProtocol::Ssdp, PacketKind::Search, Some("*")),
            _ if first.starts_with("SEARCH ") && first.ends_with(" SDDP/1.0") => (
                DiscoveryProtocol::Sddp,
                PacketKind::Search,
                Some(&first[7..first.len() - 9]),
            ),
            _ => return Err(DiscoveryError::Invalid("unsupported statement")),
        };
        // Parse headers before deriving SSDP kind/target; do not synthesize
        // defaults which might conceal a missing or contradictory wire field.
        let mut packet = Self::new(protocol, kind, target)?;
        packet.headers.clear();
        for line in lines {
            let (name, value) = line
                .split_once(':')
                .ok_or(DiscoveryError::Invalid("header syntax"))?;
            packet.insert_header(name, value.trim_matches(' '))?;
        }
        if protocol == DiscoveryProtocol::Ssdp {
            if first == "NOTIFY * HTTP/1.1" {
                packet.kind = match packet.header("NTS") {
                    Some("ssdp:alive") => PacketKind::Alive,
                    Some("ssdp:byebye") => PacketKind::Offline,
                    _ => return Err(DiscoveryError::Header("NTS")),
                };
            }
            if kind == PacketKind::Search {
                let target = packet.header("ST").ok_or(DiscoveryError::Header("ST"))?;
                if target.is_empty() || !target.bytes().all(|b| b.is_ascii_graphic()) {
                    return Err(DiscoveryError::Header("ST"));
                }
                packet.target = Some(target.to_owned());
            }
        }
        Ok(packet)
    }

    pub fn encode(&self) -> Result<Vec<u8>, DiscoveryError> {
        let first = match (self.protocol, self.kind) {
            (DiscoveryProtocol::Sddp, PacketKind::Search) => {
                format!("SEARCH {} SDDP/1.0", self.target.as_deref().unwrap_or("*"))
            }
            (DiscoveryProtocol::Sddp, PacketKind::Response) => "SDDP/1.0 200 OK".into(),
            (DiscoveryProtocol::Sddp, PacketKind::Alive) => "NOTIFY ALIVE SDDP/1.0".into(),
            (DiscoveryProtocol::Sddp, PacketKind::Offline) => "NOTIFY OFFLINE SDDP/1.0".into(),
            (DiscoveryProtocol::Sddp, PacketKind::Identify) => "NOTIFY IDENTIFY SDDP/1.0".into(),
            (DiscoveryProtocol::Ssdp, PacketKind::Search) => "M-SEARCH * HTTP/1.1".into(),
            (DiscoveryProtocol::Ssdp, PacketKind::Response) => "HTTP/1.1 200 OK".into(),
            (DiscoveryProtocol::Ssdp, PacketKind::Alive | PacketKind::Offline) => {
                "NOTIFY * HTTP/1.1".into()
            }
            _ => return Err(DiscoveryError::Invalid("unsupported packet kind")),
        };
        let mut wire = first + "\r\n";
        for (name, value) in &self.headers {
            wire.push_str(name);
            wire.push_str(": ");
            wire.push_str(value);
            wire.push_str("\r\n");
        }
        wire.push_str("\r\n");
        if wire.len() > MAX_DATAGRAM_BYTES {
            return Err(DiscoveryError::TooLarge);
        }
        // Check derived kind/target consistency before a caller can send it.
        if Self::parse(wire.as_bytes())? != *self {
            return Err(DiscoveryError::Invalid("inconsistent packet headers"));
        }
        Ok(wire.into_bytes())
    }
}

/// Literal c4server notification template. The caller
/// supplies the complete USN because native device-type/hostname mapping is
/// not implemented. No device identity is fabricated.
pub fn native_ssdp_notification(
    search_type: &str,
    usn: &str,
    kind: PacketKind,
    identify: bool,
) -> Result<Vec<u8>, DiscoveryError> {
    for value in [search_type, usn] {
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(DiscoveryError::Invalid("invalid SSDP identity"));
        }
    }
    let subtype = match kind {
        PacketKind::Alive => "alive",
        PacketKind::Offline if !identify => "byebye",
        _ => return Err(DiscoveryError::Invalid("invalid native notification")),
    };
    let mut wire = format!(
        "NOTIFY * HTTP/1.1\r\nNTS: ssdp:{subtype}\r\nST: {search_type}\r\nUSN: {usn}\r\nExt:\r\nCache-Control: no-cache=\"Ext\", max-age = 5000\r\n"
    );
    if kind == PacketKind::Alive {
        wire.push_str(if identify {
            "X-SDDPIDENTIFY: TRUE\r\n"
        } else {
            "X-SDDPIDENTIFY: false\r\n"
        });
    }
    // The alive template ends in one CRLF after its identify header;
    // the byebye template contains an additional empty line. Do not silently
    // normalize these source literals to the generic serializer's convention.
    if kind == PacketKind::Offline {
        wire.push_str("\r\n");
    }
    DiscoveryPacket::parse(wire.as_bytes())?;
    Ok(wire.into_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiscoveryKey {
    pub protocol: DiscoveryProtocol,
    pub identity: String,
    pub device_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub key: DiscoveryKey,
    /// The actual datagram source; advertised From/Location fields are untrusted.
    pub source: SocketAddr,
    pub headers: BTreeMap<String, String>,
    pub expires_at_ms: u64,
    pub hidden: bool,
    pub identifying: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheUpdate {
    Added,
    Refreshed,
    Removed,
    Ignored,
}

/// Bounded, caller-clocked discovery cache. Milliseconds are monotonic, not
/// wall-clock time; clock reversal fails without extending stale entries.
#[derive(Debug)]
pub struct DiscoveryCache {
    devices: BTreeMap<DiscoveryKey, DiscoveredDevice>,
    max_devices: usize,
    max_age_ms: u64,
    last_now_ms: u64,
}

impl DiscoveryCache {
    pub fn new(max_devices: usize, max_age: Duration) -> Result<Self, DiscoveryError> {
        if max_devices == 0 || max_devices > 65_536 || max_age.is_zero() {
            return Err(DiscoveryError::Invalid("invalid cache limits"));
        }
        let max_age_ms = u64::try_from(max_age.as_millis())
            .map_err(|_| DiscoveryError::Invalid("invalid cache age"))?;
        if max_age_ms == 0 {
            return Err(DiscoveryError::Invalid("invalid cache age"));
        }
        Ok(Self {
            devices: BTreeMap::new(),
            max_devices,
            max_age_ms,
            last_now_ms: 0,
        })
    }

    pub fn devices(&self) -> &BTreeMap<DiscoveryKey, DiscoveredDevice> {
        &self.devices
    }

    pub fn set_hidden(&mut self, key: &DiscoveryKey, hidden: bool) -> bool {
        let Some(device) = self.devices.get_mut(key) else {
            return false;
        };
        device.hidden = hidden;
        true
    }

    pub fn expire(&mut self, now_ms: u64) -> Result<usize, DiscoveryError> {
        if now_ms < self.last_now_ms {
            return Err(DiscoveryError::ClockReversed);
        }
        self.last_now_ms = now_ms;
        let before = self.devices.len();
        self.devices
            .retain(|_, device| device.expires_at_ms > now_ms);
        Ok(before - self.devices.len())
    }

    pub fn observe(
        &mut self,
        packet: &DiscoveryPacket,
        source: SocketAddr,
        now_ms: u64,
    ) -> Result<CacheUpdate, DiscoveryError> {
        if now_ms < self.last_now_ms {
            return Err(DiscoveryError::ClockReversed);
        }
        if packet.kind == PacketKind::Search {
            self.expire(now_ms)?;
            return Ok(CacheUpdate::Ignored);
        }
        let required = |name: &'static str| {
            packet
                .text_header(name)
                .filter(|v| !v.is_empty() && !v.chars().any(char::is_control))
                .ok_or(DiscoveryError::Header(name))
        };
        let key = match packet.protocol {
            DiscoveryProtocol::Sddp => DiscoveryKey {
                protocol: packet.protocol,
                identity: required("host")?,
                device_type: required("type")?,
            },
            DiscoveryProtocol::Ssdp => DiscoveryKey {
                protocol: packet.protocol,
                identity: required("usn")?,
                device_type: if packet.header("nt").is_some() {
                    required("nt")?
                } else {
                    required("st")?
                },
            },
        };
        let age_ms = if packet.kind == PacketKind::Offline {
            0
        } else {
            let seconds = match packet.protocol {
                DiscoveryProtocol::Sddp => packet
                    .header("max-age")
                    .and_then(|v| parse_seconds(v).ok())
                    .ok_or(DiscoveryError::Header("max-age"))?,
                DiscoveryProtocol::Ssdp => {
                    let cache = packet
                        .header("cache-control")
                        .ok_or(DiscoveryError::Header("cache-control"))?;
                    let mut age = None;
                    for part in cache.split(',') {
                        if let Some((name, value)) = part.split_once('=')
                            && name.trim().eq_ignore_ascii_case("max-age")
                        {
                            if age.is_some() {
                                return Err(DiscoveryError::Header("cache-control"));
                            }
                            age = Some(
                                parse_seconds(value.trim())
                                    .map_err(|_| DiscoveryError::Header("cache-control"))?,
                            );
                        }
                    }
                    age.ok_or(DiscoveryError::Header("cache-control"))?
                }
            };
            seconds.saturating_mul(1000).min(self.max_age_ms)
        };
        let expires_at_ms = now_ms
            .checked_add(age_ms)
            .ok_or(DiscoveryError::Invalid("discovery clock overflow"))?;
        self.expire(now_ms)?;
        if age_ms == 0 {
            return Ok(if self.devices.remove(&key).is_some() {
                CacheUpdate::Removed
            } else {
                CacheUpdate::Ignored
            });
        }
        let existing = self.devices.get(&key);
        if existing.is_none() && self.devices.len() >= self.max_devices {
            return Err(DiscoveryError::Capacity);
        }
        let hidden = existing.is_some_and(|v| v.hidden);
        let update = if existing.is_some() {
            CacheUpdate::Refreshed
        } else {
            CacheUpdate::Added
        };
        let identifying = packet.kind == PacketKind::Identify
            || packet
                .header("x-sddpidentify")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        self.devices.insert(
            key.clone(),
            DiscoveredDevice {
                key,
                source,
                headers: packet.headers.clone(),
                expires_at_ms,
                hidden,
                identifying,
            },
        );
        Ok(update)
    }
}

fn parse_seconds(value: &str) -> Result<u64, ()> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    value.parse().map_err(|_| ())
}

/// One bounded datagram operation at a time. Binding does not join multicast,
/// send a search, create background threads or enumerate network interfaces.
#[derive(Debug)]
pub struct DiscoveryEndpoint {
    socket: UdpSocket,
}

impl DiscoveryEndpoint {
    pub fn bind(address: SocketAddr, timeout: Duration) -> Result<Self, DiscoveryError> {
        if timeout.is_zero() || timeout > Duration::from_secs(60) {
            return Err(DiscoveryError::Invalid("timeout must be in (0,60s]"));
        }
        let socket = UdpSocket::bind(address)?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        if address.is_ipv4() {
            socket.set_multicast_ttl_v4(1)?;
        }
        Ok(Self { socket })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, DiscoveryError> {
        Ok(self.socket.local_addr()?)
    }

    pub fn join_multicast_v4(
        &self,
        group: Ipv4Addr,
        interface: Ipv4Addr,
    ) -> Result<(), DiscoveryError> {
        if !group.is_multicast() {
            return Err(DiscoveryError::Invalid("not a multicast group"));
        }
        Ok(self.socket.join_multicast_v4(&group, &interface)?)
    }

    pub fn leave_multicast_v4(
        &self,
        group: Ipv4Addr,
        interface: Ipv4Addr,
    ) -> Result<(), DiscoveryError> {
        Ok(self.socket.leave_multicast_v4(&group, &interface)?)
    }

    pub fn send(
        &self,
        packet: &DiscoveryPacket,
        destination: SocketAddr,
    ) -> Result<(), DiscoveryError> {
        self.send_raw(&packet.encode()?, destination)
    }

    /// Supports the case-sensitive native notification layout while
    /// validating framing before transmission.
    pub fn send_raw(&self, wire: &[u8], destination: SocketAddr) -> Result<(), DiscoveryError> {
        DiscoveryPacket::parse(wire)?;
        if self.socket.send_to(wire, destination)? != wire.len() {
            return Err(
                io::Error::new(io::ErrorKind::WriteZero, "partial discovery datagram").into(),
            );
        }
        Ok(())
    }

    /// Returns None on timeout. Oversized datagrams fail instead of being
    /// parsed as valid truncated advertisements.
    pub fn receive(&self) -> Result<Option<(DiscoveryPacket, SocketAddr)>, DiscoveryError> {
        let mut bytes = vec![0; MAX_DATAGRAM_BYTES + 1];
        match self.socket.recv_from(&mut bytes) {
            Ok((count, source)) => Ok(Some((DiscoveryPacket::parse(&bytes[..count])?, source))),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// Build one active discovery query. For SDDP the Host header is the actual
/// client address; SSDP uses the chosen destination and a bounded MX value.
pub fn search_packet(
    protocol: DiscoveryProtocol,
    target: &str,
    local_address: SocketAddr,
    destination: SocketAddr,
) -> Result<DiscoveryPacket, DiscoveryError> {
    let mut packet = DiscoveryPacket::new(protocol, PacketKind::Search, Some(target))?;
    match protocol {
        DiscoveryProtocol::Sddp => {
            if local_address.ip().is_unspecified() {
                return Err(DiscoveryError::Invalid(
                    "SDDP search needs a unicast local address",
                ));
            }
            packet.insert_text_header("Host", &local_address.to_string())?;
        }
        DiscoveryProtocol::Ssdp => {
            packet.insert_header("HOST", &destination.to_string())?;
            packet.insert_header("MAN", "\"ssdp:discover\"")?;
            packet.insert_header("MX", "1")?;
        }
    }
    Ok(packet)
}

/// Active discovery with an expiring cache. Callers choose every search target,
/// destination and poll time; constructing the client sends nothing.
pub struct DiscoveryClient {
    endpoint: DiscoveryEndpoint,
    cache: DiscoveryCache,
}

impl DiscoveryClient {
    pub fn new(endpoint: DiscoveryEndpoint, cache: DiscoveryCache) -> Self {
        Self { endpoint, cache }
    }

    pub fn cache(&self) -> &DiscoveryCache {
        &self.cache
    }
    pub fn cache_mut(&mut self) -> &mut DiscoveryCache {
        &mut self.cache
    }
    pub fn local_addr(&self) -> Result<SocketAddr, DiscoveryError> {
        self.endpoint.local_addr()
    }

    pub fn search(
        &self,
        protocol: DiscoveryProtocol,
        target: &str,
        destination: SocketAddr,
    ) -> Result<(), DiscoveryError> {
        let packet = search_packet(protocol, target, self.endpoint.local_addr()?, destination)?;
        self.endpoint.send(&packet, destination)
    }

    /// A malformed advertisement returns an error and cannot change the cache.
    /// An idle poll still expires entries. Use the same monotonic clock domain
    /// as other cache operations.
    pub fn poll(&mut self, now_ms: u64) -> Result<Option<CacheUpdate>, DiscoveryError> {
        if now_ms < self.cache.last_now_ms {
            return Err(DiscoveryError::ClockReversed);
        }
        match self.endpoint.receive()? {
            Some((packet, source)) => Ok(Some(self.cache.observe(&packet, source, now_ms)?)),
            None => {
                self.cache.expire(now_ms)?;
                Ok(None)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct SddpIdentity {
    pub host: String,
    pub device_type: String,
    pub max_age_seconds: u32,
    /// Text headers such as Manufacturer, Model, Driver, Primary-Proxy and
    /// Proxies. Values are quoted during serialization; reserved fields cannot
    /// be overridden, including through case variants.
    pub attributes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponderOutcome {
    Idle,
    Ignored,
    Responded,
}

/// SDDP search responder with explicit announcement lifecycle. Matches '*' or
/// an exact Type value; other native search-pattern grammar remains unsupported.
/// Periodic reannouncement is deliberately driven by the caller's scheduler.
pub struct SddpResponder {
    endpoint: DiscoveryEndpoint,
    identity: SddpIdentity,
    notification_destination: SocketAddr,
}

impl SddpResponder {
    pub fn new(
        endpoint: DiscoveryEndpoint,
        identity: SddpIdentity,
        notification_destination: SocketAddr,
    ) -> Result<Self, DiscoveryError> {
        if identity.host.is_empty()
            || identity.device_type.is_empty()
            || identity.max_age_seconds == 0
            || identity.max_age_seconds > 604_800
        {
            return Err(DiscoveryError::Invalid("invalid SDDP identity/age"));
        }
        let local = endpoint.local_addr()?;
        if local.ip().is_unspecified() || local.ip().is_multicast() {
            return Err(DiscoveryError::Invalid(
                "SDDP responder requires a unicast bind address",
            ));
        }
        let responder = Self {
            endpoint,
            identity,
            notification_destination,
        };
        // Validate complete field sizes and collisions before any operation.
        responder.packet(PacketKind::Alive)?.encode()?;
        Ok(responder)
    }

    pub fn local_addr(&self) -> Result<SocketAddr, DiscoveryError> {
        self.endpoint.local_addr()
    }

    pub fn packet(&self, kind: PacketKind) -> Result<DiscoveryPacket, DiscoveryError> {
        if kind == PacketKind::Search {
            return Err(DiscoveryError::Invalid("identity cannot be a search"));
        }
        let mut packet = DiscoveryPacket::new(DiscoveryProtocol::Sddp, kind, None)?;
        packet.insert_text_header("From", &self.endpoint.local_addr()?.to_string())?;
        packet.insert_text_header("Host", &self.identity.host)?;
        packet.insert_text_header("Type", &self.identity.device_type)?;
        packet.insert_header("Max-Age", &self.identity.max_age_seconds.to_string())?;
        for (name, value) in &self.identity.attributes {
            packet.insert_text_header(name, value)?;
        }
        Ok(packet)
    }

    pub fn announce(&self) -> Result<(), DiscoveryError> {
        self.notify(PacketKind::Alive)
    }
    pub fn identify(&self) -> Result<(), DiscoveryError> {
        self.notify(PacketKind::Identify)
    }
    pub fn offline(&self) -> Result<(), DiscoveryError> {
        self.notify(PacketKind::Offline)
    }

    fn notify(&self, kind: PacketKind) -> Result<(), DiscoveryError> {
        self.endpoint
            .send(&self.packet(kind)?, self.notification_destination)
    }

    pub fn poll(&self) -> Result<ResponderOutcome, DiscoveryError> {
        let Some((packet, source)) = self.endpoint.receive()? else {
            return Ok(ResponderOutcome::Idle);
        };
        if packet.protocol() != DiscoveryProtocol::Sddp
            || packet.kind() != PacketKind::Search
            || !packet
                .target()
                .is_some_and(|target| target == "*" || target == self.identity.device_type)
        {
            return Ok(ResponderOutcome::Ignored);
        }
        // Replies go to the datagram source, never the untrusted Host header.
        self.endpoint
            .send(&self.packet(PacketKind::Response)?, source)?;
        Ok(ResponderOutcome::Responded)
    }
}
