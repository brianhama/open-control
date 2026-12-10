use c4_drivers::{
    DriverPackage, DriverRuntime, HostEffect, NetworkConfig, PackageLimits, RuntimeConfig,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, UdpSocket},
    thread,
    time::{Duration, Instant},
};

fn runtime(script: &str, endpoints: Vec<SocketAddr>) -> DriverRuntime {
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{script}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(NetworkConfig {
                allowed_endpoints: endpoints,
                ..NetworkConfig::default()
            }),
            ..RuntimeConfig::default()
        },
    )
    .unwrap()
}

fn poll_until(runtime: &DriverRuntime, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        runtime.poll_network().unwrap();
        if runtime.drain_effects().iter().any(
            |effect| matches!(effect, HostEffect::DebugLog { message: found } if found == message),
        ) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "missing network callback {message}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn tcp_callbacks_send_binary_from_online_and_receive_before_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = [0; 5];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"hi\0go");
        socket.write_all(b"ok\0yes").unwrap();
    });
    let runtime = runtime(
        &format!(
            r#"
        C4:CreateNetworkConnection(6001, '127.0.0.1', 'TCP')
        assert(C4:GetBindingAddress(6001) == '127.0.0.1')
        received = ''
        function OnConnectionStatusChanged(binding, port, status)
            assert(binding == 6001 and port == {port})
            if status == 'ONLINE' then C4:SendToNetwork(binding, port, 'hi' .. string.char(0) .. 'go')
            else assert(received == 'ok' .. string.char(0) .. 'yes'); print('offline') end
        end
        function ReceivedFromNetwork(binding, port, data)
            assert(binding == 6001 and port == {port})
            received = received .. data
        end
        function OnDriverLateInit() C4:NetConnect(6001, {port}) end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "offline");
    server.join().unwrap();
}

#[test]
fn udp_preserves_datagram_boundaries_including_empty_and_nul() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let endpoint = socket.local_addr().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let server = thread::spawn(move || {
        let mut buffer = [0; 32];
        let (count, peer) = socket.recv_from(&mut buffer).unwrap();
        assert_eq!(&buffer[..count], b"a\0b");
        socket.send_to(b"a\0b", peer).unwrap();
        let (count, peer) = socket.recv_from(&mut buffer).unwrap();
        assert_eq!(count, 0);
        socket.send_to(b"", peer).unwrap();
    });
    let runtime = runtime(
        &format!(
            r#"
        C4:CreateNetworkConnection(6002, '127.0.0.1', 'UDP')
        count = 0
        function OnConnectionStatusChanged(binding, port, status)
            if status == 'ONLINE' then
                C4:SendToNetwork(binding, port, 'a' .. string.char(0) .. 'b')
                C4:SendToNetwork(binding, port, '')
            end
        end
        function ReceivedFromNetwork(binding, port, data)
            count = count + 1
            if count == 1 then assert(data == 'a' .. string.char(0) .. 'b')
            else assert(count == 2 and data == ''); C4:NetDisconnect(binding, port); print('udp done') end
        end
        function OnDriverLateInit() C4:NetConnect(6002, {port}) end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "udp done");
    server.join().unwrap();
}

#[test]
fn access_requires_explicit_endpoint_and_queues_are_bounded() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let runtime = runtime(
        &format!(
            r#"
        C4:CreateNetworkConnection(6001, '127.0.0.1')
        function ExecuteCommand(command, params)
            if command == 'deny' then C4:NetConnect(6001, {denied}) end
            if command == 'connect' then C4:NetConnect(6001, {port}) end
            if command == 'overflow' then C4:SendToNetwork(6001, {port}, string.rep('x', 65537)) end
            if command == 'mutate' then C4:SetBindingAddress(6001, '127.0.0.2') end
            if command == 'send' then C4:SendToNetwork(6001, {port}, 'ok') end
        end
    "#,
            port = endpoint.port(),
            denied = if endpoint.port() == 1 { 2 } else { 1 }
        ),
        vec![endpoint],
    );
    let params = BTreeMap::new();
    assert!(
        runtime
            .execute_command("deny", &params)
            .unwrap_err()
            .to_string()
            .contains("not provisioned")
    );
    runtime.execute_command("connect", &params).unwrap();
    let (mut socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    assert!(
        runtime
            .execute_command("overflow", &params)
            .unwrap_err()
            .to_string()
            .contains("queue limit")
    );
    assert!(
        runtime
            .execute_command("mutate", &params)
            .unwrap_err()
            .to_string()
            .contains("disconnect")
    );
    runtime.execute_command("send", &params).unwrap();
    runtime.poll_network().unwrap();
    let mut bytes = [0; 2];
    socket.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"ok");
}

#[test]
fn callback_failure_retains_other_pending_events_and_socket_state() {
    let a = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let b = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let runtime = runtime(
        &format!(
            r#"
        C4:CreateNetworkConnection(6001, '127.0.0.1', 'UDP')
        C4:CreateNetworkConnection(6002, '127.0.0.1', 'UDP')
        C4:NetConnect(6001, {a})
        C4:NetConnect(6002, {b})
        function OnConnectionStatusChanged(binding, port, status)
            if binding == 6001 then error('first fails') end
            assert(binding == 6002 and status == 'ONLINE'); print('second retained')
        end
    "#,
            a = a.port(),
            b = b.port()
        ),
        vec![a, b],
    );
    assert!(
        runtime
            .poll_network()
            .unwrap_err()
            .to_string()
            .contains("first fails")
    );
    runtime.poll_network().unwrap();
    assert!(runtime.drain_effects().iter().any(
        |effect| matches!(effect, HostEffect::DebugLog { message } if message == "second retained")
    ));
}

#[test]
fn networking_is_disabled_by_default_and_invalid_bounds_fail_at_load() {
    let package = DriverPackage::from_xml("<devicedata><config><script><![CDATA[C4:CreateNetworkConnection(6001, '127.0.0.1'); function OnDriverLateInit() C4:NetConnect(6001, 80) end]]></script></config></devicedata>", PackageLimits::default()).unwrap();
    let runtime = DriverRuntime::new(&package, RuntimeConfig::default()).unwrap();
    assert!(
        runtime
            .lifecycle("OnDriverLateInit")
            .unwrap_err()
            .to_string()
            .contains("not enabled")
    );
    let result = DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(NetworkConfig {
                max_callbacks_per_poll: 0,
                ..NetworkConfig::default()
            }),
            ..RuntimeConfig::default()
        },
    );
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("invalid network bounds")
    );
}

fn tls_identity(
    ip: &str,
) -> (
    openssl::pkey::PKey<openssl::pkey::Private>,
    openssl::x509::X509,
) {
    use openssl::{
        asn1::Asn1Time,
        bn::BigNum,
        hash::MessageDigest,
        pkey::PKey,
        rsa::Rsa,
        x509::{
            X509, X509NameBuilder,
            extension::{BasicConstraints, KeyUsage, SubjectAlternativeName},
        },
    };
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "OpenControl synthetic loopback")
        .unwrap();
    let name = name.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_version(2).unwrap();
    certificate
        .set_serial_number(&BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap())
        .unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    certificate
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    certificate
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    certificate
        .append_extension(BasicConstraints::new().critical().ca().build().unwrap())
        .unwrap();
    certificate
        .append_extension(
            KeyUsage::new()
                .digital_signature()
                .key_encipherment()
                .key_cert_sign()
                .build()
                .unwrap(),
        )
        .unwrap();
    let names = SubjectAlternativeName::new()
        .ip(ip)
        .build(&certificate.x509v3_context(None, None))
        .unwrap();
    certificate.append_extension(names).unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    (key, certificate.build())
}

#[test]
fn tls_verifies_provisioned_ca_and_ip_then_delivers_binary_data() {
    use openssl::ssl::{SslAcceptor, SslMethod};
    let (key, certificate) = tls_identity("127.0.0.1");
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    acceptor.set_private_key(&key).unwrap();
    acceptor.set_certificate(&certificate).unwrap();
    let acceptor = acceptor.build();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut stream = acceptor.accept(socket).unwrap();
        let mut buffer = [0; 3];
        stream.read_exact(&mut buffer).unwrap();
        assert_eq!(&buffer, b"x\0y");
        stream.write_all(b"tls\0ok").unwrap();
    });
    let directory = std::env::temp_dir().join(format!(
        "opencontrol-driver-tls-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let ca = directory.join("ca.pem");
    std::fs::write(&ca, certificate.to_pem().unwrap()).unwrap();
    let package = DriverPackage::from_xml(&format!(r#"<devicedata><config><script><![CDATA[
        C4:CreateNetworkConnection(6001, '127.0.0.1', 'SSL')
        function OnConnectionStatusChanged(binding, port, status)
            if status == 'ONLINE' then C4:SendToNetwork(binding, port, 'x' .. string.char(0) .. 'y') end
        end
        function ReceivedFromNetwork(binding, port, data)
            assert(data == 'tls' .. string.char(0) .. 'ok'); print('tls received')
        end
        function OnDriverLateInit() C4:NetConnect(6001, {port}) end
    ]]></script></config></devicedata>"#, port = endpoint.port()), PackageLimits::default()).unwrap();
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(NetworkConfig {
                allowed_endpoints: vec![endpoint],
                tls_ca_file: Some(ca),
                connect_timeout_ms: 2000,
                ..NetworkConfig::default()
            }),
            ..RuntimeConfig::default()
        },
    )
    .unwrap();
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "tls received");
    server.join().unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn tls_rejects_trusted_certificate_for_a_different_ip() {
    use openssl::ssl::{SslAcceptor, SslMethod};
    let (key, certificate) = tls_identity("127.0.0.2");
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    acceptor.set_private_key(&key).unwrap();
    acceptor.set_certificate(&certificate).unwrap();
    let acceptor = acceptor.build();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        assert!(acceptor.accept(socket).is_err());
    });
    let directory = std::env::temp_dir().join(format!(
        "opencontrol-driver-tls-wrong-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let ca = directory.join("ca.pem");
    std::fs::write(&ca, certificate.to_pem().unwrap()).unwrap();
    let package = DriverPackage::from_xml(&format!("<devicedata><config><script><![CDATA[C4:CreateNetworkConnection(6001, '127.0.0.1', 'SSL'); function OnDriverLateInit() C4:NetConnect(6001, {}) end]]></script></config></devicedata>", endpoint.port()), PackageLimits::default()).unwrap();
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(NetworkConfig {
                allowed_endpoints: vec![endpoint],
                tls_ca_file: Some(ca),
                connect_timeout_ms: 2000,
                ..NetworkConfig::default()
            }),
            ..RuntimeConfig::default()
        },
    )
    .unwrap();
    assert!(
        runtime
            .lifecycle("OnDriverLateInit")
            .unwrap_err()
            .to_string()
            .contains("network connection failed")
    );
    server.join().unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

fn read_http_request(socket: &mut impl Read) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut byte = [0; 1];
    while !bytes.ends_with(b"\r\n\r\n") {
        socket.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        assert!(bytes.len() < 32 << 10);
    }
    bytes
}

#[test]
fn http_get_callback_receives_binary_chunked_body_and_invalidates_ticket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let request = read_http_request(&mut socket);
        assert!(request.starts_with(b"GET /probe?q=1 HTTP/1.1\r\n"));
        assert!(
            request
                .windows(b"X-Probe: yes\r\n".len())
                .any(|value| value == b"X-Probe: yes\r\n")
        );
        socket.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-Result: yes\r\n\r\n3\r\na\0b\r\n0\r\n\r\n").unwrap();
    });
    let runtime = runtime(
        &format!(
            r#"
        function OnDriverLateInit()
            ticket = C4:urlGet('http://{endpoint}/probe?q=1', {{['X-Probe'] = 'yes'}}, true,
                function(id, data, code, headers, failure)
                    assert(id == ticket and data == 'a' .. string.char(0) .. 'b' and code == 200)
                    assert(headers['X-Result'] == 'yes' and failure == nil)
                    assert(#C4:urlGetTickets() == 0 and C4:urlCancel(id) == false)
                    print('http get done')
                end)
            assert(#C4:urlGetTickets() == 1)
        end
    "#
        ),
        vec![endpoint],
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "http get done");
    server.join().unwrap();
}

#[test]
fn http_post_uses_received_async_and_preserves_error_status_when_requested() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let request = read_http_request(&mut socket);
        assert!(request.starts_with(b"POST /post HTTP/1.1\r\n"));
        assert!(
            request
                .windows(b"Content-Length: 3\r\n".len())
                .any(|value| value == b"Content-Length: 3\r\n")
        );
        let mut body = [0; 3];
        socket.read_exact(&mut body).unwrap();
        assert_eq!(&body, b"p\0q");
        socket
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 3\r\n\r\nno!")
            .unwrap();
    });
    let runtime = runtime(
        &format!(
            r#"
        function ReceivedAsync(id, data, code, headers, failure)
            assert(id == ticket and data == 'no!' and code == 403 and failure == nil)
            print('http post done')
        end
        function OnDriverLateInit()
            ticket = C4:urlPost('http://{endpoint}/post', 'p' .. string.char(0) .. 'q', {{}}, false)
        end
    "#
        ),
        vec![endpoint],
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "http post done");
    server.join().unwrap();
}

#[test]
fn http_cancel_closes_socket_suppresses_callback_and_reaps_transfer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        read_http_request(&mut socket);
        send.send(()).unwrap();
        let mut byte = [0; 1];
        assert_eq!(socket.read(&mut byte).unwrap(), 0);
    });
    let runtime = runtime(
        &format!(
            r#"
        function ReceivedAsync() error('canceled callback invoked') end
        function OnDriverLateInit() ticket = C4:urlGet('http://{endpoint}/slow') end
        function ExecuteCommand(command, params)
            assert(C4:urlCancel(ticket) == true and C4:urlCancel(ticket) == false)
            assert(#C4:urlGetTickets() == 0)
        end
    "#
        ),
        vec![endpoint],
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    receive.recv_timeout(Duration::from_secs(3)).unwrap();
    runtime.execute_command("cancel", &BTreeMap::new()).unwrap();
    server.join().unwrap();
    for _ in 0..10 {
        runtime.poll_network().unwrap();
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn http_rejects_header_injection_and_reports_oversized_responses() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        read_http_request(&mut socket);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 65537\r\n\r\n")
            .unwrap();
    });
    let runtime = runtime(
        &format!(
            r#"
        function ExecuteCommand(command, params)
            C4:urlGet('http://{endpoint}/', {{['X-Injection'] = 'good\r\nBad: yes'}})
        end
        function ReceivedAsync(id, data, code, headers, failure)
            assert(code == 0 and data == '' and string.find(failure, 'body limit'))
            print('http limit done')
        end
        function OnDriverLateInit() C4:urlGet('http://{endpoint}/large') end
    "#
        ),
        vec![endpoint],
    );
    assert!(
        runtime
            .execute_command("injection", &BTreeMap::new())
            .unwrap_err()
            .to_string()
            .contains("invalid HTTP request header")
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "http limit done");
    server.join().unwrap();
}

#[test]
fn https_uses_verified_tls_and_delivers_http_completion() {
    use openssl::ssl::{SslAcceptor, SslMethod};
    let (key, certificate) = tls_identity("127.0.0.1");
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    acceptor.set_private_key(&key).unwrap();
    acceptor.set_certificate(&certificate).unwrap();
    let acceptor = acceptor.build();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut stream = acceptor.accept(socket).unwrap();
        let request = read_http_request(&mut stream);
        assert!(request.starts_with(b"GET /secure HTTP/1.1\r\n"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nyes")
            .unwrap();
    });
    let directory = std::env::temp_dir().join(format!(
        "opencontrol-driver-https-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let ca = directory.join("ca.pem");
    std::fs::write(&ca, certificate.to_pem().unwrap()).unwrap();
    let package = DriverPackage::from_xml(
        &format!(
            r#"<devicedata><config><script><![CDATA[
        function ReceivedAsync(id, data, code, headers, failure)
            assert(code == 200 and data == 'yes' and failure == nil); print('https done')
        end
        function OnDriverLateInit() C4:urlGet('https://{endpoint}/secure') end
    ]]></script></config></devicedata>"#
        ),
        PackageLimits::default(),
    )
    .unwrap();
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(NetworkConfig {
                allowed_endpoints: vec![endpoint],
                tls_ca_file: Some(ca),
                connect_timeout_ms: 2000,
                ..NetworkConfig::default()
            }),
            ..RuntimeConfig::default()
        },
    )
    .unwrap();
    runtime.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&runtime, "https done");
    server.join().unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}
