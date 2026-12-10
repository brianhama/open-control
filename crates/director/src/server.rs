use crate::{
    Result,
    controller::{Access, Controller},
};
use c4_auth::backend::AuthServices;
use c4_auth::{Session, SessionMode};
use c4_protocol::{
    FrameDecoder, commands::Request, encode_frame, response::Response,
    transport_response::encode_response,
};
use c4_tls::{TlsAcceptor, TlsStream};
use std::{
    fs,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

enum Client {
    Tcp(TcpStream),
    Unix(UnixStream),
    Tls(Box<TlsStream>),
}
impl Client {
    fn timeout(&mut self, duration: Duration) -> io::Result<()> {
        match self {
            Self::Tcp(s) => {
                s.set_read_timeout(Some(duration))?;
                s.set_write_timeout(Some(duration))
            }
            Self::Unix(s) => {
                s.set_read_timeout(Some(duration))?;
                s.set_write_timeout(Some(duration))
            }
            Self::Tls(s) => {
                s.set_read_timeout(duration)?;
                s.set_write_timeout(duration)
            }
        }
    }
    fn write_timeout(&mut self, duration: Duration) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.set_write_timeout(Some(duration)),
            Self::Unix(s) => s.set_write_timeout(Some(duration)),
            Self::Tls(s) => s.set_write_timeout(duration),
        }
    }
}
impl Read for Client {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Unix(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}
impl Write for Client {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(buf),
            Self::Unix(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(s) => s.flush(),
            Self::Unix(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}
struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Do not remove a pre-existing socket or a replacement installed after bind.
struct SocketGuard {
    path: PathBuf,
    device: u64,
    inode: u64,
}
impl SocketGuard {
    fn bind(path: &Path) -> Result<(UnixListener, Self)> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("Unix socket requires an explicit parent directory")?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        if fs::metadata(parent)?.permissions().mode() & 0o077 != 0 {
            return Err("Unix socket parent must be private (mode 0700); local clients have project-write access".into());
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let metadata = fs::symlink_metadata(path)?;
        Ok((
            listener,
            Self {
                path: path.into(),
                device: metadata.dev(),
                inode: metadata.ino(),
            },
        ))
    }
}
impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Ok(metadata) = fs::symlink_metadata(&self.path)
            && metadata.dev() == self.device
            && metadata.ino() == self.inode
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn write_response(stream: &mut Client, bytes: &[u8], stop: &AtomicBool) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut position = 0;
    while position < bytes.len() {
        if stop.load(Ordering::SeqCst) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "server stopping",
            ));
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "response deadline exceeded"))?;
        stream.write_timeout(remaining.min(Duration::from_millis(200)))?;
        match stream.write(&bytes[position..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "peer stopped receiving",
                ));
            }
            Ok(n) => position += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "server stopping",
            ));
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "response flush deadline exceeded")
            })?;
        stream.write_timeout(remaining.min(Duration::from_millis(200)))?;
        match stream.flush() {
            Ok(()) => return Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}
fn connection(
    mut stream: Client,
    access: Access,
    controller: Arc<Mutex<Controller>>,
    stop: Arc<AtomicBool>,
    limit: usize,
    auth: Arc<AuthServices>,
    compression_threshold: usize,
) -> Result<()> {
    stream.timeout(Duration::from_millis(200))?;
    let mode = match access {
        Access::PlainTcp => SessionMode::PlainTcp,
        Access::LocalSocket => SessionMode::LocalUnix,
        Access::TlsLocal => SessionMode::LocalTls,
        Access::TlsPinned => SessionMode::PinnedTls,
        Access::TlsAnonymous | Access::TlsAuthenticated | Access::TlsAuthorized => {
            SessionMode::RemoteTls
        }
    };
    let mut session = Session::with_services(mode, auth);
    let broker = controller
        .lock()
        .map_err(|_| "controller state lock poisoned")?
        .events
        .clone();
    let mut events =
        crate::event_session::EventSession::new(broker, mode != SessionMode::RemoteTls);
    let mut decoder = FrameDecoder::new(limit);
    let mut bytes = [0; 8192];
    while !stop.load(Ordering::SeqCst) {
        if !session.certificate_authorization_is_current() {
            return Ok(());
        }
        events.synchronize_authorization(&session);
        for frame in events.drain(limit)? {
            if !session.certificate_authorization_is_current() {
                return Ok(());
            }
            write_response(&mut stream, &frame, &stop)?;
        }
        let count = match stream.read(&mut bytes) {
            Ok(0) => {
                decoder.finish()?;
                return Ok(());
            }
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        for frame in decoder.push(&bytes[..count])? {
            if !session.certificate_authorization_is_current() {
                return Ok(());
            }
            let response = match Request::parse(&frame, limit) {
                Ok(request) => {
                    // Never record parameter values, certificates, proofs or raw
                    // frames. Keep peer-controlled method labels bounded and
                    // single-line even when diagnostic logging is enabled.
                    let method: String = request
                        .message
                        .method()
                        .unwrap_or("<missing>")
                        .chars()
                        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
                        .take(96)
                        .collect();
                    crate::logging::debug(
                        "director.commands",
                        &format!("request method={method} access={access:?} async={}",
                            request.message.metadata("async").map(|v| v.eq_ignore_ascii_case("true") || v == "1").unwrap_or(false)),
                    );
                    if method.eq_ignore_ascii_case("AddItem") {
                        crate::logging::debug("director.commands", &format!("AddItem data={:?} parent={} type={}",
                            request.message.parameter("data").map(|p| (p.value_type, p.value.len(), p.value.starts_with('<'), p.value.starts_with("&lt;"))),
                            request.message.uint32("idparent"), request.message.uint32("type")));
                    }
                    if method.eq_ignore_ascii_case("GetItems") {
                        crate::logging::debug(
                            "director.commands",
                            &format!("GetItems filter={:#x}", request.message.uint32("filter")),
                        );
                    }
                    // Windows Composer probes version metadata before its
                    // application authentication step. With an explicit
                    // Composer profile this is the same public metadata that
                    // Broker exposes; it grants no session/project authority.
                    let public_version = request.message.method().is_some_and(|method|
                        method.eq_ignore_ascii_case("GetVersionInfo"))
                        && controller.lock().map_err(|_| "controller state lock poisoned")?
                            .composer_public_version;
                    let session_response = if public_version {
                        Some(controller.lock().map_err(|_| "controller state lock poisoned")?
                            .dispatch(&request.message, Access::PlainTcp))
                    } else {
                        session.dispatch(&request.message)
                    };
                    events.synchronize_authorization(&session);
                    let response = if let Some(response) = session_response {
                        response
                    } else {
                        let mut state = controller
                            .lock()
                            .map_err(|_| "controller state lock poisoned")?;
                        if let Some(response) = events.dispatch_with_item_check(
                            &request.message,
                            &state.version,
                            |id| state.event_item_exists(id).unwrap_or(false),
                        ) {
                            response
                        } else {
                            state.dispatch(
                                &request.message,
                                if mode == SessionMode::RemoteTls {
                                    if session.project_write_allowed() {
                                        Access::TlsAuthorized
                                    } else if session.principal().is_some() {
                                        Access::TlsAuthenticated
                                    } else {
                                        Access::TlsAnonymous
                                    }
                                } else {
                                    access
                                },
                            )
                        }
                    };
                    if method.eq_ignore_ascii_case("GetItems") {
                        let xml = response.to_xml(None, limit)?;
                        crate::logging::debug("director.commands", &format!(
                            "GetItems response format={:?} bytes={} has_systemitems={} has_item={} has_fault={}",
                            request.format, xml.len(), xml.contains("<systemitems"),
                            xml.contains("<item ") || xml.contains("<item>"), xml.contains("<fault>")
                        ));
                    }
                    // Explicit async calls are fire-and-forget. The reference
                    // soapQueue advances immediately without installing a reply
                    // reader; emitting a result shifts the next synchronous reply.
                    // Still dispatch above, so mutations and event subscriptions
                    // take effect and can emit their normal event notifications.
                    if request.message.metadata("async")
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                    {
                        continue;
                    }
                    encode_response(&request, &response, compression_threshold, limit)?
                }
                Err(error) => {
                    let state = controller
                        .lock()
                        .map_err(|_| "controller state lock poisoned")?;
                    encode_frame(
                        Response::fault(error, &state.version)
                            .to_xml(None, limit)?
                            .as_bytes(),
                        limit,
                    )?
                }
            };
            write_response(&mut stream, &response, &stop)?;
        }
    }
    Ok(())
}
struct ListenerState {
    controller: Arc<Mutex<Controller>>,
    stop: Arc<AtomicBool>,
    active: Arc<AtomicUsize>,
    max_clients: usize,
    limit: usize,
    auth: Arc<AuthServices>,
    compression_threshold: usize,
}
fn spawn(
    stream: Client,
    tls_acceptor: Option<TlsAcceptor>,
    access: Access,
    state: &ListenerState,
    workers: &mut Vec<thread::JoinHandle<()>>,
) {
    let ListenerState {
        controller,
        stop,
        active,
        max_clients,
        limit,
        auth,
        compression_threshold,
    } = state;
    let (max_clients, limit, compression_threshold) =
        (*max_clients, *limit, *compression_threshold);
    if active.load(Ordering::SeqCst) >= max_clients {
        return;
    }
    active.fetch_add(1, Ordering::SeqCst);
    let guard = ClientGuard(active.clone());
    let stop = stop.clone();
    let controller = controller.clone();
    let auth = auth.clone();
    match thread::Builder::new()
        .name("director-client".into())
        .spawn(move || {
            let _guard = guard;
            let stream = if let Some(acceptor) = tls_acceptor {
                let Client::Tcp(socket) = stream else {
                    unreachable!("TLS starts on TCP")
                };
                match acceptor.accept(socket) {
                    Ok(stream) => Client::Tls(Box::new(stream)),
                    Err(error) => {
                        crate::logging::warn(
                            "director.tls",
                            &format!("TLS handshake failed: {error}"),
                        );
                        return;
                    }
                }
            } else {
                stream
            };
            let access = if let Client::Tls(tls) = &stream {
                let fingerprint = match tls.peer_identity() {
                    c4_tls::PeerIdentity::VerifiedCertificate { chain } => chain.first().and_then(|leaf|
                        c4_crypto::compute_hash(c4_crypto::DigestAlgorithm::Sha256, leaf,
                            c4_crypto::CryptoEncoding::Hex, Default::default()).ok())
                        .map(|hash| String::from_utf8_lossy(&hash).into_owned()),
                    c4_tls::PeerIdentity::Anonymous => None,
                };
                crate::logging::debug("director.tls", &format!("TLS peer certificate sha256={}", fingerprint.as_deref().unwrap_or("anonymous")));
                let pinned = fingerprint.as_ref().is_some_and(|fingerprint|
                    controller.lock().is_ok_and(|state| state.composer_certificate_pins.contains(fingerprint)));
                match tls.peer_addr().map(|a| a.ip()) {
                    _ if pinned => Access::TlsPinned,
                    Ok(std::net::IpAddr::V4(ip)) if ip == std::net::Ipv4Addr::LOCALHOST => {
                        Access::TlsLocal
                    }
                    _ => Access::TlsAnonymous,
                }
            } else {
                access
            };
            if let Err(error) = connection(
                stream,
                access,
                controller,
                stop,
                limit,
                auth,
                compression_threshold,
            ) {
                crate::logging::warn(
                    "director.connection",
                    &format!("closed Director connection: {error}"),
                );
            }
        }) {
        Ok(worker) => workers.push(worker),
        Err(error) => crate::logging::warn(
            "director.connection",
            &format!("could not start client worker: {error}"),
        ),
    }
}
pub struct ServerLimits {
    pub max_clients: usize,
    pub max_message_bytes: usize,
    pub compression_threshold: usize,
}

impl ServerLimits {
    pub fn validate(&self) -> Result<()> {
        if !(1..=1024).contains(&self.max_clients)
            || !(256..=16 * 1024 * 1024).contains(&self.max_message_bytes)
        {
            return Err(
                "max-clients must be 1..1024 and max-message-bytes must be 256..16777216".into(),
            );
        }
        if self.compression_threshold > 16 * 1024 * 1024 {
            return Err("compression-threshold must be 0..16777216".into());
        }
        Ok(())
    }
}

pub fn serve(
    address: SocketAddr,
    unix_socket: Option<PathBuf>,
    limits: ServerLimits,
    controller: Controller,
    tls: Option<(SocketAddr, TlsAcceptor)>,
    loaded_auth: crate::authorization::LoadedAuth,
    discovery: Option<c4_system::director_discovery::DirectorDiscoveryConfig>,
) -> Result<()> {
    limits.validate()?;
    let crate::authorization::LoadedAuth {
        services: auth,
        mut trust_reload,
    } = loaded_auth;
    let ServerLimits {
        max_clients,
        max_message_bytes: limit,
        compression_threshold,
    } = limits;
    let listener = TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    let tls = if let Some((address, acceptor)) = tls {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        Some((listener, acceptor))
    } else {
        None
    };
    let (unix, _socket_guard) = if let Some(path) = unix_socket {
        let (listener, guard) = SocketGuard::bind(&path)?;
        listener.set_nonblocking(true)?;
        (Some(listener), Some(guard))
    } else {
        (None, None)
    };
    let mut discovery = discovery
        .map(c4_system::director_discovery::DirectorDiscovery::bind)
        .transpose()?;
    let stop = Arc::new(AtomicBool::new(false));
    let ctrlc_stop = stop.clone();
    ctrlc::set_handler(move || ctrlc_stop.store(true, Ordering::SeqCst))?;
    let active = Arc::new(AtomicUsize::new(0));
    let controller = Arc::new(Mutex::new(controller));
    let mut workers = vec![];
    let shared = ListenerState {
        controller: controller.clone(),
        stop: stop.clone(),
        active,
        max_clients,
        limit,
        auth,
        compression_threshold,
    };
    crate::logging::info(
        "director.server",
        &format!(
            "OpenControl Director listening on {} (XML/JSON, compatibility incomplete)",
            listener.local_addr()?
        ),
    );
    if let Some((listener, _)) = &tls {
        crate::logging::info(
            "director.tls",
            &format!("OpenControl TLS listening on {}", listener.local_addr()?),
        );
    }
    let mut last_timer_poll = Instant::now();
    let outcome = (|| -> Result<()> {
        if let Some(discovery) = discovery.as_mut() {
            discovery.announce()?;
            crate::logging::info(
                "director.discovery",
                &format!("Composer SSDP listening on {}", discovery.local_addr()?),
            );
        }
        while !stop.load(Ordering::SeqCst) {
            if let Some(discovery) = discovery.as_mut() {
                discovery.poll()?;
            }
            if let Some(reloader) = trust_reload.as_mut() {
                match reloader.poll() {
                    Ok(crate::authorization::TrustReloadOutcome::Reloaded { generation }) => {
                        crate::logging::info(
                            "director.auth",
                            &format!(
                                "application certificate trust reloaded at generation {generation}; prior certificate sessions will close"
                            ),
                        );
                    }
                    Ok(_) => {}
                    Err(_) => crate::logging::warn(
                        "director.auth",
                        "application certificate trust reload failed; retaining prior trust snapshot",
                    ),
                }
            }
            match listener.accept() {
                Ok((stream, _)) => spawn(
                    Client::Tcp(stream),
                    None,
                    Access::PlainTcp,
                    &shared,
                    &mut workers,
                ),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(e.into()),
            }
            if let Some(listener) = &unix {
                match listener.accept() {
                    Ok((stream, _)) => spawn(
                        Client::Unix(stream),
                        None,
                        Access::LocalSocket,
                        &shared,
                        &mut workers,
                    ),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if let Some((listener, acceptor)) = &tls {
                match listener.accept() {
                    Ok((stream, _)) => spawn(
                        Client::Tcp(stream),
                        Some(acceptor.clone()),
                        Access::TlsAnonymous,
                        &shared,
                        &mut workers,
                    ),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if last_timer_poll.elapsed() >= Duration::from_millis(50) {
                controller
                    .lock()
                    .map_err(|_| "controller state lock poisoned")?
                    .poll_runtime()?;
                last_timer_poll = Instant::now();
            }
            let mut i = 0;
            while i < workers.len() {
                if workers[i].is_finished() {
                    let _ = workers.swap_remove(i).join();
                } else {
                    i += 1;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    })();
    if let Some(discovery) = discovery.as_mut()
        && let Err(error) = discovery.shutdown()
    {
        crate::logging::warn(
            "director.discovery",
            &format!("Composer offline announcement failed: {error}"),
        );
    }
    stop.store(true, Ordering::SeqCst);
    for worker in workers {
        let _ = worker.join();
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_protocol::readonly::ReadOnlyState;
    #[test]
    fn fragmented_pipelined_fault_and_json_requests_keep_same_connection_usable() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            connection(
                Client::Tcp(stream),
                Access::PlainTcp,
                Arc::new(Mutex::new(Controller::new(ReadOnlyState::default()))),
                Arc::new(AtomicBool::new(false)),
                4096,
                Arc::new(AuthServices::default()),
                c4_protocol::transport_response::NATIVE_COMPRESSION_THRESHOLD,
            )
            .unwrap();
        });
        let mut client = TcpStream::connect(address).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        for fragment in [b"<other na".as_slice(),b"me=\"ping\" seq=\"1\"/>\0<bad\0{\"c4soap\":{\"name\":\"Ping\",\"seq\":\"json\"}}\0<c4soap name=\"Unknown\"/>\0<c4soap name=\"Ping\"/>\0"]{client.write_all(fragment).unwrap();}
        let mut decoder = FrameDecoder::new(4096);
        let mut frames = vec![];
        let mut buf = [0; 512];
        while frames.len() < 5 {
            let n = client.read(&mut buf).unwrap();
            assert!(n > 0);
            frames.extend(decoder.push(&buf[..n]).unwrap());
        }
        let strings: Vec<_> = frames
            .iter()
            .map(|f| std::str::from_utf8(f).unwrap())
            .collect();
        assert_eq!(
            strings[0],
            "<c4soap name=\"ping\" result=\"1\" seq=\"1\">Ping</c4soap>"
        );
        assert!(strings[1].contains("Invalid XML"));
        assert_eq!(
            strings[2],
            "{\"c4soap\":{\"@result\":true,\"data\":\"Ping\",\"name\":\"Ping\",\"seq\":\"json\"}}"
        );
        assert!(strings[3].contains("Unknown or invalid method"));
        assert!(strings[4].ends_with(">Ping</c4soap>"));
        drop(client);
        handle.join().unwrap();
    }
}
