//! Explicitly provisioned, bounded DriverWorks socket connections.
//!
//! Signatures follow the published pre-4.0 DriverWorks network interface.
//! Timing, queue limits, IP-only addressing and failure errors are local policy;
//! this module does not claim native error/timing equivalence. No network access
//! is enabled until a caller supplies an endpoint allowlist.
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, UdpSocket},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use mlua::{Lua, Table, Value};
use openssl::ssl::{SslConnector, SslMethod, SslStream, SslVersion};
use serde::{Deserialize, Serialize};

/// A finite set of destinations is provisioned by the application, never Lua.
/// DNS resolution, multicast and broadcast are deliberately separate features.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub allowed_endpoints: Vec<SocketAddr>,
    /// Explicit bind addresses for legacy server sockets. Port zero authorizes
    /// an ephemeral listener on that address, not an arbitrary fixed port.
    pub allowed_listeners: Vec<SocketAddr>,
    pub max_servers: usize,
    pub max_server_clients: usize,
    pub connect_timeout_ms: u64,
    pub max_connections: usize,
    pub max_pending_bytes: usize,
    pub max_callback_bytes: usize,
    pub max_callbacks_per_poll: usize,
    /// Extra trust anchors for SSL bindings. Verification cannot be disabled.
    pub tls_ca_file: Option<PathBuf>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            allowed_endpoints: Vec::new(),
            allowed_listeners: Vec::new(),
            max_servers: 8,
            max_server_clients: 32,
            connect_timeout_ms: 500,
            max_connections: 32,
            max_pending_bytes: 64 << 10,
            max_callback_bytes: 16 << 10,
            max_callbacks_per_poll: 64,
            tls_ca_file: None,
        }
    }
}

impl NetworkConfig {
    pub(crate) fn validate(&self) -> mlua::Result<()> {
        if self.allowed_endpoints.len() > 1024
            || self.allowed_listeners.len() > 128
            || !(1..=32).contains(&self.max_servers)
            || !(1..=128).contains(&self.max_server_clients)
            || !(1..=5_000).contains(&self.connect_timeout_ms)
            || !(1..=128).contains(&self.max_connections)
            || !(1..=1 << 20).contains(&self.max_pending_bytes)
            || !(1..=64 << 10).contains(&self.max_callback_bytes)
            || !(1..=1024).contains(&self.max_callbacks_per_poll)
        {
            return Err(error("invalid network bounds"));
        }
        if self.allowed_endpoints.iter().any(|endpoint| {
            endpoint.port() == 0
                || endpoint.ip().is_unspecified()
                || endpoint.ip().is_multicast()
                || endpoint.ip() == IpAddr::V4(std::net::Ipv4Addr::BROADCAST)
        }) {
            return Err(error("invalid network endpoint allowlist"));
        }
        if self.allowed_listeners.iter().any(|endpoint| {
            endpoint.ip().is_multicast()
                || endpoint.ip() == IpAddr::V4(std::net::Ipv4Addr::BROADCAST)
        }) {
            return Err(error("invalid server listener allowlist"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Tcp,
    Udp,
    Tls,
}

impl Kind {
    fn parse(value: &str) -> mlua::Result<Self> {
        match value {
            "TCP" => Ok(Self::Tcp),
            "UDP" => Ok(Self::Udp),
            "SSL" => Ok(Self::Tls),
            _ => Err(error("unsupported network connection type")),
        }
    }
}

struct Definition {
    address: IpAddr,
    kind: Kind,
}

enum Socket {
    Tcp(TcpStream),
    Udp(UdpSocket),
    Tls(SslStream<TcpStream>),
}

impl Socket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(socket) => socket.read(bytes),
            Self::Udp(socket) => socket.recv(bytes),
            Self::Tls(socket) => socket.read(bytes),
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(socket) => socket.write(bytes),
            Self::Udp(socket) => socket.send(bytes),
            Self::Tls(socket) => socket.write(bytes),
        }
    }
}

struct Connection {
    socket: Socket,
    datagram: bool,
    pending: VecDeque<Vec<u8>>,
    offset: usize,
    pending_bytes: usize,
}

enum Event {
    Status(u32, u16, &'static str),
    Data(u32, u16, Vec<u8>),
}

pub(crate) struct NetworkStore {
    http: Rc<RefCell<crate::http::HttpStore>>,
    servers: Rc<RefCell<crate::network_server::ServerStore>>,
    tcp_clients: Rc<RefCell<crate::tcp_client::ClientStore>>,
    config: Option<NetworkConfig>,
    definitions: BTreeMap<u32, Definition>,
    connections: BTreeMap<(u32, u16), Connection>,
    events: VecDeque<Event>,
}

fn error(message: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

fn address(value: &str) -> mlua::Result<IpAddr> {
    value
        .parse()
        .map_err(|_| error("network bindings currently require a numeric IP address"))
}

impl NetworkStore {
    fn event_capacity(&self) -> usize {
        self.config
            .as_ref()
            .map_or(128, |config| config.max_connections * 4)
    }

    fn reserve_event(&self) -> mlua::Result<()> {
        if self.events.len() >= self.event_capacity() {
            return Err(error("network callback queue limit exceeded"));
        }
        Ok(())
    }

    fn connect(&mut self, binding: u32, port: u16, kind: Option<&str>) -> mlua::Result<()> {
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| error("driver networking is not enabled"))?;
        let definition = self
            .definitions
            .get(&binding)
            .ok_or_else(|| error("unknown network binding"))?;
        let endpoint = SocketAddr::new(definition.address, port);
        if !config.allowed_endpoints.contains(&endpoint) {
            return Err(error("network destination is not provisioned"));
        }
        let kind = kind.map_or(Ok(definition.kind), Kind::parse)?;
        if self.connections.contains_key(&(binding, port)) {
            return Ok(());
        }
        if self.connections.len() >= config.max_connections {
            return Err(error("network connection count limit exceeded"));
        }
        self.reserve_event()?;
        let socket = (|| -> Result<Socket, String> {
            if kind == Kind::Udp {
                let socket = UdpSocket::bind(if endpoint.is_ipv4() {
                    "0.0.0.0:0"
                } else {
                    "[::]:0"
                })
                .map_err(|e| e.to_string())?;
                socket.connect(endpoint).map_err(|e| e.to_string())?;
                socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                return Ok(Socket::Udp(socket));
            }
            let timeout = Duration::from_millis(config.connect_timeout_ms);
            let socket =
                TcpStream::connect_timeout(&endpoint, timeout).map_err(|e| e.to_string())?;
            socket
                .set_read_timeout(Some(timeout))
                .map_err(|e| e.to_string())?;
            socket
                .set_write_timeout(Some(timeout))
                .map_err(|e| e.to_string())?;
            socket.set_nodelay(true).map_err(|e| e.to_string())?;
            if kind == Kind::Tls {
                let mut connector =
                    SslConnector::builder(SslMethod::tls_client()).map_err(|e| e.to_string())?;
                connector
                    .set_min_proto_version(Some(SslVersion::TLS1_2))
                    .map_err(|e| e.to_string())?;
                if let Some(ca) = &config.tls_ca_file {
                    connector.set_ca_file(ca).map_err(|e| e.to_string())?;
                }
                let stream = connector
                    .build()
                    .connect(&definition.address.to_string(), socket)
                    .map_err(|e| e.to_string())?;
                stream
                    .get_ref()
                    .set_nonblocking(true)
                    .map_err(|e| e.to_string())?;
                Ok(Socket::Tls(stream))
            } else {
                socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                Ok(Socket::Tcp(socket))
            }
        })();
        match socket {
            Ok(socket) => {
                self.connections.insert(
                    (binding, port),
                    Connection {
                        socket,
                        datagram: kind == Kind::Udp,
                        pending: VecDeque::new(),
                        offset: 0,
                        pending_bytes: 0,
                    },
                );
                self.events
                    .push_back(Event::Status(binding, port, "ONLINE"));
                Ok(())
            }
            Err(reason) => {
                self.events
                    .push_back(Event::Status(binding, port, "OFFLINE"));
                Err(error(format!("network connection failed: {reason}")))
            }
        }
    }

    fn disconnect(&mut self, binding: u32, port: u16) -> mlua::Result<()> {
        if self.connections.contains_key(&(binding, port)) {
            self.reserve_event()?;
            self.connections.remove(&(binding, port));
            self.events
                .push_back(Event::Status(binding, port, "OFFLINE"));
        }
        Ok(())
    }

    fn collect(&mut self) -> Vec<Event> {
        let Some(config) = &self.config else {
            return self.events.drain(..).collect();
        };
        let max = config.max_callbacks_per_poll;
        let mut events = self
            .events
            .drain(..self.events.len().min(max))
            .collect::<Vec<_>>();
        // Read a whole UDP datagram to detect oversize packets rather than
        // silently delivering a truncated datagram as a successful receive.
        let mut buffer = vec![0; config.max_callback_bytes.max(65_536)];
        let mut closed = Vec::new();
        for (&(binding, port), connection) in &mut self.connections {
            if events.len() >= max {
                break;
            }
            let mut failed = false;
            // Bound write syscalls as well as memory. Preserve partial TCP
            // writes; UDP sends are individual datagrams, including empty ones.
            for _ in 0..16 {
                let Some(front) = connection.pending.front() else {
                    break;
                };
                match connection.socket.write(&front[connection.offset..]) {
                    Ok(count) if count > 0 || (connection.datagram && front.is_empty()) => {
                        connection.offset += count;
                        connection.pending_bytes -= count;
                        if connection.datagram && connection.offset != front.len() {
                            failed = true;
                            break;
                        }
                        if connection.offset == front.len() {
                            connection.pending.pop_front();
                            connection.offset = 0;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    _ => {
                        failed = true;
                        break;
                    }
                }
            }
            if !failed {
                let capacity = if connection.datagram {
                    buffer.len()
                } else {
                    config.max_callback_bytes
                };
                match connection.socket.read(&mut buffer[..capacity]) {
                    Ok(0) if !connection.datagram => failed = true,
                    Ok(count) if count > config.max_callback_bytes => failed = true,
                    Ok(count) => events.push(Event::Data(binding, port, buffer[..count].to_vec())),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => failed = true,
                }
            }
            if failed {
                closed.push((binding, port));
                events.push(Event::Status(binding, port, "OFFLINE"));
            }
        }
        for endpoint in closed {
            self.connections.remove(&endpoint);
        }
        events
    }
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    config: Option<&NetworkConfig>,
) -> mlua::Result<Rc<RefCell<NetworkStore>>> {
    if let Some(config) = config {
        config.validate()?;
    }
    let store = Rc::new(RefCell::new(NetworkStore {
        http: crate::http::install(lua, c4, config)?,
        servers: crate::network_server::install(lua, c4, config)?,
        tcp_clients: crate::tcp_client::install(lua, c4, config)?,
        config: config.cloned(),
        definitions: BTreeMap::new(),
        connections: BTreeMap::new(),
        events: VecDeque::new(),
    }));
    let create = store.clone();
    c4.set(
        "CreateNetworkConnection",
        lua.create_function(
            move |_, (_this, binding, ip, kind): (Table, u32, String, Option<String>)| {
                if !(6000..=6999).contains(&binding) {
                    return Err(error("network binding must be in range 6000..6999"));
                }
                let mut store = create.borrow_mut();
                if store.definitions.contains_key(&binding) {
                    return Err(error("network binding is already defined"));
                }
                let max = store
                    .config
                    .as_ref()
                    .map_or(32, |config| config.max_connections);
                if store.definitions.len() >= max {
                    return Err(error("network binding count limit exceeded"));
                }
                store.definitions.insert(
                    binding,
                    Definition {
                        address: address(&ip)?,
                        kind: Kind::parse(kind.as_deref().unwrap_or("TCP"))?,
                    },
                );
                Ok(())
            },
        )?,
    )?;
    let get = store.clone();
    c4.set(
        "GetBindingAddress",
        lua.create_function(move |_, (_this, binding): (Table, u32)| {
            Ok(get
                .borrow()
                .definitions
                .get(&binding)
                .map(|definition| definition.address.to_string()))
        })?,
    )?;
    let set = store.clone();
    c4.set(
        "SetBindingAddress",
        lua.create_function(move |_, (_this, binding, ip): (Table, u32, String)| {
            let ip = address(&ip)?;
            let mut store = set.borrow_mut();
            if store.connections.keys().any(|(id, _)| *id == binding) {
                return Err(error(
                    "disconnect all binding ports before changing address",
                ));
            }
            store
                .definitions
                .get_mut(&binding)
                .ok_or_else(|| error("unknown network binding"))?
                .address = ip;
            Ok(())
        })?,
    )?;
    let connect = store.clone();
    c4.set(
        "NetConnect",
        lua.create_function(
            move |_,
                  (_this, binding, port, kind, _suppress_events): (
                Table,
                u32,
                u16,
                Option<String>,
                Option<bool>,
            )| { connect.borrow_mut().connect(binding, port, kind.as_deref()) },
        )?,
    )?;
    let disconnect = store.clone();
    c4.set(
        "NetDisconnect",
        lua.create_function(move |_, (_this, binding, port): (Table, u32, u16)| {
            disconnect.borrow_mut().disconnect(binding, port)
        })?,
    )?;
    let send = store.clone();
    c4.set(
        "SendToNetwork",
        lua.create_function(
            move |_, (_this, binding, port, bytes): (Table, u32, u16, mlua::String)| {
                let mut store = send.borrow_mut();
                let max = store
                    .config
                    .as_ref()
                    .ok_or_else(|| error("driver networking is not enabled"))?
                    .max_pending_bytes;
                let connection = store
                    .connections
                    .get_mut(&(binding, port))
                    .ok_or_else(|| error("network connection is not online"))?;
                let bytes = bytes.as_bytes();
                if connection.pending_bytes.saturating_add(bytes.len()) > max
                    || connection.pending.len() >= 1024
                    || (connection.datagram && bytes.len() > 65_507)
                {
                    return Err(error("network send queue limit exceeded"));
                }
                if !bytes.is_empty() || connection.datagram {
                    connection.pending_bytes += bytes.len();
                    connection.pending.push_back(bytes.to_vec());
                }
                Ok(())
            },
        )?,
    )?;
    Ok(store)
}

/// Callbacks run after releasing every socket/store borrow so Lua may send,
/// disconnect or reconnect from inside a callback. Callback exceptions are
/// returned with remaining events preserved for the next poll.
pub(crate) fn poll(lua: &Lua, store: &Rc<RefCell<NetworkStore>>) -> mlua::Result<u32> {
    let mut events = store.borrow_mut().collect().into_iter();
    let mut callbacks = 0;
    while let Some(event) = events.next() {
        let result = match event {
            Event::Status(binding, port, status) => {
                invoke(lua, "OnConnectionStatusChanged", (binding, port, status))
            }
            Event::Data(binding, port, data) => lua
                .create_string(data)
                .and_then(|data| invoke(lua, "ReceivedFromNetwork", (binding, port, data))),
        };
        match result {
            Ok(invoked) => callbacks += u32::from(invoked),
            Err(error) => {
                let mut store = store.borrow_mut();
                let mut remaining: VecDeque<_> = events.collect();
                remaining.append(&mut store.events);
                store.events = remaining;
                return Err(error);
            }
        }
    }
    let http = store.borrow().http.clone();
    let servers = store.borrow().servers.clone();
    let tcp_clients = store.borrow().tcp_clients.clone();
    Ok(callbacks
        + crate::http::poll(lua, &http)?
        + crate::network_server::poll(lua, &servers)?
        + crate::tcp_client::poll(lua, &tcp_clients)?)
}

pub(crate) fn shutdown(store: &Rc<RefCell<NetworkStore>>) {
    let mut store = store.borrow_mut();
    store.connections.clear();
    store.events.clear();
    crate::http::shutdown(&store.http);
    crate::network_server::shutdown(&store.servers);
    crate::tcp_client::shutdown(&store.tcp_clients);
}

fn invoke(lua: &Lua, name: &str, args: impl mlua::IntoLuaMulti) -> mlua::Result<bool> {
    match lua.globals().get::<Value>(name)? {
        Value::Nil => Ok(false),
        Value::Function(callback) => {
            callback.call::<()>(args)?;
            Ok(true)
        }
        _ => Err(error(format!("{name} is not a function"))),
    }
}
