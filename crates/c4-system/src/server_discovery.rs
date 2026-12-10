//! c4server SSDP lifecycle, separate from Director's advertisement profile.
//!
//! Searches match ssdp:all, c4:* or the configured search type. Replies go
//! to the source endpoint and use native_ssdp_notification.
//!
//! Requests require parsed M-SEARCH/ST headers, exact MAN, bounded UTF-8 CRLF
//! headers and no duplicate names. The owner selects an announcement interval
//! (default 300 seconds) and supplies identity strings. Startup bursts,
//! interface-change restarts and sddpd process signaling are not implemented.

use crate::discovery::{
    DiscoveryError, DiscoveryPacket, DiscoveryProtocol, PacketKind, SSDP_MULTICAST,
    native_ssdp_notification,
};
use serde::Deserialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    time::{Duration, Instant},
};

const MAX_REQUEST_BYTES: usize = 8192;
const MAX_PACKETS_PER_POLL: usize = 32;
const MAX_REPLIES_PER_SECOND: usize = 64;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerDiscoveryConfig {
    /// Local IPv4 interface used for multicast membership and outgoing packets.
    pub interface: Ipv4Addr,
    #[serde(default = "default_listen")]
    pub listen: SocketAddrV4,
    /// Multicast by default; an explicit unicast destination permits isolated tests.
    #[serde(default = "default_destination")]
    pub notification_destination: SocketAddrV4,
    pub search_type: String,
    /// Complete advertised identity. Board/hostname identity selection is explicit.
    pub usn: String,
    #[serde(default = "default_interval")]
    pub announce_interval_seconds: u64,
}

fn default_listen() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 1900)
}
fn default_destination() -> SocketAddrV4 {
    SSDP_MULTICAST
}
fn default_interval() -> u64 {
    300
}

fn unicast(address: Ipv4Addr) -> bool {
    !address.is_unspecified()
        && !address.is_multicast()
        && !address.is_broadcast()
        && address.octets()[0] != 0
}

impl ServerDiscoveryConfig {
    /// Pure validation; does not open sockets or announce a controller.
    pub fn validate(&self) -> Result<(), DiscoveryError> {
        if !unicast(self.interface) {
            return Err(DiscoveryError::Invalid(
                "c4server discovery requires a local unicast IPv4 interface",
            ));
        }
        if !self.listen.ip().is_unspecified() && self.listen.ip() != &self.interface {
            return Err(DiscoveryError::Invalid(
                "c4server discovery listen address must be wildcard or the selected interface",
            ));
        }
        let destination = *self.notification_destination.ip();
        if self.notification_destination.port() == 0
            || (!destination.is_multicast() && !unicast(destination))
        {
            return Err(DiscoveryError::Invalid(
                "invalid c4server discovery notification destination",
            ));
        }
        if !(1..=3600).contains(&self.announce_interval_seconds) {
            return Err(DiscoveryError::Invalid(
                "c4server discovery interval must be 1..3600 seconds",
            ));
        }
        let value = &self.search_type;
        if value.is_empty()
            || value.len() > 256
            || !value.bytes().all(|b| b.is_ascii_graphic())
            || value.contains('*')
        {
            return Err(DiscoveryError::Invalid(
                "invalid c4server discovery search identity",
            ));
        }
        if self.usn.is_empty() || self.usn.len() > 768 || self.usn.chars().any(char::is_control) {
            return Err(DiscoveryError::Invalid("invalid c4server discovery USN"));
        }
        Ok(())
    }

    fn notification(&self, kind: PacketKind, identify: bool) -> Result<Vec<u8>, DiscoveryError> {
        native_ssdp_notification(&self.search_type, &self.usn, kind, identify)
    }

    fn matches(&self, packet: &DiscoveryPacket) -> bool {
        packet.protocol() == DiscoveryProtocol::Ssdp
            && packet.kind() == PacketKind::Search
            && packet
                .header("MAN")
                .is_some_and(|man| man == "\"ssdp:discover\"")
            && packet.target().is_some_and(|target| {
                target == "ssdp:all" || target == self.search_type || target == "c4:*"
            })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryPoll {
    pub packets_received: usize,
    pub responses_sent: usize,
    pub malformed_packets: usize,
    pub ignored_packets: usize,
    pub rate_limited_packets: usize,
    pub announced: bool,
}

/// One explicitly selected interface. Polling is nonblocking, packet-bounded
/// and rate-limited; no network receive can delay the owner's service loop.
pub struct ServerDiscovery {
    socket: UdpSocket,
    config: ServerDiscoveryConfig,
    alive: Vec<u8>,
    offline: Vec<u8>,
    identify: Vec<u8>,
    last_announcement: Option<Instant>,
    reply_window: Instant,
    window_replies: usize,
    closed: bool,
}

impl ServerDiscovery {
    /// Bind and join the explicit group without sending. The owner should call
    /// announce only after its TCP/TLS listeners have bound successfully.
    pub fn bind(config: ServerDiscoveryConfig) -> Result<Self, DiscoveryError> {
        config.validate()?;
        let alive = config.notification(PacketKind::Alive, false)?;
        let offline = config.notification(PacketKind::Offline, false)?;
        let identify = config.notification(PacketKind::Alive, true)?;
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_multicast_if_v4(&config.interface)?;
        socket.set_multicast_ttl_v4(1)?;
        // macOS's small UDP default can drop a legal 8 KiB request together
        // with adjacent search packets before the next service-loop poll.
        socket.set_recv_buffer_size(128 * 1024)?;
        socket.set_nonblocking(true)?;
        socket.bind(&SocketAddr::V4(config.listen).into())?;
        if config.notification_destination.ip().is_multicast() {
            socket.join_multicast_v4(config.notification_destination.ip(), &config.interface)?;
        }
        Ok(Self {
            socket: socket.into(),
            alive,
            offline,
            identify,
            config,
            last_announcement: None,
            reply_window: Instant::now(),
            window_replies: 0,
            closed: false,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, DiscoveryError> {
        Ok(self.socket.local_addr()?)
    }

    pub fn announce(&mut self) -> Result<(), DiscoveryError> {
        if self.closed {
            return Err(DiscoveryError::Invalid("c4server discovery has shut down"));
        }
        self.socket
            .send_to(&self.alive, self.config.notification_destination)?;
        self.last_announcement = Some(Instant::now());
        Ok(())
    }

    /// Send the native alive template with X-SDDPIDENTIFY: TRUE. The native
    /// separate sddpd process notification belongs to the application's adapter.
    pub fn identify(&self) -> Result<(), DiscoveryError> {
        if self.closed || self.last_announcement.is_none() {
            return Err(DiscoveryError::Invalid("c4server discovery is not running"));
        }
        self.socket
            .send_to(&self.identify, self.config.notification_destination)?;
        Ok(())
    }

    pub fn poll(&mut self) -> Result<DiscoveryPoll, DiscoveryError> {
        self.poll_at(Instant::now())
    }

    fn poll_at(&mut self, now: Instant) -> Result<DiscoveryPoll, DiscoveryError> {
        let mut report = DiscoveryPoll::default();
        if self.closed || self.last_announcement.is_none() {
            return Ok(report);
        }
        if now.duration_since(self.reply_window) >= Duration::from_secs(1) {
            self.reply_window = now;
            self.window_replies = 0;
        }
        if now.duration_since(self.last_announcement.expect("started"))
            >= Duration::from_secs(self.config.announce_interval_seconds)
        {
            self.socket
                .send_to(&self.alive, self.config.notification_destination)?;
            self.last_announcement = Some(now);
            report.announced = true;
        }
        // An extra byte detects truncated over-limit datagrams before parsing.
        let mut bytes = [0_u8; MAX_REQUEST_BYTES + 1];
        for _ in 0..MAX_PACKETS_PER_POLL {
            let (size, source) = match self.socket.recv_from(&mut bytes) {
                Ok(value) => value,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            report.packets_received += 1;
            let SocketAddr::V4(source) = source else {
                report.ignored_packets += 1;
                continue;
            };
            if !unicast(*source.ip()) || source.port() == 0 {
                report.ignored_packets += 1;
                continue;
            }
            let packet = if size <= MAX_REQUEST_BYTES {
                DiscoveryPacket::parse(&bytes[..size])
            } else {
                Err(DiscoveryError::TooLarge)
            };
            let packet = match packet {
                Ok(packet) => packet,
                Err(_) => {
                    report.malformed_packets += 1;
                    continue;
                }
            };
            // The classifier rejects packets containing this literal.
            if bytes[..size]
                .windows(b"ssdp:alive".len())
                .any(|w| w == b"ssdp:alive")
                || !self.config.matches(&packet)
            {
                report.ignored_packets += 1;
                continue;
            }
            if self.window_replies >= MAX_REPLIES_PER_SECOND {
                report.rate_limited_packets += 1;
                continue;
            }
            // The datagram source owns the reply destination. HOST never
            // redirects traffic to an address supplied inside the packet.
            self.socket.send_to(&self.alive, source)?;
            self.window_replies += 1;
            report.responses_sent += 1;
        }
        Ok(report)
    }

    /// Idempotent: one best-effort withdrawal, with its error returned to the
    /// owner. Shutdown disables future announcements/replies even on send error.
    pub fn shutdown(&mut self) -> Result<(), DiscoveryError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        if self.last_announcement.take().is_some() {
            self.socket
                .send_to(&self.offline, self.config.notification_destination)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver() -> UdpSocket {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        socket
    }

    fn config(destination: SocketAddr) -> ServerDiscoveryConfig {
        ServerDiscoveryConfig {
            interface: Ipv4Addr::LOCALHOST,
            listen: "127.0.0.1:0".parse().unwrap(),
            notification_destination: match destination {
                SocketAddr::V4(v) => v,
                _ => unreachable!(),
            },
            search_type: "c4:controller".into(),
            usn: "controller-test".into(),
            announce_interval_seconds: 300,
        }
    }

    fn search(target: &str, man: &str) -> Vec<u8> {
        format!("M-SEARCH * HTTP/1.1\r\nHOST: 192.0.2.5:1900\r\nST: {target}\r\nMAN: {man}\r\nMX: 1\r\n\r\n").into_bytes()
    }

    fn receive(socket: &UdpSocket) -> Vec<u8> {
        let mut bytes = [0; 8192];
        let size = socket.recv(&mut bytes).unwrap();
        bytes[..size].to_vec()
    }

    fn poll_until(server: &mut ServerDiscovery, count: usize, now: Instant) -> DiscoveryPoll {
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut total = DiscoveryPoll::default();
        while total.packets_received < count {
            let report = server.poll_at(now).unwrap();
            assert!(report.packets_received <= MAX_PACKETS_PER_POLL);
            total.packets_received += report.packets_received;
            total.responses_sent += report.responses_sent;
            total.malformed_packets += report.malformed_packets;
            total.ignored_packets += report.ignored_packets;
            total.rate_limited_packets += report.rate_limited_packets;
            total.announced |= report.announced;
            assert!(
                Instant::now() < deadline,
                "loopback packets did not arrive: {total:?}"
            );
            if total.packets_received < count {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        total
    }

    #[test]
    fn validates_before_io_and_matches_only_supported_searches() {
        let config: ServerDiscoveryConfig = serde_json::from_str(
            r#"{"interface":"127.0.0.1","search_type":"c4:controller","usn":"test"}"#,
        )
        .unwrap();
        config.validate().unwrap();
        assert_eq!(config.listen, "0.0.0.0:1900".parse().unwrap());
        assert_eq!(config.notification_destination, SSDP_MULTICAST);
        assert_eq!(config.announce_interval_seconds, 300);
        for target in ["ssdp:all", "c4:*", "c4:controller"] {
            assert!(
                config.matches(
                    &DiscoveryPacket::parse(&search(target, "\"ssdp:discover\"")).unwrap()
                )
            );
        }
        for target in ["*", "C4:controller", "c4:controller*", "ssdp:all-suffix"] {
            assert!(
                !config.matches(
                    &DiscoveryPacket::parse(&search(target, "\"ssdp:discover\"")).unwrap()
                )
            );
        }
        assert!(
            !config.matches(&DiscoveryPacket::parse(&search("ssdp:all", "ssdp:discover")).unwrap())
        );
        for bad in ["", "bad\r\nST: injected", "*"] {
            let mut bad_config = config.clone();
            bad_config.search_type = bad.into();
            assert!(bad_config.validate().is_err());
        }
        for interval in [0, 3601] {
            let mut bad_config = config.clone();
            bad_config.announce_interval_seconds = interval;
            assert!(bad_config.validate().is_err());
        }
        let mut bad_config = config.clone();
        bad_config.interface = Ipv4Addr::UNSPECIFIED;
        assert!(bad_config.validate().is_err());
        assert!(serde_json::from_str::<ServerDiscoveryConfig>(r#"{"interface":"127.0.0.1","search_type":"c4:controller","usn":"test","extra":true}"#).is_err());
    }

    #[test]
    fn sends_native_lifecycle_and_source_address_search_reply() {
        let notifications = receiver();
        let searcher = receiver();
        let mut server =
            ServerDiscovery::bind(config(notifications.local_addr().unwrap())).unwrap();
        assert!(server.identify().is_err());
        assert_eq!(server.poll().unwrap().packets_received, 0);
        server.announce().unwrap();
        let alive = b"NOTIFY * HTTP/1.1\r\nNTS: ssdp:alive\r\nST: c4:controller\r\nUSN: controller-test\r\nExt:\r\nCache-Control: no-cache=\"Ext\", max-age = 5000\r\nX-SDDPIDENTIFY: false\r\n";
        assert_eq!(receive(&notifications), alive);
        searcher
            .send_to(
                &search("c4:*", "\"ssdp:discover\""),
                server.local_addr().unwrap(),
            )
            .unwrap();
        let report = poll_until(&mut server, 1, Instant::now());
        assert_eq!(report.responses_sent, 1);
        assert_eq!(receive(&searcher), alive);
        server.identify().unwrap();
        assert_eq!(
            receive(&notifications),
            String::from_utf8(alive.to_vec())
                .unwrap()
                .replace("false", "TRUE")
                .as_bytes()
        );
        let later = server.last_announcement.unwrap() + Duration::from_secs(300);
        assert!(server.poll_at(later).unwrap().announced);
        assert_eq!(receive(&notifications), alive);
        server.shutdown().unwrap();
        assert_eq!(receive(&notifications), b"NOTIFY * HTTP/1.1\r\nNTS: ssdp:byebye\r\nST: c4:controller\r\nUSN: controller-test\r\nExt:\r\nCache-Control: no-cache=\"Ext\", max-age = 5000\r\n\r\n");
        server.shutdown().unwrap();
        assert!(server.announce().is_err());
        assert!(server.identify().is_err());
        assert_eq!(server.poll().unwrap(), DiscoveryPoll::default());
    }

    #[test]
    fn rejects_malformed_and_alive_requests_and_bounds_replies() {
        let notifications = receiver();
        let searcher = receiver();
        let mut server =
            ServerDiscovery::bind(config(notifications.local_addr().unwrap())).unwrap();
        server.announce().unwrap();
        receive(&notifications);
        let addr = server.local_addr().unwrap();
        searcher.send_to(b"garbage\r\n", addr).unwrap();
        searcher
            .send_to(&[b'x'; MAX_REQUEST_BYTES + 1], addr)
            .unwrap();
        let mut alive = search("ssdp:all", "\"ssdp:discover\"");
        alive.truncate(alive.len() - 2);
        alive.extend_from_slice(b"X-Note: ssdp:alive\r\n\r\n");
        searcher.send_to(&alive, addr).unwrap();
        let report = poll_until(&mut server, 3, Instant::now());
        assert_eq!(report.malformed_packets, 2);
        assert_eq!(report.ignored_packets, 1);
        let now = Instant::now();
        for _ in 0..MAX_REPLIES_PER_SECOND {
            searcher
                .send_to(&search("ssdp:all", "\"ssdp:discover\""), addr)
                .unwrap();
            assert_eq!(poll_until(&mut server, 1, now).responses_sent, 1);
            receive(&searcher);
        }
        searcher
            .send_to(&search("ssdp:all", "\"ssdp:discover\""), addr)
            .unwrap();
        assert_eq!(poll_until(&mut server, 1, now).rate_limited_packets, 1);
        searcher
            .send_to(&search("ssdp:all", "\"ssdp:discover\""), addr)
            .unwrap();
        assert_eq!(
            poll_until(&mut server, 1, now + Duration::from_secs(1)).responses_sent,
            1
        );
        receive(&searcher);
        for _ in 0..MAX_PACKETS_PER_POLL + 1 {
            searcher.send_to(b"bad\r\n", addr).unwrap();
        }
        assert_eq!(
            poll_until(
                &mut server,
                MAX_PACKETS_PER_POLL + 1,
                now + Duration::from_secs(1)
            )
            .packets_received,
            MAX_PACKETS_PER_POLL + 1
        );
        server.shutdown().unwrap();
    }
}
