//! Explicit bounded active-discovery CLI. No multicast destination is selected
//! implicitly, and neither device URLs nor driver packages are fetched.

use c4_system::discovery::{
    CacheUpdate, DiscoveredDevice, DiscoveryCache, DiscoveryClient, DiscoveryEndpoint,
    DiscoveryError, DiscoveryProtocol,
};
use clap::{Args, ValueEnum};
use serde::Serialize;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum Protocol {
    Sddp,
    Ssdp,
}

impl From<Protocol> for DiscoveryProtocol {
    fn from(protocol: Protocol) -> Self {
        match protocol {
            Protocol::Sddp => Self::Sddp,
            Protocol::Ssdp => Self::Ssdp,
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct DiscoveryArgs {
    /// Explicit local unicast address and port; port zero selects an ephemeral port.
    #[arg(long)]
    pub bind: SocketAddr,
    /// Explicit UDP destination; multicast groups are never selected implicitly.
    #[arg(long)]
    pub destination: SocketAddr,
    #[arg(long, value_enum, default_value = "sddp")]
    pub protocol: Protocol,
    /// Search Type/ST; defaults to '*' for SDDP and 'ssdp:all' for SSDP.
    #[arg(long)]
    pub target: Option<String>,
    /// Collect replies for this duration (one final read may add up to 100 ms).
    #[arg(long, default_value_t = 1500, value_parser = clap::value_parser!(u64).range(1..=60_000))]
    pub duration_ms: u64,
    /// Maximum retained discovery records. A full cache drops new identities.
    #[arg(long, default_value_t = 256, value_parser = clap::value_parser!(u32).range(1..=4096))]
    pub max_devices: u32,
    /// Stop receiving at this packet count, including malformed/ignored packets.
    #[arg(long, default_value_t = 4096, value_parser = clap::value_parser!(u32).range(1..=65_536))]
    pub max_packets: u32,
    /// Cap advertised cache lifetimes at this many seconds.
    #[arg(long, default_value_t = 3600, value_parser = clap::value_parser!(u32).range(1..=604_800))]
    pub max_age_seconds: u32,
}

#[derive(Debug, Serialize)]
pub(crate) struct DiscoveryReport {
    protocol: DiscoveryProtocol,
    bound_address: SocketAddr,
    destination: SocketAddr,
    target: String,
    elapsed_ms: u64,
    packets_received: u32,
    malformed_packets: u32,
    capacity_drops: u32,
    stopped_at_packet_limit: bool,
    /// Cached advertisements, not authenticated identities or device receipts.
    devices: Vec<DiscoveredDevice>,
}

pub(crate) fn run(args: DiscoveryArgs) -> super::Result<()> {
    super::print_json(&discover(args)?)
}

pub(crate) fn discover(args: DiscoveryArgs) -> super::Result<DiscoveryReport> {
    validate(&args)?;
    let protocol = DiscoveryProtocol::from(args.protocol);
    let target = args.target.unwrap_or_else(|| match protocol {
        DiscoveryProtocol::Sddp => "*".into(),
        DiscoveryProtocol::Ssdp => "ssdp:all".into(),
    });
    let duration = Duration::from_millis(args.duration_ms);
    let endpoint = DiscoveryEndpoint::bind(args.bind, duration.min(Duration::from_millis(100)))?;
    let bound_address = endpoint.local_addr()?;
    let cache = DiscoveryCache::new(
        args.max_devices as usize,
        Duration::from_secs(u64::from(args.max_age_seconds)),
    )?;
    let mut client = DiscoveryClient::new(endpoint, cache);
    client.search(protocol, &target, args.destination)?;
    let clock = Instant::now();
    let mut packets_received = 0;
    let mut malformed_packets = 0;
    let mut capacity_drops = 0;
    while clock.elapsed() < duration && packets_received < args.max_packets {
        let now_ms = clock.elapsed().as_millis().try_into()?;
        match client.poll(now_ms) {
            Ok(Some(
                CacheUpdate::Added
                | CacheUpdate::Refreshed
                | CacheUpdate::Removed
                | CacheUpdate::Ignored,
            )) => packets_received += 1,
            Ok(None) => {}
            Err(DiscoveryError::Capacity) => {
                packets_received += 1;
                capacity_drops += 1;
            }
            Err(
                DiscoveryError::Invalid(_) | DiscoveryError::Header(_) | DiscoveryError::TooLarge,
            ) => {
                packets_received += 1;
                malformed_packets += 1;
            }
            Err(error) => return Err(error.into()),
        }
    }
    let elapsed_ms = clock.elapsed().as_millis().try_into()?;
    client.cache_mut().expire(elapsed_ms)?;
    Ok(DiscoveryReport {
        protocol,
        bound_address,
        destination: args.destination,
        target,
        elapsed_ms,
        packets_received,
        malformed_packets,
        capacity_drops,
        stopped_at_packet_limit: packets_received == args.max_packets,
        devices: client.cache().devices().values().cloned().collect(),
    })
}

fn validate(args: &DiscoveryArgs) -> super::Result<()> {
    if args.bind.ip().is_unspecified() || args.bind.ip().is_multicast() {
        return Err("discovery requires an explicit local unicast bind address".into());
    }
    if args.destination.ip().is_unspecified() || args.destination.port() == 0 {
        return Err("discovery destination must have an address and nonzero port".into());
    }
    if args.bind.is_ipv4() != args.destination.is_ipv4() {
        return Err("discovery bind and destination address families must match".into());
    }
    if !(1..=60_000).contains(&args.duration_ms)
        || !(1..=4096).contains(&args.max_devices)
        || !(1..=65_536).contains(&args.max_packets)
        || !(1..=604_800).contains(&args.max_age_seconds)
    {
        return Err("discovery resource limit is outside its supported range".into());
    }
    if args.target.as_ref().is_some_and(|target| {
        target.is_empty() || target.len() > 1024 || !target.bytes().all(|b| b.is_ascii_graphic())
    }) {
        return Err("discovery target must be 1..=1024 ASCII graphic bytes".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_system::discovery::{PacketKind, SddpIdentity, SddpResponder};
    use std::collections::BTreeMap;
    use std::thread;

    fn args(destination: SocketAddr) -> DiscoveryArgs {
        DiscoveryArgs {
            bind: "127.0.0.1:0".parse().unwrap(),
            destination,
            protocol: Protocol::Sddp,
            target: None,
            duration_ms: 100,
            max_devices: 10,
            max_packets: 10,
            max_age_seconds: 60,
        }
    }

    #[test]
    fn discovery_options_reject_invalid_network_and_resource_settings_before_io() {
        let mut options = args("127.0.0.1:1902".parse().unwrap());
        options.duration_ms = 0;
        assert!(validate(&options).is_err());
        options.duration_ms = 100;
        options.bind = "0.0.0.0:0".parse().unwrap();
        assert!(validate(&options).is_err());
        options.bind = "127.0.0.1:0".parse().unwrap();
        options.destination = "[::1]:1902".parse().unwrap();
        assert!(validate(&options).is_err());
        options.destination = "127.0.0.1:0".parse().unwrap();
        assert!(validate(&options).is_err());
        options.destination = "127.0.0.1:1902".parse().unwrap();
        options.target = Some("a\r\nInjected: true".into());
        assert!(validate(&options).is_err());
    }

    #[test]
    fn discovery_cli_collects_a_real_loopback_response() {
        let endpoint =
            DiscoveryEndpoint::bind("127.0.0.1:0".parse().unwrap(), Duration::from_secs(1))
                .unwrap();
        let destination = endpoint.local_addr().unwrap();
        let responder = SddpResponder::new(
            endpoint,
            SddpIdentity {
                host: "cli-synthetic".into(),
                device_type: "Example:Simulator".into(),
                max_age_seconds: 30,
                attributes: BTreeMap::new(),
            },
            "127.0.0.1:1902".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(
            responder.packet(PacketKind::Alive).unwrap().kind(),
            PacketKind::Alive
        );
        let task = thread::spawn(move || responder.poll().unwrap());
        let report = discover(args(destination)).unwrap();
        assert_eq!(
            task.join().unwrap(),
            c4_system::discovery::ResponderOutcome::Responded
        );
        assert_eq!(report.packets_received, 1);
        assert_eq!(report.malformed_packets, 0);
        assert!(!report.stopped_at_packet_limit);
        assert_eq!(report.devices.len(), 1);
        assert_eq!(report.devices[0].key.identity, "cli-synthetic");
        assert_eq!(report.devices[0].source, destination);
    }
}
