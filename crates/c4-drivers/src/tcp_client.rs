//! Documented pre-4.0 TCP client objects with explicitly provisioned numeric
//! endpoints. Native DNS, deferred resolver selection, custom read predicates
//! and complete socket-option/error/timing parity remain separate work.
#![forbid(unsafe_code)]

use crate::network::NetworkConfig;
use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataMethods, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, TcpStream},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

enum ReadRequest {
    UpTo(usize),
    AtLeast(usize),
    Until(Vec<u8>),
    OneOf(Vec<u8>),
    OneNotOf(Vec<u8>),
}

enum Event {
    Resolve(SocketAddr),
    Connected,
    Read(Vec<u8>),
    Written,
    Error(i32, String, &'static str),
    Disconnected(i32, String),
}

struct ClientState {
    id: u32,
    generation: u64,
    socket: Option<TcpStream>,
    connect: Option<SocketAddr>,
    events: VecDeque<Event>,
    incoming: Vec<u8>,
    request: Option<ReadRequest>,
    writes: VecDeque<Vec<u8>>,
    write_offset: usize,
    queued_bytes: usize,
    closing: Option<Instant>,
    nodelay: bool,
}

impl ClientState {
    fn active(&self) -> bool {
        self.connect.is_some()
            || !self.events.is_empty()
            || self.request.is_some()
            || !self.writes.is_empty()
            || self.closing.is_some()
    }

    fn clear_io(&mut self) {
        if let Some(socket) = self.socket.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        self.connect = None;
        self.request = None;
        self.incoming.clear();
        self.writes.clear();
        self.queued_bytes = 0;
        self.write_offset = 0;
        self.closing = None;
    }

    fn fail(&mut self, error: io::Error, operation: &'static str) {
        let code = error.raw_os_error().unwrap_or(5);
        let message = error.to_string();
        self.clear_io();
        self.events
            .push_back(Event::Error(code, message.clone(), operation));
        self.events.push_back(Event::Disconnected(code, message));
    }

    fn complete_read(&mut self, eof: bool) {
        let Some(request) = self.request.as_ref() else {
            return;
        };
        let length = match request {
            ReadRequest::UpTo(max) if !self.incoming.is_empty() => {
                Some(self.incoming.len().min(*max))
            }
            ReadRequest::AtLeast(min) if self.incoming.len() >= *min => Some(self.incoming.len()),
            ReadRequest::Until(needle) => self
                .incoming
                .windows(needle.len())
                .position(|window| window == needle)
                .map(|position| position + needle.len()),
            ReadRequest::OneOf(bytes) => self
                .incoming
                .iter()
                .position(|byte| bytes.contains(byte))
                .map(|position| position + 1),
            ReadRequest::OneNotOf(bytes) => self
                .incoming
                .iter()
                .position(|byte| !bytes.contains(byte))
                .map(|position| position + 1),
            _ => None,
        }
        .or_else(|| (eof && !self.incoming.is_empty()).then_some(self.incoming.len()));
        if let Some(length) = length {
            let remainder = self.incoming.split_off(length);
            let bytes = std::mem::replace(&mut self.incoming, remainder);
            self.request = None;
            self.events.push_back(Event::Read(bytes));
        }
    }

    fn drive(&mut self, config: &NetworkConfig) {
        if !self.events.is_empty() || self.connect.is_some() {
            return;
        }
        let Some(socket) = self.socket.as_mut() else {
            return;
        };
        let had_writes = !self.writes.is_empty();
        for _ in 0..16 {
            let Some(front) = self.writes.front() else {
                break;
            };
            match socket.write(&front[self.write_offset..]) {
                Ok(0) => {
                    self.fail(
                        io::Error::new(io::ErrorKind::WriteZero, "TCP peer stopped receiving"),
                        "write",
                    );
                    return;
                }
                Ok(count) => {
                    self.write_offset += count;
                    self.queued_bytes -= count;
                    if self.write_offset == front.len() {
                        self.writes.pop_front();
                        self.write_offset = 0;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.fail(error, "write");
                    return;
                }
            }
        }
        if let Some(deadline) = self.closing {
            if self.writes.is_empty() {
                self.clear_io();
                self.events.push_back(Event::Disconnected(0, String::new()));
            } else if Instant::now() >= deadline {
                self.fail(
                    io::Error::new(io::ErrorKind::TimedOut, "TCP close flush deadline exceeded"),
                    "write",
                );
            }
            return;
        }
        if had_writes && self.writes.is_empty() {
            self.events.push_back(Event::Written);
        }
        self.complete_read(false);
        if !self.events.is_empty() {
            return;
        }
        if self.request.is_none() {
            if self.incoming.is_empty() {
                let mut byte = [0];
                match self
                    .socket
                    .as_ref()
                    .expect("connected socket")
                    .peek(&mut byte)
                {
                    Ok(0) => {
                        self.clear_io();
                        self.events.push_back(Event::Disconnected(0, String::new()));
                    }
                    Err(error)
                        if !matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) =>
                    {
                        self.fail(error, "read")
                    }
                    _ => {}
                }
            }
            return;
        }
        let limit = config.max_callback_bytes.min(config.max_pending_bytes);
        let capacity = limit.saturating_sub(self.incoming.len());
        if capacity == 0 {
            self.fail(
                io::Error::new(io::ErrorKind::OutOfMemory, "TCP read buffer limit exceeded"),
                "read",
            );
            return;
        }
        let mut buffer = vec![0; capacity.min(16 * 1024)];
        let result = self
            .socket
            .as_mut()
            .expect("connected socket")
            .read(&mut buffer);
        match result {
            Ok(0) => {
                self.complete_read(true);
                self.clear_io();
                self.events.push_back(Event::Disconnected(0, String::new()));
            }
            Ok(count) => {
                self.incoming.extend_from_slice(&buffer[..count]);
                self.complete_read(false);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => self.fail(error, "read"),
        }
    }
}

pub(crate) struct ClientStore {
    config: Option<NetworkConfig>,
    clients: BTreeMap<u32, Weak<RefCell<ClientState>>>,
    /// Lua weak values preserve GC ownership when the object has no operation.
    objects: Table,
    /// Native async operations keep their object alive until their callbacks.
    leases: BTreeMap<u32, AnyUserData>,
    next: u32,
    stopped: bool,
    cursor: u32,
}

struct Client {
    state: Rc<RefCell<ClientState>>,
    store: Weak<RefCell<ClientStore>>,
}

fn error(message: &str) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

type Handles = (Rc<RefCell<ClientState>>, Rc<RefCell<ClientStore>>);
fn handles(object: &AnyUserData) -> mlua::Result<Handles> {
    let client = object.borrow::<Client>()?;
    let store = client
        .store
        .upgrade()
        .ok_or_else(|| error("TCP client host is unavailable"))?;
    if store.borrow().stopped {
        return Err(error("TCP client host is stopped"));
    }
    Ok((client.state.clone(), store))
}

fn lease(store: &Rc<RefCell<ClientStore>>, state: &Rc<RefCell<ClientState>>, object: &AnyUserData) {
    store
        .borrow_mut()
        .leases
        .insert(state.borrow().id, object.clone());
}

fn rejected(
    state: &Rc<RefCell<ClientState>>,
    store: &Rc<RefCell<ClientStore>>,
    object: &AnyUserData,
    message: &str,
    operation: &'static str,
) -> Value {
    let config = store.borrow().config.clone();
    let cap = config
        .as_ref()
        .map_or(128, |config| config.max_callbacks_per_poll.max(4));
    if state.borrow().events.len() < cap {
        state
            .borrow_mut()
            .events
            .push_back(Event::Error(22, message.into(), operation));
        lease(store, state, object);
    }
    Value::Nil
}

fn callback(object: &AnyUserData, name: &str) -> mlua::Result<Option<Function>> {
    let callbacks: Table = object.user_value()?;
    callbacks.raw_get(name)
}

fn register(
    lua: &Lua,
    object: AnyUserData,
    name: &'static str,
    function: Function,
) -> mlua::Result<AnyUserData> {
    let _: mlua::UserDataRef<Client> = object.borrow()?;
    let callbacks: Table = object.user_value()?;
    callbacks.raw_set(name, function)?;
    let _ = lua;
    Ok(object)
}

fn read_request(object: AnyUserData, request: ReadRequest) -> mlua::Result<Value> {
    let (state, store) = handles(&object)?;
    let config = store
        .borrow()
        .config
        .clone()
        .ok_or_else(|| error("driver networking is not enabled"))?;
    let limit = config.max_callback_bytes.min(config.max_pending_bytes);
    let valid = match &request {
        ReadRequest::UpTo(value) | ReadRequest::AtLeast(value) => *value > 0 && *value <= limit,
        ReadRequest::Until(bytes) | ReadRequest::OneOf(bytes) | ReadRequest::OneNotOf(bytes) => {
            !bytes.is_empty() && bytes.len() <= limit.min(4096)
        }
    };
    if !valid
        || state.borrow().socket.is_none()
        || state.borrow().request.is_some()
        || state.borrow().closing.is_some()
    {
        return Ok(rejected(
            &state,
            &store,
            &object,
            "invalid or overlapping TCP read request",
            "read",
        ));
    }
    state.borrow_mut().request = Some(request);
    lease(&store, &state, &object);
    Ok(Value::UserData(object))
}

impl UserData for Client {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_function(
            "OnConnect",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "connect", function)
            },
        );
        methods.add_function(
            "OnDisconnect",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "disconnect", function)
            },
        );
        methods.add_function(
            "OnError",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "error", function)
            },
        );
        methods.add_function(
            "OnRead",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "read", function)
            },
        );
        methods.add_function(
            "OnWrite",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "write", function)
            },
        );
        methods.add_function(
            "OnResolve",
            |lua, (object, function): (AnyUserData, Function)| {
                register(lua, object, "resolve", function)
            },
        );
        methods.add_function(
            "Connect",
            |_, (object, host, service): (AnyUserData, String, Value)| {
                let (state, store) = handles(&object)?;
                let Some(config) = store.borrow().config.clone() else {
                    return Err(error("driver networking is not enabled"));
                };
                if state.borrow().connect.is_some()
                    || state.borrow().socket.is_some()
                    || !state.borrow().events.is_empty()
                {
                    return Ok(Value::Nil);
                }
                let port = match service {
                    Value::Integer(value) => u16::try_from(value).ok(),
                    Value::Number(value)
                        if value.is_finite()
                            && value.fract() == 0.0
                            && (1.0..=65_535.0).contains(&value) =>
                    {
                        Some(value as u16)
                    }
                    Value::String(value) => value
                        .to_str()
                        .ok()
                        .and_then(|value| value.parse::<u16>().ok()),
                    _ => None,
                };
                let ip = if matches!(host.as_str(), "!loopback" | "!local") {
                    Some(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
                } else {
                    host.parse().ok()
                };
                let Some(endpoint) = ip
                    .zip(port.filter(|port| *port != 0))
                    .map(|(ip, port)| SocketAddr::new(ip, port))
                else {
                    return Ok(rejected(
                        &state,
                        &store,
                        &object,
                        "TCP client requires a numeric address and port",
                        "connect",
                    ));
                };
                if !config.allowed_endpoints.contains(&endpoint) {
                    return Ok(rejected(
                        &state,
                        &store,
                        &object,
                        "TCP client destination is not provisioned",
                        "connect",
                    ));
                }
                {
                    let mut state = state.borrow_mut();
                    state.generation = state
                        .generation
                        .checked_add(1)
                        .ok_or_else(|| error("TCP client generation exhausted"))?;
                    state.connect = Some(endpoint);
                    state.events.push_back(Event::Resolve(endpoint));
                }
                lease(&store, &state, &object);
                Ok(Value::UserData(object))
            },
        );
        methods.add_function(
            "Write",
            |_, (object, bytes): (AnyUserData, mlua::String)| {
                let (state, store) = handles(&object)?;
                let config = store
                    .borrow()
                    .config
                    .clone()
                    .ok_or_else(|| error("driver networking is not enabled"))?;
                let length = bytes.as_bytes().len();
                if state.borrow().socket.is_none()
                    || state.borrow().closing.is_some()
                    || state.borrow().queued_bytes.saturating_add(length) > config.max_pending_bytes
                    || state.borrow().writes.len() >= 1024
                {
                    return Ok(rejected(
                        &state,
                        &store,
                        &object,
                        "TCP write is offline, closing, or exceeds queue bounds",
                        "write",
                    ));
                }
                {
                    let mut state = state.borrow_mut();
                    if length != 0 {
                        state.writes.push_back(bytes.as_bytes().to_vec());
                        state.queued_bytes += length;
                    } else if !state
                        .events
                        .iter()
                        .any(|event| matches!(event, Event::Written))
                    {
                        state.events.push_back(Event::Written);
                    }
                }
                lease(&store, &state, &object);
                Ok(Value::UserData(object))
            },
        );
        methods.add_function(
            "Close",
            |_, (object, flush): (AnyUserData, Option<bool>)| {
                let (state, store) = handles(&object)?;
                let timeout = store
                    .borrow()
                    .config
                    .as_ref()
                    .map_or(500, |config| config.connect_timeout_ms);
                {
                    let mut state = state.borrow_mut();
                    let connecting = state.connect.is_some();
                    let connected = state.socket.is_some();
                    state.generation = state
                        .generation
                        .checked_add(1)
                        .ok_or_else(|| error("TCP client generation exhausted"))?;
                    state.events.clear();
                    state.request = None;
                    state.incoming.clear();
                    if flush.unwrap_or(false) && connected && !state.writes.is_empty() {
                        state.closing = Some(Instant::now() + Duration::from_millis(timeout));
                    } else {
                        state.clear_io();
                        if connecting {
                            state.events.push_back(Event::Error(
                                125,
                                "TCP connection canceled".into(),
                                "connect",
                            ));
                        } else if connected {
                            state
                                .events
                                .push_back(Event::Disconnected(0, String::new()));
                        }
                    }
                }
                if state.borrow().active() {
                    lease(&store, &state, &object);
                } else {
                    store.borrow_mut().leases.remove(&state.borrow().id);
                }
                Ok(())
            },
        );
        methods.add_function("ReadUpTo", |_, (object, count): (AnyUserData, usize)| {
            read_request(object, ReadRequest::UpTo(count))
        });
        methods.add_function("ReadAtLeast", |_, (object, count): (AnyUserData, usize)| {
            read_request(object, ReadRequest::AtLeast(count))
        });
        methods.add_function(
            "ReadUntil",
            |_, (object, bytes): (AnyUserData, mlua::String)| {
                read_request(object, ReadRequest::Until(bytes.as_bytes().to_vec()))
            },
        );
        methods.add_function(
            "ReadUntilOneOf",
            |_, (object, bytes): (AnyUserData, mlua::String)| {
                read_request(object, ReadRequest::OneOf(bytes.as_bytes().to_vec()))
            },
        );
        methods.add_function(
            "ReadUntilOneNotOf",
            |_, (object, bytes): (AnyUserData, mlua::String)| {
                read_request(object, ReadRequest::OneNotOf(bytes.as_bytes().to_vec()))
            },
        );
        methods.add_function("GetLocalAddress", |lua, object: AnyUserData| {
            let (state, _) = handles(&object)?;
            state
                .borrow()
                .socket
                .as_ref()
                .map(TcpStream::local_addr)
                .transpose()
                .map_err(mlua::Error::external)?
                .map(|address| endpoint_table(lua, address))
                .transpose()
        });
        methods.add_function("GetRemoteAddress", |lua, object: AnyUserData| {
            let (state, _) = handles(&object)?;
            state
                .borrow()
                .socket
                .as_ref()
                .map(TcpStream::peer_addr)
                .transpose()
                .map_err(mlua::Error::external)?
                .map(|address| endpoint_table(lua, address))
                .transpose()
        });
        methods.add_function(
            "Option",
            |_, (object, name, enabled): (AnyUserData, String, bool)| {
                let (state, store) = handles(&object)?;
                if name != "nodelay" {
                    return Ok(rejected(
                        &state,
                        &store,
                        &object,
                        "unsupported TCP client socket option",
                        "option",
                    ));
                }
                if let Some(socket) = &state.borrow().socket {
                    socket.set_nodelay(enabled).map_err(mlua::Error::external)?;
                }
                state.borrow_mut().nodelay = enabled;
                Ok(Value::UserData(object))
            },
        );
    }
}

fn endpoint_table(lua: &Lua, address: SocketAddr) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("ip", address.ip().to_string())?;
    table.raw_set("port", address.port())?;
    Ok(table)
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    config: Option<&NetworkConfig>,
) -> mlua::Result<Rc<RefCell<ClientStore>>> {
    let objects = lua.create_table()?;
    let metatable = lua.create_table()?;
    metatable.raw_set("__mode", "v")?;
    objects.set_metatable(Some(metatable))?;
    let store = Rc::new(RefCell::new(ClientStore {
        config: config.cloned(),
        clients: BTreeMap::new(),
        objects,
        leases: BTreeMap::new(),
        next: 1,
        stopped: false,
        cursor: 0,
    }));
    let create = store.clone();
    c4.raw_set(
        "CreateTCPClient",
        lua.create_function(move |lua, _this: Table| {
            let mut store = create.borrow_mut();
            if store.stopped {
                return Err(error("TCP client host is stopped"));
            }
            let config = store
                .config
                .as_ref()
                .ok_or_else(|| error("driver networking is not enabled"))?;
            let max = config.max_connections;
            store.clients.retain(|_, client| client.strong_count() != 0);
            if store.clients.len() >= max {
                return Err(error("TCP client object count limit exceeded"));
            }
            let id = store.next;
            store.next = store
                .next
                .checked_add(1)
                .ok_or_else(|| error("TCP client identity exhausted"))?;
            let state = Rc::new(RefCell::new(ClientState {
                id,
                generation: 0,
                socket: None,
                connect: None,
                events: VecDeque::new(),
                incoming: Vec::new(),
                request: None,
                writes: VecDeque::new(),
                write_offset: 0,
                queued_bytes: 0,
                closing: None,
                nodelay: true,
            }));
            let object = lua.create_userdata(Client {
                state: state.clone(),
                store: Rc::downgrade(&create),
            })?;
            object.set_user_value(lua.create_table()?)?;
            store.clients.insert(id, Rc::downgrade(&state));
            store.objects.raw_set(id, object.clone())?;
            Ok(object)
        })?,
    )?;
    Ok(store)
}

pub(crate) fn poll(lua: &Lua, store: &Rc<RefCell<ClientStore>>) -> mlua::Result<u32> {
    let Some(config) = store.borrow().config.clone() else {
        return Ok(0);
    };
    let mut ids = store.borrow().clients.keys().copied().collect::<Vec<_>>();
    let cursor = store.borrow().cursor;
    let start = ids.partition_point(|id| *id <= cursor);
    ids.rotate_left(start);
    let mut callbacks = 0;
    let mut work = 0;
    let mut connect_attempted = false;
    for id in ids {
        if work >= config.max_callbacks_per_poll {
            break;
        }
        store.borrow_mut().cursor = id;
        let object = store.borrow().objects.raw_get::<Option<AnyUserData>>(id)?;
        let state = store.borrow().clients.get(&id).and_then(Weak::upgrade);
        let (Some(object), Some(state)) = (object, state) else {
            let mut store = store.borrow_mut();
            store.clients.remove(&id);
            store.leases.remove(&id);
            continue;
        };
        state.borrow_mut().drive(&config);
        for _ in 0..config.max_callbacks_per_poll {
            if work >= config.max_callbacks_per_poll {
                break;
            }
            let Some(event) = state.borrow_mut().events.pop_front() else {
                break;
            };
            let invoked = match event {
                Event::Resolve(endpoint) => {
                    if connect_attempted {
                        state
                            .borrow_mut()
                            .events
                            .push_front(Event::Resolve(endpoint));
                        break;
                    }
                    connect_attempted = true;
                    let generation = state.borrow().generation;
                    let choice = Rc::new(Cell::new(None::<usize>));
                    let chosen = choice.clone();
                    let weak = Rc::downgrade(&state);
                    let choose = lua.create_function(move |_, index: Option<usize>| {
                        if !weak.upgrade().is_some_and(|state| {
                            state.borrow().generation == generation
                                && state.borrow().connect.is_some()
                        }) {
                            return Err(error(
                                "deferred or stale TCP endpoint selection is unsupported",
                            ));
                        }
                        chosen.set(Some(index.unwrap_or(1)));
                        Ok(())
                    })?;
                    let endpoints = lua.create_table()?;
                    endpoints.raw_set(1, endpoint_table(lua, endpoint)?)?;
                    let function = callback(&object, "resolve")?;
                    let returned = if let Some(function) = &function {
                        match function.call::<Option<usize>>((object.clone(), endpoints, choose)) {
                            Ok(value) => value,
                            Err(error) => {
                                if state.borrow().generation == generation {
                                    let mut state = state.borrow_mut();
                                    state.connect = None;
                                    state.events.push_back(Event::Error(
                                        22,
                                        "TCP resolver callback failed".into(),
                                        "connect",
                                    ));
                                }
                                return Err(error);
                            }
                        }
                    } else {
                        None
                    };
                    let selection = choice.get().or(returned).unwrap_or(1);
                    if state.borrow().generation == generation
                        && state.borrow().connect == Some(endpoint)
                    {
                        state.borrow_mut().connect = None;
                        if selection != 1 {
                            state.borrow_mut().events.push_back(Event::Error(
                                22,
                                "TCP endpoint selection canceled".into(),
                                "connect",
                            ));
                        } else {
                            match TcpStream::connect_timeout(
                                &endpoint,
                                Duration::from_millis(config.connect_timeout_ms),
                            )
                            .and_then(|socket| {
                                socket.set_nodelay(state.borrow().nodelay)?;
                                socket.set_nonblocking(true)?;
                                Ok(socket)
                            }) {
                                Ok(socket) => {
                                    let mut state = state.borrow_mut();
                                    state.socket = Some(socket);
                                    state.events.push_back(Event::Connected);
                                }
                                Err(error) => {
                                    state.borrow_mut().events.push_back(Event::Error(
                                        error.raw_os_error().unwrap_or(5),
                                        error.to_string(),
                                        "connect",
                                    ));
                                }
                            }
                        }
                    }
                    function.is_some()
                }
                Event::Connected => invoke(&object, "connect", (object.clone(),))?,
                Event::Read(bytes) => {
                    invoke(&object, "read", (object.clone(), lua.create_string(bytes)?))?
                }
                Event::Written => invoke(&object, "write", (object.clone(),))?,
                Event::Error(code, message, operation) => {
                    invoke(&object, "error", (object.clone(), code, message, operation))?
                }
                Event::Disconnected(code, message) => {
                    invoke(&object, "disconnect", (object.clone(), code, message))?
                }
            };
            // Missing callbacks consume work budget too; empty handlers cannot
            // turn an unbounded error queue into unlimited work in one poll.
            work += 1;
            callbacks += usize::from(invoked);
            state.borrow_mut().complete_read(false);
        }
        if !state.borrow().active() {
            store.borrow_mut().leases.remove(&id);
        }
    }
    Ok(callbacks as u32)
}

fn invoke(
    object: &AnyUserData,
    name: &str,
    arguments: impl mlua::IntoLuaMulti,
) -> mlua::Result<bool> {
    if let Some(function) = callback(object, name)? {
        function.call::<()>(arguments)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(crate) fn shutdown(store: &Rc<RefCell<ClientStore>>) {
    let mut store = store.borrow_mut();
    store.stopped = true;
    for state in store.clients.values().filter_map(Weak::upgrade) {
        let mut state = state.borrow_mut();
        state.clear_io();
        state.events.clear();
    }
    store.leases.clear();
    store.clients.clear();
    let _ = store.objects.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, sync::mpsc, thread};

    #[test]
    fn pending_object_is_leased_but_idle_unreferenced_object_is_collected() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = listener.local_addr().unwrap();
        let (send, receive) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut bytes = [0];
            send.send(socket.read(&mut bytes).unwrap()).unwrap();
        });
        let lua = Lua::new();
        let c4 = lua.create_table().unwrap();
        lua.globals().set("C4", c4.clone()).unwrap();
        let store = install(
            &lua,
            &c4,
            Some(&NetworkConfig {
                allowed_endpoints: vec![endpoint],
                ..Default::default()
            }),
        )
        .unwrap();
        lua.load(format!("C4:CreateTCPClient():OnConnect(function(self) connected=true end):Connect('127.0.0.1',{})", endpoint.port())).exec().unwrap();
        lua.gc_collect().unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        while !lua
            .globals()
            .get::<Option<bool>>("connected")
            .unwrap()
            .unwrap_or(false)
        {
            assert!(Instant::now() < deadline);
            poll(&lua, &store).unwrap();
            thread::sleep(Duration::from_millis(2));
        }
        assert!(store.borrow().leases.is_empty());
        lua.gc_collect().unwrap();
        lua.gc_collect().unwrap();
        assert_eq!(receive.recv_timeout(Duration::from_secs(4)).unwrap(), 0);
        server.join().unwrap();
        shutdown(&store);
    }
}
