//! Opt-in Director SSDP announcements and search replies for the 3.3.3 profile.

use crate::discovery::{
    DiscoveryError, DiscoveryPacket, DiscoveryProtocol, PacketKind, SSDP_MULTICAST,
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
pub struct DirectorDiscoveryConfig {
    /// Local IPv4 interface used for multicast membership and outgoing packets.
    pub interface: Ipv4Addr,
    #[serde(default = "default_listen")]
    pub listen: SocketAddrV4,
    /// Multicast by default; an explicit unicast destination permits isolated tests.
    #[serde(default = "default_destination")]
    pub notification_destination: SocketAddrV4,
    #[serde(default = "default_search_type")]
    pub search_type: String,
    #[serde(default = "default_search_type")]
    pub search_prefix: String,
    /// Complete advertised identity, beginning with `search_type` and a colon.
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
fn default_search_type() -> String {
    "c4:director".into()
}
fn default_interval() -> u64 {
    60
}

fn unicast(address: Ipv4Addr) -> bool {
    !address.is_unspecified()
        && !address.is_multicast()
        && !address.is_broadcast()
        && address.octets()[0] != 0
}

impl DirectorDiscoveryConfig {
    /// Pure validation; does not open sockets or announce a controller.
    pub fn validate(&self) -> Result<(), DiscoveryError> {
        if !unicast(self.interface) {
            return Err(DiscoveryError::Invalid(
                "Director discovery requires a local unicast IPv4 interface",
            ));
        }
        if !self.listen.ip().is_unspecified() && self.listen.ip() != &self.interface {
            return Err(DiscoveryError::Invalid(
                "Director discovery listen address must be wildcard or the selected interface",
            ));
        }
        let destination = *self.notification_destination.ip();
        if self.notification_destination.port() == 0
            || (!destination.is_multicast() && !unicast(destination))
        {
            return Err(DiscoveryError::Invalid(
                "invalid Director discovery notification destination",
            ));
        }
        if !(1..=3600).contains(&self.announce_interval_seconds) {
            return Err(DiscoveryError::Invalid(
                "Director discovery interval must be 1..3600 seconds",
            ));
        }
        for value in [&self.search_type, &self.search_prefix] {
            if value.is_empty()
                || value.len() > 256
                || !value.bytes().all(|b| b.is_ascii_graphic())
                || value.contains('*')
            {
                return Err(DiscoveryError::Invalid(
                    "invalid Director discovery search identity",
                ));
            }
        }
        if self.usn.len() > 768
            || self.usn.chars().any(char::is_control)
            || !self
                .usn
                .strip_prefix(&self.search_type)
                .is_some_and(|tail| tail.starts_with(':') && tail.len() > 1)
        {
            return Err(DiscoveryError::Invalid(
                "Director discovery USN must contain the search type and a nonempty identity",
            ));
        }
        Ok(())
    }

    fn notification(&self, alive: bool) -> Vec<u8> {
        // The native header names/values are preserved. Complete native header
        // ordering and malformed-input equivalence are not claimed.
        format!(
            "NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nNTS: ssdp:{}\r\nST: {}\r\nUSN: {}\r\nCACHE-CONTROL: max-age = 5000, no-cache=\"Ext\"\r\n\r\n",
            if alive { "alive" } else { "byebye" }, self.search_type, self.usn
        ).into_bytes()
    }

    fn matches(&self, packet: &DiscoveryPacket) -> bool {
        packet.protocol() == DiscoveryProtocol::Ssdp
            && packet.kind() == PacketKind::Search
            && packet
                .header("MAN")
                .is_some_and(|man| man.contains("ssdp:discover"))
            && packet.target().is_some_and(|target| {
                target == "ssdp:all"
                    || target == self.search_type
                    || target.strip_suffix('*') == Some(self.search_prefix.as_str())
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
/// and rate-limited; no network receive can delay Director's main service loop.
pub struct DirectorDiscovery {
    socket: UdpSocket,
    config: DirectorDiscoveryConfig,
    alive: Vec<u8>,
    offline: Vec<u8>,
    last_announcement: Option<Instant>,
    reply_window: Instant,
    window_replies: usize,
    closed: bool,
}

impl DirectorDiscovery {
    /// Bind and join the explicit group without sending. The owner should call
    /// announce only after its TCP/TLS listeners have bound successfully.
    pub fn bind(config: DirectorDiscoveryConfig) -> Result<Self, DiscoveryError> {
        config.validate()?;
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
            alive: config.notification(true),
            offline: config.notification(false),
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
            return Err(DiscoveryError::Invalid("Director discovery has shut down"));
        }
        self.socket
            .send_to(&self.alive, self.config.notification_destination)?;
        self.last_announcement = Some(Instant::now());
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
            if !self.config.matches(&packet) {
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

    fn config(destination: SocketAddrV4) -> DirectorDiscoveryConfig {
        DirectorDiscoveryConfig {
            interface: Ipv4Addr::LOCALHOST,
            listen: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            notification_destination: destination,
            search_type: "c4:director".into(),
            search_prefix: "c4:director".into(),
            usn: "c4:director:Test Director".into(),
            announce_interval_seconds: 60,
        }
    }

    fn search(target: &str, man: &str) -> Vec<u8> {
        format!("M-SEARCH * HTTP/1.1\r\nHOST: 192.0.2.1:1900\r\nST: {target}\r\nMAN: {man}\r\nMX: 1\r\n\r\n").into_bytes()
    }

    #[test]
    fn matches_native_search_targets_and_man_without_expanding_wildcards() {
        let mut config = config("127.0.0.1:1900".parse().unwrap());
        config.search_type = "c4:director:3.3.3".into();
        for target in ["ssdp:all", "c4:director:3.3.3", "c4:director*"] {
            assert!(
                config.matches(
                    &DiscoveryPacket::parse(&search(target, "\"ssdp:discover\"")).unwrap()
                )
            );
        }
        for target in ["*", "c4:*", "c4:director", "C4:director:3.3.3", "ssdp:all*"] {
            assert!(
                !config.matches(
                    &DiscoveryPacket::parse(&search(target, "\"ssdp:discover\"")).unwrap()
                )
            );
        }
        assert!(!config.matches(&DiscoveryPacket::parse(&search("ssdp:all", "other")).unwrap()));
        assert!(!config.matches(&DiscoveryPacket::parse(&config.notification(true)).unwrap()));
    }

    #[test]
    fn configuration_admits_explicit_identity_and_rejects_injection_before_io() {
        let minimal: DirectorDiscoveryConfig =
            serde_json::from_str(r#"{"interface":"127.0.0.1","usn":"c4:director:synthetic"}"#)
                .unwrap();
        minimal.validate().unwrap();
        assert_eq!(minimal.listen, "0.0.0.0:1900".parse().unwrap());
        assert_eq!(minimal.notification_destination, SSDP_MULTICAST);
        for interface in ["0.0.0.0", "239.255.255.250", "255.255.255.255"] {
            let mut bad = minimal.clone();
            bad.interface = interface.parse().unwrap();
            assert!(bad.validate().is_err());
        }
        for usn in [
            "other:identity",
            "c4:director:",
            "c4:director:x\r\nHeader: bad",
        ] {
            let mut bad = minimal.clone();
            bad.usn = usn.into();
            assert!(bad.validate().is_err());
        }
        let mut bad = minimal.clone();
        bad.listen = "192.0.2.10:1900".parse().unwrap();
        assert!(bad.validate().is_err());
        bad = minimal;
        bad.announce_interval_seconds = 5001;
        assert!(bad.validate().is_err());
    }

    fn receiver() -> UdpSocket {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        socket
    }

    fn receive(socket: &UdpSocket) -> DiscoveryPacket {
        let mut bytes = [0; 2048];
        let size = socket.recv(&mut bytes).unwrap();
        DiscoveryPacket::parse(&bytes[..size]).unwrap()
    }

    fn poll_until(service: &mut DirectorDiscovery, count: usize, now: Instant) -> DiscoveryPoll {
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut total = DiscoveryPoll::default();
        while total.packets_received < count {
            let report = service.poll_at(now).unwrap();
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
    fn real_socket_lifecycle_replies_to_sender_and_survives_invalid_datagrams() {
        let announcements = receiver();
        let SocketAddr::V4(destination) = announcements.local_addr().unwrap() else {
            unreachable!()
        };
        let mut service = DirectorDiscovery::bind(config(destination)).unwrap();
        assert_eq!(service.poll().unwrap(), DiscoveryPoll::default());
        service.announce().unwrap();
        let alive = receive(&announcements);
        assert_eq!(alive.kind(), PacketKind::Alive);
        assert_eq!(alive.header("USN"), Some("c4:director:Test Director"));
        assert_eq!(alive.header("HOST"), Some("239.255.255.250:1900"));
        assert_eq!(
            alive.header("CACHE-CONTROL"),
            Some("max-age = 5000, no-cache=\"Ext\"")
        );

        let client = receiver();
        let address = service.local_addr().unwrap();
        client.send_to(b"garbage", address).unwrap();
        client
            .send_to(&vec![b'x'; MAX_REQUEST_BYTES + 10], address)
            .unwrap();
        client
            .send_to(&search("other:device", "\"ssdp:discover\""), address)
            .unwrap();
        client
            .send_to(&search("c4:director", "\"ssdp:discover\""), address)
            .unwrap();
        let report = poll_until(&mut service, 4, Instant::now());
        assert_eq!(report.packets_received, 4);
        assert_eq!(report.malformed_packets, 2);
        assert_eq!(report.ignored_packets, 1);
        assert_eq!(report.responses_sent, 1);
        assert_eq!(receive(&client), alive);
        let now = service.last_announcement.unwrap() + Duration::from_secs(60);
        assert!(service.poll_at(now).unwrap().announced);
        assert_eq!(receive(&announcements), alive);
        service.shutdown().unwrap();
        assert_eq!(receive(&announcements).kind(), PacketKind::Offline);
        service.shutdown().unwrap();
        assert_eq!(service.poll().unwrap(), DiscoveryPoll::default());
        assert!(service.announce().is_err());
    }

    #[test]
    fn reply_rate_and_per_poll_work_are_bounded() {
        let announcements = receiver();
        let SocketAddr::V4(destination) = announcements.local_addr().unwrap() else {
            unreachable!()
        };
        let mut service = DirectorDiscovery::bind(config(destination)).unwrap();
        service.announce().unwrap();
        receive(&announcements);
        let client = receiver();
        let request = search("ssdp:all", "\"ssdp:discover\"");
        // Synthetic accounting avoids timing-sensitive throughput assertions.
        service.window_replies = MAX_REPLIES_PER_SECOND;
        for _ in 0..MAX_PACKETS_PER_POLL + 1 {
            client
                .send_to(&request, service.local_addr().unwrap())
                .unwrap();
        }
        let now = service.reply_window;
        let report = poll_until(&mut service, MAX_PACKETS_PER_POLL + 1, now);
        assert_eq!(report.packets_received, MAX_PACKETS_PER_POLL + 1);
        assert_eq!(report.rate_limited_packets, MAX_PACKETS_PER_POLL + 1);
        assert_eq!(report.responses_sent, 0);
        client
            .send_to(&request, service.local_addr().unwrap())
            .unwrap();
        let report = poll_until(&mut service, 1, now + Duration::from_secs(1));
        assert_eq!(report.responses_sent, 1);
        assert_eq!(receive(&client).kind(), PacketKind::Alive);
        service.shutdown().unwrap();
    }
}
