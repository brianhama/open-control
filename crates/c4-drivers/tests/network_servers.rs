use c4_drivers::{
    DriverPackage, DriverRuntime, HostEffect, NetworkConfig, PackageLimits, RuntimeConfig,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

fn runtime(script: &str, config: Option<NetworkConfig>) -> DriverRuntime {
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{script}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: config,
            ..RuntimeConfig::default()
        },
    )
    .unwrap()
}

fn allowed() -> NetworkConfig {
    NetworkConfig {
        allowed_listeners: vec!["127.0.0.1:0".parse().unwrap()],
        ..NetworkConfig::default()
    }
}

fn drain(vm: &DriverRuntime, messages: &mut Vec<String>) {
    messages.extend(
        vm.drain_effects()
            .into_iter()
            .filter_map(|effect| match effect {
                HostEffect::DebugLog { message } => Some(message),
                _ => None,
            }),
    );
}

fn until(vm: &DriverRuntime, messages: &mut Vec<String>, done: impl Fn(&[String]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        vm.poll_network().unwrap();
        drain(vm, messages);
        if done(messages) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "missing callback; observed {messages:?}"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn listen(vm: &DriverRuntime, messages: &mut Vec<String>) -> SocketAddr {
    vm.lifecycle("OnDriverLateInit").unwrap();
    until(vm, messages, |values| {
        values.iter().any(|v| v.starts_with("listen:"))
    });
    let port = messages
        .iter()
        .find_map(|v| v.strip_prefix("listen:"))
        .unwrap()
        .parse::<u16>()
        .unwrap();
    SocketAddr::from(([127, 0, 0, 1], port))
}

#[test]
fn tcp_server_preserves_delimiters_binary_data_identifiers_and_peer_ports() {
    let vm = runtime(
        r#"
        function OnDriverLateInit() assert(C4:CreateServer(0, '\r\n', false, 'binary'..string.char(0)..'id')) end
        function OnServerStatusChanged(port,status,id)
          assert(id=='binary'..string.char(0)..'id')
          if status=='ONLINE' then listenPort=port;print('listen:'..port) else print('server offline') end
        end
        function ExecuteCommand(command,params) expectedPeer=tonumber(params.PORT) end
        function OnServerConnectionStatusChanged(handle,port,status,address,id)
          assert(port==listenPort and address=='127.0.0.1' and id=='binary'..string.char(0)..'id')
          if status=='ONLINE' then current=handle;print('online') else assert(status=='OFFLINE');print('client offline') end
        end
        count=0
        function OnServerDataIn(handle,data,address,port,id)
          assert(handle==current and address=='127.0.0.1' and port==expectedPeer and id=='binary'..string.char(0)..'id')
          count=count+1
          if count==1 then assert(data=='one\r\n') else assert(count==2 and data=='two'..string.char(0)..'\r\n') end
          C4:ServerSend(handle,data);print('data:'..count)
        end
    "#,
        Some(allowed()),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut peer = TcpStream::connect(endpoint).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    vm.execute_command(
        "peer",
        &BTreeMap::from([("PORT".into(), peer.local_addr().unwrap().port().to_string())]),
    )
    .unwrap();
    peer.write_all(b"one\r").unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "online"));
    for _ in 0..3 {
        vm.poll_network().unwrap();
    }
    drain(&vm, &mut messages);
    assert!(!messages.iter().any(|m| m.starts_with("data:")));
    peer.write_all(b"\ntwo\0\r\n").unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "data:2"));
    vm.poll_network().unwrap();
    let mut echoed = [0; 11];
    peer.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"one\r\ntwo\0\r\n");
    drop(peer);
    until(&vm, &mut messages, |v| {
        v.iter().any(|m| m == "client offline")
    });
}

#[test]
fn destroying_all_servers_closes_clients_and_emits_ordered_terminal_callbacks() {
    let vm = runtime(
        r#"
      function OnDriverLateInit() assert(C4:CreateServer(0)) end
      function OnServerStatusChanged(port,status) if status=='ONLINE' then print('listen:'..port) else print('server offline') end end
      function OnServerConnectionStatusChanged(handle,port,status)
        if status=='ONLINE' then print('online:'..handle) else print('client offline:'..handle) end
      end
      function ExecuteCommand(command,params) C4:DestroyServer() end
    "#,
        Some(allowed()),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut peers = [
        TcpStream::connect(endpoint).unwrap(),
        TcpStream::connect(endpoint).unwrap(),
    ];
    until(&vm, &mut messages, |v| {
        v.iter().filter(|m| m.starts_with("online:")).count() == 2
    });
    vm.execute_command("stop", &BTreeMap::new()).unwrap();
    until(&vm, &mut messages, |v| {
        v.iter().any(|m| m == "server offline")
    });
    let terminal = messages
        .iter()
        .filter(|m| m.contains("offline"))
        .collect::<Vec<_>>();
    assert!(terminal[0].starts_with("client offline:"));
    assert!(terminal[1].starts_with("client offline:"));
    assert_eq!(terminal[2], "server offline");
    for peer in &mut peers {
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
    assert!(TcpStream::connect(endpoint).is_err());
}

#[test]
fn disabled_unprovisioned_ambiguous_and_udp_servers_fail_without_false_success() {
    runtime(
        r#"local ok,reason=C4:CreateServer(0);assert(ok==false and type(reason)=='string');C4:DestroyServer()"#,
        None,
    );
    runtime(
        r#"
      local ok,reason=C4:CreateServer(1);assert(ok==false and string.find(reason,'not provisioned'))
      ok,reason=C4:CreateServer(0,'',true);assert(ok==false and string.find(reason,'UDP'))
    "#,
        Some(allowed()),
    );
    let mut config = allowed();
    config
        .allowed_listeners
        .push("127.0.0.2:0".parse().unwrap());
    runtime(
        r#"local ok,reason=C4:CreateServer(0);assert(ok==false and string.find(reason,'ambiguous'))"#,
        Some(config),
    );
    // An occupied port returns false,error and does not replace its owner.
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap();
    let config = NetworkConfig {
        allowed_listeners: vec![address],
        ..NetworkConfig::default()
    };
    runtime(
        &format!(
            "local ok,reason=C4:CreateServer({});assert(ok==false and type(reason)=='string')",
            address.port()
        ),
        Some(config),
    );
    assert_eq!(occupied.local_addr().unwrap(), address);
}

#[test]
fn incoming_frame_and_outgoing_queue_limits_close_or_reject_atomically() {
    let mut config = allowed();
    config.max_callback_bytes = 8;
    config.max_pending_bytes = 8;
    let vm = runtime(
        r#"
      function OnDriverLateInit() assert(C4:CreateServer(0,'\n')) end
      function OnServerStatusChanged(port,status) if status=='ONLINE' then print('listen:'..port) end end
      function OnServerConnectionStatusChanged(handle,port,status)
        if status=='ONLINE' then
          current=handle;print('online')
        else print('closed') end
      end
      function ExecuteCommand(command)
        if command=='overflow' then C4:ServerSend(current,string.rep('x',9))
        else C4:ServerSend(current,'valid') end
      end
      function OnServerDataIn() error('oversized frame must not be delivered') end
    "#,
        Some(config),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut peer = TcpStream::connect(endpoint).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "online"));
    assert!(vm.execute_command("overflow", &BTreeMap::new()).is_err());
    vm.execute_command("valid", &BTreeMap::new()).unwrap();
    vm.poll_network().unwrap();
    let mut data = [0; 5];
    peer.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"valid");
    peer.write_all(b"12345678\n").unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "closed"));
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
}

#[test]
fn callback_exceptions_preserve_remaining_server_events_and_allow_reentrant_close() {
    let vm = runtime(
        r#"
      function OnDriverLateInit() assert(C4:CreateServer(0,'\n')) end
      function OnServerStatusChanged(port,status) if status=='ONLINE' then print('listen:'..port) end end
      function OnServerConnectionStatusChanged(handle,port,status) if status=='ONLINE' then print('online') else print('closed') end end
      count=0
      function OnServerDataIn(handle,data)
        count=count+1
        if count==1 then error('first callback failed') end
        assert(data=='second\n');C4:ServerCloseClient(handle);print('recovered')
      end
    "#,
        Some(allowed()),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut peer = TcpStream::connect(endpoint).unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "online"));
    peer.write_all(b"first\nsecond\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if vm.poll_network().is_err() {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
    until(&vm, &mut messages, |v| {
        v.iter().any(|m| m == "recovered") && v.iter().any(|m| m == "closed")
    });
}

#[test]
fn runtime_drop_closes_listeners_and_accepted_clients() {
    let vm = runtime(
        r#"
      function OnDriverLateInit() assert(C4:CreateServer(0)) end
      function OnServerStatusChanged(port,status) if status=='ONLINE' then print('listen:'..port) end end
      function OnServerConnectionStatusChanged(handle,port,status) if status=='ONLINE' then print('online') end end
    "#,
        Some(allowed()),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut peer = TcpStream::connect(endpoint).unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "online"));
    drop(vm);
    peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    assert!(TcpStream::connect(endpoint).is_err());
}

#[test]
fn client_and_server_capacity_limits_keep_existing_connections_usable() {
    let mut config = allowed();
    config.max_servers = 1;
    config.max_server_clients = 1;
    let vm = runtime(
        r#"
      function OnDriverLateInit()
        assert(C4:CreateServer(0))
        local ok,reason=C4:CreateServer(0);assert(ok==false and string.find(reason,'count limit'))
      end
      function OnServerStatusChanged(port,status) if status=='ONLINE' then print('listen:'..port) end end
      function OnServerConnectionStatusChanged(handle,port,status) if status=='ONLINE' then print('online') end end
      function OnServerDataIn(handle,data) C4:ServerSend(handle,data);print('echo queued') end
    "#,
        Some(config),
    );
    let mut messages = Vec::new();
    let endpoint = listen(&vm, &mut messages);
    let mut first = TcpStream::connect(endpoint).unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "online"));
    let mut excess = TcpStream::connect(endpoint).unwrap();
    excess.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        vm.poll_network().unwrap();
        match excess.read(&mut [0]) {
            Ok(0) => break,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            outcome => panic!("unexpected excess-client receive: {outcome:?}"),
        }
        assert!(Instant::now() < deadline, "excess client was not closed");
        thread::sleep(Duration::from_millis(2));
    }
    first.write_all(b"live").unwrap();
    until(&vm, &mut messages, |v| v.iter().any(|m| m == "echo queued"));
    vm.poll_network().unwrap();
    first
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let mut bytes = [0; 4];
    first.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"live");
}
