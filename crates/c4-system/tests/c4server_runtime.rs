use c4_system::c4server::{C4ServerConfig, C4ServerRuntime};
use c4_system::server_discovery::ServerDiscoveryConfig;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, UdpSocket};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn receive(socket: &UdpSocket) -> String {
    let mut bytes = [0; 8192];
    let (count, _) = socket.recv_from(&mut bytes).unwrap();
    String::from_utf8(bytes[..count].to_vec()).unwrap()
}

#[test]
fn native_discovery_identification_and_tcp_lifecycle_are_connected() {
    let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let discovery: ServerDiscoveryConfig = serde_json::from_value(serde_json::json!({
        "interface": "127.0.0.1", "listen": "127.0.0.1:0",
        "notification_destination": receiver.local_addr().unwrap(),
        "search_type": "c4:test", "usn": "c4:test:Rust Test",
        "announce_interval_seconds": 300
    }))
    .unwrap();
    let mut config = C4ServerConfig {
        discovery: Some(discovery),
        version: "test".into(),
        ..Default::default()
    };
    config.server.listen = "127.0.0.1:0".parse().unwrap();
    let runtime = Arc::new(C4ServerRuntime::bind(config).unwrap());
    let address = runtime.local_addr().unwrap();
    let discovery_address = runtime.discovery_addr().unwrap().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let runtime = runtime.clone();
        let stop = stop.clone();
        std::thread::spawn(move || runtime.run(stop))
    };
    let alive = receive(&receiver);
    assert_eq!(
        alive,
        "NOTIFY * HTTP/1.1\r\nNTS: ssdp:alive\r\nST: c4:test\r\nUSN: c4:test:Rust Test\r\nExt:\r\nCache-Control: no-cache=\"Ext\", max-age = 5000\r\nX-SDDPIDENTIFY: false\r\n"
    );

    // Search responses are sent to the actual requester, not HOST or the
    // configured multicast/announcement destination.
    let search = UdpSocket::bind("127.0.0.1:0").unwrap();
    search
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    search.send_to(b"M-SEARCH * HTTP/1.1\r\nMAN: \"ssdp:discover\"\r\nST: c4:*\r\nHOST: 192.0.2.1:1900\r\n\r\n", discovery_address).unwrap();
    assert_eq!(receive(&search), alive);

    let mut client = TcpStream::connect(address).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    client
        .write_all(b"0s002a c4.tp.ident 1\r\n0g002b c4.unknown\r\n0g002c c4.bs.ping\r\n")
        .unwrap();
    for expected in [
        "0t002a c4.tp.ident 1\r\n",
        "0r002b c4.unknown error\r\n",
        "0r002c c4.bs.ping  \"C4Server Version: test\"\r\n",
    ] {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, expected);
    }
    assert_eq!(receive(&receiver), alive.replace("false", "TRUE"));
    stop.store(true, Ordering::Release);
    let report = worker.join().unwrap().unwrap();
    assert_eq!(report.handled_requests, 3);
    assert_eq!(report.effect_failures, 0);
    assert_eq!(report.active_connections, 0);
    assert!(receive(&receiver).contains("NTS: ssdp:byebye\r\n"));
    assert!(runtime.run(stop).is_err());
}

#[test]
fn stopped_runtime_never_advertises_or_accepts_clients() {
    let mut config = C4ServerConfig::default();
    config.server.listen = "127.0.0.1:0".parse().unwrap();
    let runtime = C4ServerRuntime::bind(config).unwrap();
    let started = Instant::now();
    let report = runtime.run(Arc::new(AtomicBool::new(true))).unwrap();
    assert_eq!(report.accepted_connections, 0);
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[cfg(unix)]
#[test]
fn input_streams_deliver_button_and_rotary_traps_and_propagate_truncation() {
    use c4_system::buttons::ButtonProfile;
    use c4_system::input_devices::{InputAbi, InputDevices};
    use std::os::unix::net::UnixStream;

    let (button_reader, mut buttons) = UnixStream::pair().unwrap();
    let (rotary_reader, mut rotary) = UnixStream::pair().unwrap();
    button_reader.set_nonblocking(true).unwrap();
    rotary_reader.set_nonblocking(true).unwrap();
    let input = InputDevices::from_readers(
        InputAbi::Linux32,
        ButtonProfile::default(),
        Some(Box::new(button_reader)),
        Some(Box::new(rotary_reader)),
    )
    .unwrap();
    let mut config = C4ServerConfig::default();
    config.server.listen = "127.0.0.1:0".parse().unwrap();
    let runtime = Arc::new(C4ServerRuntime::bind_with_input(config, input).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let runtime = runtime.clone();
        let stop = stop.clone();
        std::thread::spawn(move || runtime.run(stop))
    };
    let mut client = TcpStream::connect(runtime.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    // A reply establishes that the client has been registered before events.
    client.write_all(b"0g0001 c4.bs.ping\r\n").unwrap();
    reader.read_line(&mut String::new()).unwrap();
    let event = |kind: u16, code: u16, value: i32| {
        let mut bytes = vec![0; 8];
        bytes.extend(kind.to_le_bytes());
        bytes.extend(code.to_le_bytes());
        bytes.extend(value.to_le_bytes());
        bytes
    };
    let button = event(1, 60, 1);
    buttons.write_all(&button[..5]).unwrap();
    buttons.write_all(&button[5..]).unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "0t0000 c4.bs.bc 1 0\r\n");
    rotary.write_all(&event(2, 0, 1)).unwrap();
    line.clear();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "0t0001 c4.bs.dial 0 1\r\n");

    client
        .write_all(b"0s0002 c4.tp.suspend\r\n0g0003 c4.bs.ping\r\n")
        .unwrap();
    reader.read_line(&mut String::new()).unwrap();
    assert_eq!(
        runtime.snapshot().unwrap().button_state,
        c4_system::ButtonState::Complete
    );
    client
        .write_all(b"0s0004 c4.tp.resume\r\n0g0005 c4.bs.ping\r\n")
        .unwrap();
    reader.read_line(&mut String::new()).unwrap();
    assert_eq!(
        runtime.snapshot().unwrap().button_state,
        c4_system::ButtonState::Normal
    );

    buttons.write_all(&[1, 2, 3]).unwrap();
    drop(buttons);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !worker.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, Ordering::Release);
    let error = worker.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("inside a record"));
    let report = runtime.input_report().unwrap();
    assert_eq!(report.actions, 2);
    assert_eq!(report.failures, 0);
    assert_eq!(runtime.snapshot().unwrap().active_connections, 0);
}

#[test]
fn failed_input_worker_stops_the_tcp_host() {
    use c4_system::buttons::ButtonProfile;
    use c4_system::input_devices::{InputAbi, InputDevices};
    struct FailedReader;
    impl std::io::Read for FailedReader {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("simulated adapter panic")
        }
    }
    let input = InputDevices::from_readers(
        InputAbi::Linux32,
        ButtonProfile::default(),
        Some(Box::new(FailedReader)),
        None,
    )
    .unwrap();
    let mut config = C4ServerConfig::default();
    config.server.listen = "127.0.0.1:0".parse().unwrap();
    let runtime = C4ServerRuntime::bind_with_input(config, input).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = std::thread::spawn(move || runtime.run(worker_stop));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !worker.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let stopped_itself = worker.is_finished();
    stop.store(true, Ordering::Release);
    let error = worker.join().unwrap().unwrap_err();
    assert!(stopped_itself, "event worker did not signal the TCP host");
    assert!(error.to_string().contains("worker panicked"));
}
