use c4_system::discovery::{
    CacheUpdate, DiscoveryCache, DiscoveryClient, DiscoveryEndpoint, DiscoveryError,
    DiscoveryPacket, DiscoveryProtocol, MAX_DATAGRAM_BYTES, PacketKind, ResponderOutcome,
    SddpIdentity, SddpResponder, native_ssdp_notification, search_packet,
};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

fn sddp(kind: PacketKind, age: u64) -> DiscoveryPacket {
    let mut packet = DiscoveryPacket::new(DiscoveryProtocol::Sddp, kind, None).unwrap();
    packet
        .insert_text_header("Host", "test-device-001")
        .unwrap();
    packet.insert_text_header("Type", "Example:Light").unwrap();
    packet
        .insert_text_header("From", "203.0.113.1:1902")
        .unwrap();
    packet
        .insert_text_header("Driver", "example_light.c4z")
        .unwrap();
    packet.insert_header("Max-Age", &age.to_string()).unwrap();
    packet
}

fn addr(port: u16) -> SocketAddr {
    ([127, 0, 0, 1], port).into()
}

#[test]
fn sddp_search_response_notification_roundtrip() {
    for kind in [
        PacketKind::Search,
        PacketKind::Response,
        PacketKind::Alive,
        PacketKind::Offline,
        PacketKind::Identify,
    ] {
        let mut packet = if kind == PacketKind::Search {
            DiscoveryPacket::new(DiscoveryProtocol::Sddp, kind, Some("Example:Light")).unwrap()
        } else {
            sddp(kind, 1800)
        };
        packet
            .insert_text_header("X-Extension", "quoted \"name\" and \\ and café")
            .unwrap();
        let wire = packet.encode().unwrap();
        assert_eq!(DiscoveryPacket::parse(&wire).unwrap(), packet);
        assert_eq!(
            packet.text_header("X-EXTENSION").unwrap(),
            "quoted \"name\" and \\ and café"
        );
        // Published SDDP device examples also terminate after the final header.
        assert_eq!(
            DiscoveryPacket::parse(&wire[..wire.len() - 2]).unwrap(),
            packet
        );
    }
}

#[test]
fn ssdp_search_target_and_native_notification_literals() {
    let mut search = DiscoveryPacket::new(
        DiscoveryProtocol::Ssdp,
        PacketKind::Search,
        Some("ssdp:all"),
    )
    .unwrap();
    search.insert_header("MAN", "\"ssdp:discover\"").unwrap();
    search.insert_header("MX", "1").unwrap();
    assert_eq!(
        DiscoveryPacket::parse(&search.encode().unwrap())
            .unwrap()
            .target(),
        Some("ssdp:all")
    );
    let actual = native_ssdp_notification(
        "urn:example:device",
        "device-example",
        PacketKind::Alive,
        true,
    )
    .unwrap();
    assert_eq!(actual, b"NOTIFY * HTTP/1.1\r\nNTS: ssdp:alive\r\nST: urn:example:device\r\nUSN: device-example\r\nExt:\r\nCache-Control: no-cache=\"Ext\", max-age = 5000\r\nX-SDDPIDENTIFY: TRUE\r\n");
    assert_eq!(
        DiscoveryPacket::parse(&actual).unwrap().kind(),
        PacketKind::Alive
    );
    let offline = native_ssdp_notification(
        "urn:example:device",
        "device-example",
        PacketKind::Offline,
        false,
    )
    .unwrap();
    assert_eq!(
        DiscoveryPacket::parse(&offline).unwrap().kind(),
        PacketKind::Offline
    );
    assert!(
        !String::from_utf8(offline)
            .unwrap()
            .contains("X-SDDPIDENTIFY")
    );
}

#[test]
fn parser_rejects_ambiguous_unbounded_and_injected_headers() {
    for wire in [
        &b"NOTIFY ALIVE SDDP/1.0\nHost: \"x\"\n"[..],
        &b"NOTIFY ALIVE SDDP/1.0\r\nHost: \"a\"\r\nhOsT: \"b\"\r\n\r\n"[..],
        &b"NOTIFY ALIVE SDDP/1.0\r\n folded: x\r\n\r\n"[..],
        &b"NOTIFY ALIVE SDDP/1.0\r\nHost: a\0b\r\n\r\n"[..],
        &b"NOTIFY ALIVE SDDP/1.0\r\n\r\nbody\r\n"[..],
        &b"NOTIFY * HTTP/1.1\r\nNTS: other\r\n\r\n"[..],
        &b"M-SEARCH * HTTP/1.1\r\nMAN: \"ssdp:discover\"\r\n\r\n"[..],
        &b"SEARCH * bad SDDP/1.0\r\n\r\n"[..],
    ] {
        assert!(DiscoveryPacket::parse(wire).is_err(), "accepted {wire:?}");
    }
    assert!(matches!(
        DiscoveryPacket::parse(&vec![b'a'; MAX_DATAGRAM_BYTES + 1]),
        Err(DiscoveryError::TooLarge)
    ));
    let mut packet = sddp(PacketKind::Alive, 10);
    assert!(packet.insert_header("from", "other").is_err());
    assert!(packet.insert_header("Bad\r\nName", "value").is_err());
    assert!(packet.insert_header("X", "a\r\nInjected: true").is_err());
    assert!(packet.insert_text_header("X", "hidden\u{0001}").is_err());
    assert!(
        native_ssdp_notification("type", "host\r\nInjected: true", PacketKind::Alive, true)
            .is_err()
    );
}

#[test]
fn packet_cannot_encode_contradictory_kind() {
    let mut packet =
        DiscoveryPacket::new(DiscoveryProtocol::Ssdp, PacketKind::Response, None).unwrap();
    packet.insert_header("NTS", "ssdp:byebye").unwrap();
    // NTS on responses is opaque; kind is still response. Changing generated
    // kind headers through duplicate insertion is rejected.
    assert_eq!(
        DiscoveryPacket::parse(&packet.encode().unwrap())
            .unwrap()
            .kind(),
        PacketKind::Response
    );
    let mut alive = DiscoveryPacket::new(DiscoveryProtocol::Ssdp, PacketKind::Alive, None).unwrap();
    assert!(alive.insert_header("NTS", "ssdp:byebye").is_err());
}

#[test]
fn cache_refresh_tracks_real_source_hiding_and_exact_expiration() {
    let mut cache = DiscoveryCache::new(2, Duration::from_secs(100)).unwrap();
    let packet = sddp(PacketKind::Alive, 10);
    assert_eq!(
        cache.observe(&packet, addr(3000), 50).unwrap(),
        CacheUpdate::Added
    );
    let key = cache.devices().keys().next().unwrap().clone();
    assert_eq!(cache.devices()[&key].source, addr(3000));
    assert_eq!(cache.devices()[&key].expires_at_ms, 10050);
    assert!(cache.set_hidden(&key, true));
    assert_eq!(
        cache.observe(&packet, addr(3001), 1000).unwrap(),
        CacheUpdate::Refreshed
    );
    assert!(cache.devices()[&key].hidden);
    assert_eq!(cache.devices()[&key].source, addr(3001));
    assert_eq!(cache.expire(10999).unwrap(), 0);
    assert_eq!(cache.expire(11000).unwrap(), 1);
    assert!(!cache.set_hidden(&key, false));
    assert!(matches!(
        cache.expire(10999),
        Err(DiscoveryError::ClockReversed)
    ));
}

#[test]
fn cache_offline_and_zero_age_remove_without_capacity_leak() {
    let mut cache = DiscoveryCache::new(1, Duration::from_secs(5)).unwrap();
    cache
        .observe(&sddp(PacketKind::Response, 1000), addr(1), 0)
        .unwrap();
    assert_eq!(cache.devices().values().next().unwrap().expires_at_ms, 5000);
    assert_eq!(
        cache
            .observe(&sddp(PacketKind::Offline, 0), addr(1), 1)
            .unwrap(),
        CacheUpdate::Removed
    );
    assert_eq!(
        cache
            .observe(&sddp(PacketKind::Offline, 0), addr(1), 1)
            .unwrap(),
        CacheUpdate::Ignored
    );
    cache
        .observe(&sddp(PacketKind::Alive, 1), addr(1), 2)
        .unwrap();
    assert_eq!(
        cache
            .observe(&sddp(PacketKind::Alive, 0), addr(1), 3)
            .unwrap(),
        CacheUpdate::Removed
    );
}

#[test]
fn cache_is_bounded_rejects_bad_metadata_and_reuses_expired_slots() {
    let mut cache = DiscoveryCache::new(1, Duration::from_secs(30)).unwrap();
    cache
        .observe(&sddp(PacketKind::Alive, 1), addr(1), 0)
        .unwrap();
    let other = DiscoveryPacket::parse(b"NOTIFY ALIVE SDDP/1.0\r\nHost: \"second\"\r\nType: \"Example:Light\"\r\nMax-Age: 10\r\n\r\n").unwrap();
    assert!(matches!(
        cache.observe(&other, addr(2), 0),
        Err(DiscoveryError::Capacity)
    ));
    assert_eq!(cache.devices().len(), 1);
    assert_eq!(
        cache.observe(&other, addr(2), 1000).unwrap(),
        CacheUpdate::Added
    );
    let bad = DiscoveryPacket::parse(b"NOTIFY ALIVE SDDP/1.0\r\nHost: \"third\"\r\nType: \"Example:Light\"\r\nMax-Age: 18446744073709551616\r\n\r\n").unwrap();
    assert!(cache.observe(&bad, addr(3), 9000).is_err());
    assert_eq!(cache.devices().values().next().unwrap().source, addr(2));
}

#[test]
fn native_ssdp_cache_uses_usn_st_and_identify() {
    let mut cache = DiscoveryCache::new(1, Duration::from_secs(9000)).unwrap();
    let wire = native_ssdp_notification(
        "urn:example:device",
        "device-example",
        PacketKind::Alive,
        true,
    )
    .unwrap();
    cache
        .observe(&DiscoveryPacket::parse(&wire).unwrap(), addr(1900), 50)
        .unwrap();
    let device = cache.devices().values().next().unwrap();
    assert_eq!(device.key.identity, "device-example");
    assert_eq!(device.key.device_type, "urn:example:device");
    assert!(device.identifying);
    assert_eq!(device.expires_at_ms, 5_000_050);
    let bye = native_ssdp_notification(
        "urn:example:device",
        "device-example",
        PacketKind::Offline,
        false,
    )
    .unwrap();
    assert_eq!(
        cache
            .observe(&DiscoveryPacket::parse(&bye).unwrap(), addr(1900), 100)
            .unwrap(),
        CacheUpdate::Removed
    );
}

#[test]
fn real_udp_packets_search_reply_timeout_and_oversize() {
    let server = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(30)).unwrap();
    let client = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(30)).unwrap();
    let server_addr = server.local_addr().unwrap();
    let client_addr = client.local_addr().unwrap();
    let mut search =
        DiscoveryPacket::new(DiscoveryProtocol::Sddp, PacketKind::Search, Some("*")).unwrap();
    search
        .insert_text_header("Host", &client_addr.to_string())
        .unwrap();
    client.send(&search, server_addr).unwrap();
    let (received, source) = server.receive().unwrap().unwrap();
    assert_eq!(received, search);
    assert_eq!(source, client_addr);
    server
        .send(&sddp(PacketKind::Response, 1800), source)
        .unwrap();
    let (reply, source) = client.receive().unwrap().unwrap();
    assert_eq!(source, server_addr);
    assert_eq!(reply.kind(), PacketKind::Response);
    assert!(client.receive().unwrap().is_none());
    let raw = UdpSocket::bind(addr(0)).unwrap();
    raw.send_to(&vec![b'a'; MAX_DATAGRAM_BYTES + 2], client_addr)
        .unwrap();
    assert!(matches!(client.receive(), Err(DiscoveryError::TooLarge)));
}

#[test]
fn invalid_endpoint_configuration_is_rejected_before_bind() {
    assert!(DiscoveryEndpoint::bind(addr(0), Duration::ZERO).is_err());
    assert!(DiscoveryEndpoint::bind(addr(0), Duration::from_secs(61)).is_err());
    let endpoint = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(10)).unwrap();
    assert!(
        endpoint
            .join_multicast_v4(std::net::Ipv4Addr::LOCALHOST, std::net::Ipv4Addr::LOCALHOST)
            .is_err()
    );
}

fn identity() -> SddpIdentity {
    SddpIdentity {
        host: "synthetic-device".into(),
        device_type: "Example:Light".into(),
        max_age_seconds: 30,
        attributes: [
            ("Model".into(), "Loopback Test".into()),
            ("Driver".into(), "example.c4z".into()),
        ]
        .into(),
    }
}

#[test]
fn active_client_and_responder_complete_discovery_lifecycle() {
    let endpoint = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(50)).unwrap();
    let client_endpoint = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(50)).unwrap();
    let client_addr = client_endpoint.local_addr().unwrap();
    let responder = SddpResponder::new(endpoint, identity(), client_addr).unwrap();
    let mut client = DiscoveryClient::new(
        client_endpoint,
        DiscoveryCache::new(2, Duration::from_secs(60)).unwrap(),
    );
    client
        .search(
            DiscoveryProtocol::Sddp,
            "*",
            responder.local_addr().unwrap(),
        )
        .unwrap();
    assert_eq!(responder.poll().unwrap(), ResponderOutcome::Responded);
    assert_eq!(client.poll(0).unwrap(), Some(CacheUpdate::Added));
    let device = client.cache().devices().values().next().unwrap();
    assert_eq!(device.key.identity, "synthetic-device");
    assert_eq!(device.headers["model"], "\"Loopback Test\"");
    assert_eq!(device.source, responder.local_addr().unwrap());
    client
        .search(
            DiscoveryProtocol::Sddp,
            "Other:Device",
            responder.local_addr().unwrap(),
        )
        .unwrap();
    assert_eq!(responder.poll().unwrap(), ResponderOutcome::Ignored);
    responder.identify().unwrap();
    assert_eq!(client.poll(10).unwrap(), Some(CacheUpdate::Refreshed));
    assert!(
        client
            .cache()
            .devices()
            .values()
            .next()
            .unwrap()
            .identifying
    );
    responder.offline().unwrap();
    assert_eq!(client.poll(20).unwrap(), Some(CacheUpdate::Removed));
    responder.announce().unwrap();
    client.poll(30).unwrap();
    assert_eq!(client.poll(30030).unwrap(), None);
    assert!(client.cache().devices().is_empty());
    assert!(matches!(client.poll(0), Err(DiscoveryError::ClockReversed)));
}

#[test]
fn responder_uses_datagram_source_instead_of_search_host() {
    let receiver = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(50)).unwrap();
    let actual = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(50)).unwrap();
    let decoy = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(50)).unwrap();
    let responder = SddpResponder::new(receiver, identity(), decoy.local_addr().unwrap()).unwrap();
    let mut search = DiscoveryPacket::new(
        DiscoveryProtocol::Sddp,
        PacketKind::Search,
        Some("Example:Light"),
    )
    .unwrap();
    search
        .insert_text_header("Host", &decoy.local_addr().unwrap().to_string())
        .unwrap();
    actual
        .send(&search, responder.local_addr().unwrap())
        .unwrap();
    assert_eq!(responder.poll().unwrap(), ResponderOutcome::Responded);
    assert_eq!(
        actual.receive().unwrap().unwrap().0.kind(),
        PacketKind::Response
    );
    assert!(decoy.receive().unwrap().is_none());
}

#[test]
fn responder_rejects_reserved_headers_and_unspecified_identity_addresses() {
    let mut invalid = identity();
    invalid.attributes.insert("hOsT".into(), "override".into());
    let endpoint = DiscoveryEndpoint::bind(addr(0), Duration::from_millis(10)).unwrap();
    assert!(SddpResponder::new(endpoint, invalid, addr(9)).is_err());
    let endpoint =
        DiscoveryEndpoint::bind("0.0.0.0:0".parse().unwrap(), Duration::from_millis(10)).unwrap();
    assert!(SddpResponder::new(endpoint, identity(), addr(9)).is_err());
    assert!(
        search_packet(
            DiscoveryProtocol::Sddp,
            "*",
            "0.0.0.0:1902".parse().unwrap(),
            addr(9)
        )
        .is_err()
    );
    let search = search_packet(DiscoveryProtocol::Ssdp, "ssdp:all", addr(1), addr(1900)).unwrap();
    assert_eq!(search.header("MAN"), Some("\"ssdp:discover\""));
    assert_eq!(search.header("MX"), Some("1"));
}

#[test]
fn clock_overflow_cannot_insert_expired_device() {
    let mut cache = DiscoveryCache::new(1, Duration::from_secs(30)).unwrap();
    assert!(
        cache
            .observe(&sddp(PacketKind::Alive, 30), addr(1), u64::MAX)
            .is_err()
    );
    assert!(cache.devices().is_empty());
}

#[test]
fn ignored_searches_still_advance_clock_and_expire_cache() {
    let mut cache = DiscoveryCache::new(1, Duration::from_secs(30)).unwrap();
    cache
        .observe(&sddp(PacketKind::Alive, 1), addr(1), 0)
        .unwrap();
    let search =
        DiscoveryPacket::new(DiscoveryProtocol::Sddp, PacketKind::Search, Some("*")).unwrap();
    assert_eq!(
        cache.observe(&search, addr(2), 1000).unwrap(),
        CacheUpdate::Ignored
    );
    assert!(cache.devices().is_empty());
    assert!(matches!(
        cache.observe(&sddp(PacketKind::Alive, 1), addr(1), 10),
        Err(DiscoveryError::ClockReversed)
    ));
    let unquoted = DiscoveryPacket::parse(b"NOTIFY ALIVE SDDP/1.0\r\nHost: unquoted\r\nType: \"Example:Light\"\r\nMax-Age: 10\r\n\r\n").unwrap();
    assert!(matches!(
        cache.observe(&unquoted, addr(1), 1000),
        Err(DiscoveryError::Header("host"))
    ));
}
