use c4_drivers::{
    DriverPackage, DriverRuntime, HostEffect, NetworkConfig, PackageLimits, RuntimeConfig,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpListener},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn runtime(script: &str, endpoints: Vec<SocketAddr>) -> DriverRuntime {
    runtime_config(
        script,
        NetworkConfig {
            allowed_endpoints: endpoints,
            ..Default::default()
        },
    )
}

fn runtime_config(script: &str, config: NetworkConfig) -> DriverRuntime {
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{script}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(
        &package,
        RuntimeConfig {
            network: Some(config),
            ..Default::default()
        },
    )
    .unwrap()
}

fn poll_until(runtime: &DriverRuntime, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        runtime.poll_network().unwrap();
        if runtime.drain_effects().iter().any(
            |effect| matches!(effect, HostEffect::DebugLog { message: found } if found == message),
        ) {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    panic!("missing TCP client callback {message}");
}

#[test]
fn tcp_client_binary_writes_delimiters_addresses_and_reentrant_read_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut request = [0; 5];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"hi\0go");
        socket.write_all(b"abc\r").unwrap();
        thread::sleep(Duration::from_millis(10));
        socket.write_all(b"\ndef\0ghi").unwrap();
        socket.shutdown(Shutdown::Write).unwrap();
    });
    let vm = runtime(
        &format!(
            r#"
        reads=0; wrote=false
        client=C4:CreateTCPClient()
          :OnResolve(function(self,endpoints,choose)
            assert(self==client and #endpoints==1 and endpoints[1].ip=='127.0.0.1' and endpoints[1].port=={port})
            choose(1);return 0
          end)
          :OnConnect(function(self)
            assert(self==client and self:GetRemoteAddress().port=={port} and self:GetLocalAddress().port>0)
            assert(self:Option('nodelay',false)==self)
            self:Write('hi'..string.char(0)..'go'):ReadUntil('\r\n')
          end)
          :OnWrite(function(self) assert(self==client);wrote=true end)
          :OnRead(function(self,data)
            reads=reads+1
            if reads==1 then assert(data=='abc\r\n');self:ReadUpTo(4)
            elseif reads==2 then assert(data=='def'..string.char(0));self:ReadAtLeast(3)
            else assert(reads==3 and data=='ghi');self:ReadUntil('\n') end
          end)
          :OnDisconnect(function(self,code,message) assert(code==0 and reads==3 and wrote);print('tcp complete') end)
          :OnError(function(self,code,message,operation) error(operation..': '..message) end)
        function OnDriverLateInit() assert(client:Connect('127.0.0.1',{port})==client) end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&vm, "tcp complete");
    server.join().unwrap();
}

#[test]
fn tcp_client_byte_set_reads_and_flush_close_suppress_write_callback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        socket.write_all(b"abcX1234Y").unwrap();
        let mut reply = [0; 3];
        socket.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"bye");
        let mut end = [0];
        assert_eq!(socket.read(&mut end).unwrap(), 0);
    });
    let vm = runtime(
        &format!(
            r#"
        reads=0;writes=0
        client=C4:CreateTCPClient():OnConnect(function(self) self:ReadUntilOneOf('X') end)
          :OnRead(function(self,data)
            reads=reads+1
            if reads==1 then assert(data=='abcX');self:ReadUntilOneNotOf('0123456789')
            else assert(reads==2 and data=='1234Y');self:Write('bye');self:Close(true) end
          end)
          :OnWrite(function(self) writes=writes+1 end)
          :OnDisconnect(function(self,code) assert(code==0 and reads==2 and writes==0);print('flushed') end)
        function OnDriverLateInit() client:Connect('!loopback',{port}) end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&vm, "flushed");
    server.join().unwrap();
}

#[test]
fn tcp_client_pending_cancel_and_destination_rejection_never_connect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let vm = runtime(
        &format!(
            r#"
        errors=0
        client=C4:CreateTCPClient():OnConnect(function() error('unexpected connection') end)
          :OnError(function(self,code,message,operation)
            errors=errors+1;assert(operation=='connect')
            if errors==1 then assert(code==125)
            else assert(errors==2 and code==22);print('canceled and denied') end
          end)
        function OnDriverLateInit()
          assert(client:Connect('127.0.0.1',{port})==client);client:Close()
        end
        function ExecuteCommand()
          assert(client:Connect('127.0.0.2',{port})==nil)
        end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    vm.poll_network().unwrap();
    vm.execute_command("denied", &BTreeMap::new()).unwrap();
    poll_until(&vm, "canceled and denied");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn tcp_client_runtime_drop_releases_idle_socket_after_async_callback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let (closed_send, closed_receive) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut data = [0];
        closed_send.send(socket.read(&mut data).unwrap()).unwrap();
    });
    let vm = runtime(
        &format!(
            r#"
        function OnDriverLateInit()
          C4:CreateTCPClient():OnConnect(function(self) print('orphan connected') end):Connect('127.0.0.1',{port})
        end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    poll_until(&vm, "orphan connected");
    drop(vm);
    assert_eq!(
        closed_receive.recv_timeout(Duration::from_secs(4)).unwrap(),
        0
    );
    server.join().unwrap();
}

#[test]
fn tcp_client_read_bounds_callback_failure_and_pending_operation_survive() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.write_all(b"data").unwrap();
        thread::sleep(Duration::from_millis(100));
    });
    let vm = runtime_config(
        &format!(
            r#"
        calls=0
        client=C4:CreateTCPClient():OnConnect(function(self)
          assert(self:ReadAtLeast(9)==nil)
          assert(self:Write('123456789')==nil)
          assert(self:ReadUpTo(4)==self)
        end):OnError(function(self,code,message,operation)
          calls=calls+1
          if calls==1 then error('expected callback failure') end
          assert(calls==2 and operation=='write')
        end):OnRead(function(self,data) assert(calls==2 and data=='data');print('recovered') end)
        function OnDriverLateInit() client:Connect('127.0.0.1',{port}) end
    "#,
            port = endpoint.port()
        ),
        NetworkConfig {
            allowed_endpoints: vec![endpoint],
            max_pending_bytes: 8,
            max_callback_bytes: 8,
            ..Default::default()
        },
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    let failure = vm.poll_network().unwrap_err();
    assert!(failure.to_string().contains("expected callback failure"));
    poll_until(&vm, "recovered");
    server.join().unwrap();
}

#[test]
fn tcp_client_disabled_default_and_resolver_error_leave_no_hanging_connect() {
    let package = DriverPackage::from_xml(
        "<devicedata><config><script>C4:CreateTCPClient()</script></config></devicedata>",
        PackageLimits::default(),
    )
    .unwrap();
    assert!(
        DriverRuntime::new(&package, RuntimeConfig::default())
            .err()
            .unwrap()
            .to_string()
            .contains("networking is not enabled")
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let vm = runtime(
        &format!(
            r#"
        client=C4:CreateTCPClient():OnResolve(function() error('resolver failure') end)
          :OnError(function(self,code,message,operation) assert(code==22 and operation=='connect');print('resolver cleaned') end)
        function OnDriverLateInit() client:Connect('127.0.0.1',{port}) end
        function ExecuteCommand() client:Close();client:OnResolve(function() return 0 end);assert(client:Connect('127.0.0.1',{port})==client) end
    "#,
            port = endpoint.port()
        ),
        vec![endpoint],
    );
    vm.lifecycle("OnDriverLateInit").unwrap();
    assert!(
        vm.poll_network()
            .unwrap_err()
            .to_string()
            .contains("resolver failure")
    );
    poll_until(&vm, "resolver cleaned");
    vm.execute_command("retry", &BTreeMap::new()).unwrap();
    poll_until(&vm, "resolver cleaned");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
