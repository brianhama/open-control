use crate::NetworkConfig;
use mlua::{Lua, MultiValue, Table, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    rc::Rc,
};

struct Server {
    listener: TcpListener,
    delimiter: Vec<u8>,
    identifier: Option<Vec<u8>>,
}

struct Client {
    socket: TcpStream,
    server_port: u16,
    peer: SocketAddr,
    identifier: Option<Vec<u8>>,
    delimiter: Vec<u8>,
    received: Vec<u8>,
    pending: VecDeque<Vec<u8>>,
    offset: usize,
    pending_bytes: usize,
}

enum Event {
    Server {
        port: u16,
        online: bool,
        identifier: Option<Vec<u8>>,
    },
    Client {
        handle: u32,
        port: u16,
        online: bool,
        address: String,
        identifier: Option<Vec<u8>>,
    },
    Data {
        handle: u32,
        bytes: Vec<u8>,
        peer: SocketAddr,
        identifier: Option<Vec<u8>>,
    },
}

pub(crate) struct ServerStore {
    config: Option<NetworkConfig>,
    servers: BTreeMap<u16, Server>,
    clients: BTreeMap<u32, Client>,
    events: VecDeque<Event>,
    dispatch_pending: usize,
    next_handle: u32,
    last_server: u16,
    last_client: u32,
}

fn error(message: &str) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

impl ServerStore {
    fn event_capacity(&self) -> usize {
        self.config
            .as_ref()
            .map_or(16, |c| c.max_server_clients * 4 + c.max_servers * 2)
    }

    fn reserve(&self, additional: usize) -> mlua::Result<()> {
        if self
            .events
            .len()
            .saturating_add(self.dispatch_pending)
            .saturating_add(additional)
            > self.event_capacity()
        {
            return Err(error("server callback queue limit exceeded"));
        }
        Ok(())
    }

    fn create(
        &mut self,
        requested: u16,
        delimiter: Vec<u8>,
        udp: bool,
        identifier: Option<Vec<u8>>,
    ) -> mlua::Result<()> {
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| error("driver networking is not enabled"))?;
        if udp {
            return Err(error(
                "UDP server reply semantics are not implemented for the reference profile",
            ));
        }
        if delimiter.len() > config.max_callback_bytes
            || identifier.as_ref().is_some_and(|v| v.len() > 4096)
        {
            return Err(error(
                "server delimiter or identifier exceeds its byte limit",
            ));
        }
        let mut candidates = config
            .allowed_listeners
            .iter()
            .filter(|endpoint| endpoint.port() == requested);
        let endpoint = *candidates
            .next()
            .ok_or_else(|| error("server listener is not provisioned"))?;
        if candidates.next().is_some() {
            return Err(error("server listener port is ambiguous"));
        }
        if self.servers.len() >= config.max_servers {
            return Err(error("server count limit exceeded"));
        }
        if requested != 0 && self.servers.contains_key(&requested) {
            return Err(error("server port is already listening"));
        }
        self.reserve(1)?;
        let listener = TcpListener::bind(endpoint).map_err(mlua::Error::external)?;
        listener
            .set_nonblocking(true)
            .map_err(mlua::Error::external)?;
        let port = listener.local_addr().map_err(mlua::Error::external)?.port();
        self.servers.insert(
            port,
            Server {
                listener,
                delimiter,
                identifier: identifier.clone(),
            },
        );
        self.events.push_back(Event::Server {
            port,
            online: true,
            identifier,
        });
        Ok(())
    }

    fn close_client(&mut self, handle: u32) -> mlua::Result<()> {
        if !self.clients.contains_key(&handle) {
            return Ok(());
        }
        self.reserve(1)?;
        let client = self.clients.remove(&handle).expect("checked client");
        self.events.push_back(Event::Client {
            handle,
            port: client.server_port,
            online: false,
            address: client.peer.ip().to_string(),
            identifier: client.identifier,
        });
        Ok(())
    }

    fn destroy(&mut self, port: Option<u16>) -> mlua::Result<()> {
        let ports = self
            .servers
            .keys()
            .copied()
            .filter(|p| port.is_none_or(|wanted| wanted == *p))
            .collect::<Vec<_>>();
        let handles = self
            .clients
            .iter()
            .filter(|(_, c)| ports.contains(&c.server_port))
            .map(|(h, _)| *h)
            .collect::<Vec<_>>();
        self.reserve(ports.len() + handles.len())?;
        for handle in handles {
            self.close_client(handle)?;
        }
        for port in ports {
            let server = self.servers.remove(&port).expect("selected server");
            self.events.push_back(Event::Server {
                port,
                online: false,
                identifier: server.identifier,
            });
        }
        Ok(())
    }

    fn send(&mut self, handle: u32, bytes: &[u8]) -> mlua::Result<()> {
        let max = self
            .config
            .as_ref()
            .ok_or_else(|| error("driver networking is not enabled"))?
            .max_pending_bytes;
        let client = self
            .clients
            .get_mut(&handle)
            .ok_or_else(|| error("server client is not online"))?;
        if bytes.len() > max.saturating_sub(client.pending_bytes) || client.pending.len() >= 1024 {
            return Err(error("server send queue limit exceeded"));
        }
        if !bytes.is_empty() {
            client.pending.push_back(bytes.to_vec());
            client.pending_bytes += bytes.len();
        }
        Ok(())
    }

    fn collect(&mut self) -> Vec<Event> {
        let Some(config) = self.config.clone() else {
            return self.events.drain(..).collect();
        };
        let max = config.max_callbacks_per_poll;
        let mut events = self
            .events
            .drain(..self.events.len().min(max))
            .collect::<Vec<_>>();
        let mut ports = self.servers.keys().copied().collect::<Vec<_>>();
        rotate_after(&mut ports, self.last_server);
        for port in ports {
            if events.len() >= max {
                break;
            }
            self.last_server = port;
            let server = self.servers.get(&port).expect("selected server");
            for _ in 0..4 {
                if events.len() >= max {
                    break;
                }
                match server.listener.accept() {
                    Ok((socket, peer)) => {
                        if self.clients.len() >= config.max_server_clients {
                            continue;
                        }
                        let Some(handle) = self.next_handle.checked_add(1) else {
                            continue;
                        };
                        if socket.set_nonblocking(true).is_err()
                            || socket.set_nodelay(true).is_err()
                        {
                            continue;
                        }
                        self.next_handle = handle;
                        self.clients.insert(
                            handle,
                            Client {
                                socket,
                                peer,
                                server_port: port,
                                identifier: server.identifier.clone(),
                                delimiter: server.delimiter.clone(),
                                received: Vec::new(),
                                pending: VecDeque::new(),
                                offset: 0,
                                pending_bytes: 0,
                            },
                        );
                        events.push(Event::Client {
                            handle,
                            port,
                            online: true,
                            address: peer.ip().to_string(),
                            identifier: server.identifier.clone(),
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        let mut handles = self.clients.keys().copied().collect::<Vec<_>>();
        rotate_after(&mut handles, self.last_client);
        let mut closed = Vec::new();
        for handle in handles {
            if events.len() >= max {
                break;
            }
            self.last_client = handle;
            let client = self.clients.get_mut(&handle).expect("selected client");
            let mut failed = false;
            for _ in 0..16 {
                let Some(front) = client.pending.front() else {
                    break;
                };
                match client.socket.write(&front[client.offset..]) {
                    Ok(0) => {
                        failed = true;
                        break;
                    }
                    Ok(count) => {
                        client.offset += count;
                        client.pending_bytes -= count;
                        if client.offset == front.len() {
                            client.pending.pop_front();
                            client.offset = 0;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if !failed {
                // Deliver buffered complete frames before reading again. Reads
                // are bounded to the remaining frame allowance plus one byte.
                failed =
                    !deliver_frames(client, handle, &mut events, max, config.max_callback_bytes);
                if !failed && events.len() < max {
                    let capacity = if client.delimiter.is_empty() {
                        config.max_callback_bytes.min(16 << 10)
                    } else {
                        config
                            .max_callback_bytes
                            .saturating_sub(client.received.len())
                            .saturating_add(1)
                            .min(16 << 10)
                    };
                    let mut buffer = vec![0; capacity];
                    match client.socket.read(&mut buffer) {
                        Ok(0) => failed = true,
                        Ok(count) => {
                            if client.delimiter.is_empty() {
                                if count > config.max_callback_bytes {
                                    failed = true;
                                } else {
                                    events.push(Event::Data {
                                        handle,
                                        bytes: buffer[..count].to_vec(),
                                        peer: client.peer,
                                        identifier: client.identifier.clone(),
                                    });
                                }
                            } else {
                                client.received.extend_from_slice(&buffer[..count]);
                                if !deliver_frames(
                                    client,
                                    handle,
                                    &mut events,
                                    max,
                                    config.max_callback_bytes,
                                ) || client.received.len() > config.max_callback_bytes
                                {
                                    failed = true;
                                }
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                            ) => {}
                        Err(_) => failed = true,
                    }
                }
            }
            if failed {
                // Keep the terminal status within this poll's callback bound.
                let event = Event::Client {
                    handle,
                    port: client.server_port,
                    online: false,
                    address: client.peer.ip().to_string(),
                    identifier: client.identifier.clone(),
                };
                if events.len() < max {
                    events.push(event);
                } else {
                    self.events.push_back(event);
                }
                closed.push(handle);
            }
        }
        for handle in closed {
            self.clients.remove(&handle);
        }
        events
    }
}

fn rotate_after<T: Ord + Copy>(values: &mut [T], last: T) {
    let next = values.iter().position(|value| *value > last).unwrap_or(0);
    values.rotate_left(next);
}

fn deliver_frames(
    client: &mut Client,
    handle: u32,
    events: &mut Vec<Event>,
    max: usize,
    max_frame: usize,
) -> bool {
    if client.delimiter.is_empty() {
        return true;
    }
    while events.len() < max {
        let Some(index) = client
            .received
            .windows(client.delimiter.len())
            .position(|part| part == client.delimiter)
        else {
            break;
        };
        let end = index + client.delimiter.len();
        if end > max_frame {
            return false;
        }
        let bytes = client.received.drain(..end).collect();
        events.push(Event::Data {
            handle,
            bytes,
            peer: client.peer,
            identifier: client.identifier.clone(),
        });
    }
    true
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    config: Option<&NetworkConfig>,
) -> mlua::Result<Rc<RefCell<ServerStore>>> {
    let store = Rc::new(RefCell::new(ServerStore {
        config: config.cloned(),
        servers: BTreeMap::new(),
        clients: BTreeMap::new(),
        events: VecDeque::new(),
        dispatch_pending: 0,
        next_handle: 0,
        last_server: 0,
        last_client: 0,
    }));
    let create = store.clone();
    c4.set(
        "CreateServer",
        lua.create_function(
            move |lua,
                  (_this, port, delimiter, udp, identifier): (
                Table,
                u16,
                Option<mlua::String>,
                Option<bool>,
                Option<mlua::String>,
            )| {
                match create.borrow_mut().create(
                    port,
                    delimiter.map_or_else(Vec::new, |v| v.as_bytes().to_vec()),
                    udp.unwrap_or(false),
                    identifier.map(|v| v.as_bytes().to_vec()),
                ) {
                    Ok(()) => Ok(MultiValue::from_vec(vec![Value::Boolean(true)])),
                    Err(error) => Ok(MultiValue::from_vec(vec![
                        Value::Boolean(false),
                        Value::String(lua.create_string(error.to_string())?),
                    ])),
                }
            },
        )?,
    )?;
    let destroy = store.clone();
    c4.set(
        "DestroyServer",
        lua.create_function(move |_, (_this, port): (Table, Option<u16>)| {
            destroy.borrow_mut().destroy(port)
        })?,
    )?;
    let send = store.clone();
    c4.set(
        "ServerSend",
        lua.create_function(
            move |_, (_this, handle, bytes): (Table, u32, mlua::String)| {
                send.borrow_mut().send(handle, &bytes.as_bytes())
            },
        )?,
    )?;
    let close = store.clone();
    c4.set(
        "ServerCloseClient",
        lua.create_function(move |_, (_this, handle): (Table, u32)| {
            close.borrow_mut().close_client(handle)
        })?,
    )?;
    Ok(store)
}

pub(crate) fn poll(lua: &Lua, store: &Rc<RefCell<ServerStore>>) -> mlua::Result<u32> {
    let mut events = store.borrow_mut().collect().into_iter();
    store.borrow_mut().dispatch_pending = events.len();
    let mut callbacks = 0;
    while let Some(event) = events.next() {
        store.borrow_mut().dispatch_pending -= 1;
        let result = (|| match event {
            Event::Server {
                port,
                online,
                identifier,
            } => invoke(
                lua,
                "OnServerStatusChanged",
                (port, status(online), optional_string(lua, identifier)?),
            ),
            Event::Client {
                handle,
                port,
                online,
                address,
                identifier,
            } => invoke(
                lua,
                "OnServerConnectionStatusChanged",
                (
                    handle,
                    port,
                    status(online),
                    address,
                    optional_string(lua, identifier)?,
                ),
            ),
            Event::Data {
                handle,
                bytes,
                peer,
                identifier,
            } => invoke(
                lua,
                "OnServerDataIn",
                (
                    handle,
                    lua.create_string(bytes)?,
                    peer.ip().to_string(),
                    peer.port(),
                    optional_string(lua, identifier)?,
                ),
            ),
        })();
        match result {
            Ok(invoked) => callbacks += u32::from(invoked),
            Err(error) => {
                let mut store = store.borrow_mut();
                store.dispatch_pending = 0;
                let mut pending = events.collect::<VecDeque<_>>();
                pending.append(&mut store.events);
                store.events = pending;
                return Err(error);
            }
        }
    }
    Ok(callbacks)
}

fn status(online: bool) -> &'static str {
    if online { "ONLINE" } else { "OFFLINE" }
}
fn optional_string(lua: &Lua, bytes: Option<Vec<u8>>) -> mlua::Result<Value> {
    bytes.map_or(Ok(Value::Nil), |v| lua.create_string(v).map(Value::String))
}
fn invoke(lua: &Lua, name: &str, args: impl mlua::IntoLuaMulti) -> mlua::Result<bool> {
    match lua.globals().get::<Value>(name)? {
        Value::Nil => Ok(false),
        Value::Function(callback) => {
            callback.call::<()>(args)?;
            Ok(true)
        }
        _ => Err(error("server callback is not a function")),
    }
}

pub(crate) fn shutdown(store: &Rc<RefCell<ServerStore>>) {
    let mut store = store.borrow_mut();
    store.clients.clear();
    store.servers.clear();
    store.events.clear();
    store.dispatch_pending = 0;
}
