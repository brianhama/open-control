//! Finite legacy URL transfers with cancellation and explicit destinations.
//! HTTP parsing/queue limits are local policies, not a native libcurl replica.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, TcpStream},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use mlua::{Function, Lua, Table, Value};
use openssl::ssl::{SslConnector, SslMethod, SslVersion};

use crate::NetworkConfig;

fn error(message: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

struct Target {
    endpoint: SocketAddr,
    authority: String,
    path: String,
    tls: bool,
}

impl Target {
    fn parse(url: &str, config: &NetworkConfig) -> mlua::Result<Self> {
        if url.len() > 8192 || url.bytes().any(|byte| byte <= 32 || byte == 127) {
            return Err(error("invalid HTTP URL"));
        }
        let (tls, rest, default_port) = if let Some(rest) = url.strip_prefix("http://") {
            (false, rest, 80)
        } else if let Some(rest) = url.strip_prefix("https://") {
            (true, rest, 443)
        } else {
            return Err(error("HTTP URL scheme must be http or https"));
        };
        let index = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..index];
        if authority.contains('@') {
            return Err(error("URL-embedded credentials are unsupported"));
        }
        let endpoint = authority
            .parse::<SocketAddr>()
            .or_else(|_| {
                authority
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .map(|ip| SocketAddr::new(ip, default_port))
            })
            .map_err(|_| error("HTTP URLs currently require numeric IP addresses"))?;
        if !config.allowed_endpoints.contains(&endpoint) {
            return Err(error("HTTP destination is not provisioned"));
        }
        let suffix = rest[index..].split('#').next().unwrap_or_default();
        let path = if suffix.starts_with('/') {
            suffix.to_owned()
        } else {
            format!("/{suffix}")
        };
        Ok(Self {
            endpoint,
            authority: authority.into(),
            path,
            tls,
        })
    }
}

struct Control {
    canceled: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}

impl Control {
    fn cancel(&self) {
        self.canceled.store(true, Ordering::SeqCst);
        if let Ok(socket) = self.socket.lock()
            && let Some(socket) = socket.as_ref()
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    fn check(&self, deadline: Instant) -> io::Result<()> {
        if self.canceled.load(Ordering::SeqCst) {
            Err(io::Error::other("HTTP transfer canceled"))
        } else if Instant::now() >= deadline {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "HTTP transfer deadline exceeded",
            ))
        } else {
            Ok(())
        }
    }
}

struct Response {
    code: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Job {
    control: Arc<Control>,
    response: Receiver<Result<Response, String>>,
    thread: JoinHandle<()>,
    callback: Option<Function>,
    fail_on_error: bool,
}

pub(crate) struct HttpStore {
    config: Option<NetworkConfig>,
    jobs: BTreeMap<u32, Job>,
    next_ticket: u32,
    timeout: Duration,
}

impl Drop for HttpStore {
    fn drop(&mut self) {
        for job in self.jobs.values() {
            job.control.cancel();
        }
    }
}

pub(crate) fn shutdown(store: &Rc<RefCell<HttpStore>>) {
    let mut store = store.borrow_mut();
    for job in store.jobs.values() {
        job.control.cancel();
    }
    store.jobs.clear();
}

impl HttpStore {
    fn start(
        &mut self,
        target: Target,
        request: Vec<u8>,
        callback: Option<Function>,
        fail_on_error: bool,
    ) -> mlua::Result<u32> {
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| error("driver networking is not enabled"))?;
        // Canceled-but-unreaped jobs still consume capacity, so cancel/start
        // loops cannot create an unbounded number of background threads.
        if self.jobs.len() >= config.max_connections {
            return Err(error("HTTP transfer count limit exceeded"));
        }
        let ticket = self.next_ticket;
        self.next_ticket = ticket
            .checked_add(1)
            .ok_or_else(|| error("HTTP ticket space exhausted"))?;
        let (send, response) = mpsc::sync_channel(1);
        let control = Arc::new(Control {
            canceled: AtomicBool::new(false),
            socket: Mutex::new(None),
        });
        let thread_control = control.clone();
        let config = config.clone();
        let timeout = self.timeout;
        let thread = thread::Builder::new()
            .name("c4-driver-http".into())
            .spawn(move || {
                let result = transfer(target, request, &config, timeout, &thread_control)
                    .map_err(|e| e.to_string());
                let _ = send.send(result);
            })
            .map_err(mlua::Error::external)?;
        self.jobs.insert(
            ticket,
            Job {
                control,
                response,
                thread,
                callback,
                fail_on_error,
            },
        );
        Ok(ticket)
    }
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

struct DeadlineStream<'a> {
    stream: Box<dyn Stream>,
    control: &'a Control,
    deadline: Instant,
}

impl Read for DeadlineStream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            self.control.check(self.deadline)?;
            match self.stream.read(buffer) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }
}

impl Write for DeadlineStream<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        loop {
            self.control.check(self.deadline)?;
            match self.stream.write(buffer) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn transfer(
    target: Target,
    request: Vec<u8>,
    config: &NetworkConfig,
    timeout: Duration,
    control: &Control,
) -> io::Result<Response> {
    let deadline = Instant::now() + timeout;
    control.check(deadline)?;
    let connect_timeout = Duration::from_millis(config.connect_timeout_ms).min(timeout);
    let socket = TcpStream::connect_timeout(&target.endpoint, connect_timeout)?;
    *control
        .socket
        .lock()
        .map_err(|_| io::Error::other("HTTP socket lock poisoned"))? = Some(socket.try_clone()?);
    control.check(deadline)?;
    socket.set_read_timeout(Some(connect_timeout))?;
    socket.set_write_timeout(Some(connect_timeout))?;
    let stream: Box<dyn Stream> = if target.tls {
        let mut connector =
            SslConnector::builder(SslMethod::tls_client()).map_err(io::Error::other)?;
        connector
            .set_min_proto_version(Some(SslVersion::TLS1_2))
            .map_err(io::Error::other)?;
        if let Some(ca) = &config.tls_ca_file {
            connector.set_ca_file(ca).map_err(io::Error::other)?;
        }
        let stream = connector
            .build()
            .connect(&target.endpoint.ip().to_string(), socket)
            .map_err(|e| io::Error::other(e.to_string()))?;
        stream
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(100)))?;
        stream
            .get_ref()
            .set_write_timeout(Some(Duration::from_millis(100)))?;
        Box::new(stream)
    } else {
        socket.set_read_timeout(Some(Duration::from_millis(100)))?;
        socket.set_write_timeout(Some(Duration::from_millis(100)))?;
        Box::new(socket)
    };
    let mut stream = DeadlineStream {
        stream,
        control,
        deadline,
    };
    stream.write_all(&request)?;
    let mut reader = BufReader::new(stream);
    parse_response(&mut reader, config.max_pending_bytes)
}

fn line(reader: &mut impl BufRead, budget: &mut usize) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated HTTP line",
            ));
        }
        let count = buffer
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(buffer.len(), |index| index + 1);
        if count > *budget {
            return Err(io::Error::other("HTTP header/trailer size limit exceeded"));
        }
        line.extend_from_slice(&buffer[..count]);
        *budget -= count;
        reader.consume(count);
        if line.ends_with(b"\n") {
            if !line.ends_with(b"\r\n") {
                return Err(io::Error::other("HTTP line requires CRLF"));
            }
            line.truncate(line.len() - 2);
            return Ok(line);
        }
    }
}

fn parse_response(reader: &mut impl BufRead, max: usize) -> io::Result<Response> {
    let mut budget = 32 << 10;
    let status = line(reader, &mut budget)?;
    let status = std::str::from_utf8(&status).map_err(io::Error::other)?;
    let mut parts = status.splitn(3, ' ');
    if !matches!(parts.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err(io::Error::other("unsupported HTTP response version"));
    }
    let code = parts
        .next()
        .filter(|value| value.len() == 3)
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|code| (200..=599).contains(code))
        .ok_or_else(|| io::Error::other("unsupported HTTP response status"))?;
    let mut headers = BTreeMap::new();
    let mut content_length = None;
    let mut chunked = false;
    let mut count = 0;
    loop {
        let header = line(reader, &mut budget)?;
        if header.is_empty() {
            break;
        }
        count += 1;
        if count > 128 {
            return Err(io::Error::other("HTTP header count limit exceeded"));
        }
        let header = std::str::from_utf8(&header).map_err(io::Error::other)?;
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| io::Error::other("invalid HTTP header"))?;
        if !token(name)
            || value
                .bytes()
                .any(|byte| (byte < 32 && byte != b'\t') || byte == 127)
        {
            return Err(io::Error::other("invalid HTTP header"));
        }
        let value = value.trim();
        let lower = name.to_ascii_lowercase();
        if lower == "content-length" {
            if content_length.is_some() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(io::Error::other("ambiguous HTTP content length"));
            }
            content_length = Some(value.parse::<usize>().map_err(io::Error::other)?);
        }
        if lower == "transfer-encoding" {
            if chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(io::Error::other("unsupported HTTP transfer encoding"));
            }
            chunked = true;
        }
        if lower == "content-encoding" && !value.eq_ignore_ascii_case("identity") {
            return Err(io::Error::other(
                "compressed HTTP responses are unsupported",
            ));
        }
        headers.insert(name.to_owned(), value.to_owned());
    }
    if chunked && content_length.is_some() {
        return Err(io::Error::other("conflicting HTTP body framing"));
    }
    let mut body = Vec::new();
    if !matches!(code, 204 | 304) {
        if chunked {
            loop {
                let size = line(reader, &mut budget)?;
                let size = std::str::from_utf8(&size).map_err(io::Error::other)?;
                let size = size.split(';').next().unwrap_or_default();
                if size.is_empty() || !size.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(io::Error::other("invalid HTTP chunk size"));
                }
                let size = usize::from_str_radix(size, 16).map_err(io::Error::other)?;
                if size == 0 {
                    while !line(reader, &mut budget)?.is_empty() {}
                    break;
                }
                if size > max.saturating_sub(body.len()) {
                    return Err(io::Error::other("HTTP response body limit exceeded"));
                }
                let start = body.len();
                body.resize(start + size, 0);
                reader.read_exact(&mut body[start..])?;
                let mut separator = [0; 2];
                reader.read_exact(&mut separator)?;
                if separator != *b"\r\n" {
                    return Err(io::Error::other("invalid HTTP chunk terminator"));
                }
            }
        } else if let Some(size) = content_length {
            if size > max {
                return Err(io::Error::other("HTTP response body limit exceeded"));
            }
            body.resize(size, 0);
            reader.read_exact(&mut body)?;
        } else {
            reader.take(max as u64 + 1).read_to_end(&mut body)?;
            if body.len() > max {
                return Err(io::Error::other("HTTP response body limit exceeded"));
            }
        }
    }
    Ok(Response {
        code,
        headers,
        body,
    })
}

fn token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

fn request(
    target: &Target,
    method: &str,
    body: &[u8],
    headers: Option<Table>,
    max: usize,
) -> mlua::Result<Vec<u8>> {
    if !token(method) || method.len() > 32 || body.len() > max {
        return Err(error("invalid or oversized HTTP request"));
    }
    let mut request = format!("{method} {} HTTP/1.1\r\nHost: {}\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\nContent-Length: {}\r\n", target.path, target.authority, body.len()).into_bytes();
    if let Some(headers) = headers {
        let mut count = 0;
        for header in headers.pairs::<String, String>() {
            let (name, value) = header?;
            count += 1;
            if count > 128 || !token(&name) || value.bytes().any(|byte| byte < 32 || byte == 127) {
                return Err(error("invalid HTTP request header"));
            }
            if [
                "host",
                "content-length",
                "transfer-encoding",
                "connection",
                "accept-encoding",
            ]
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
            {
                return Err(error("HTTP framing and transport headers are host-managed"));
            }
            if request
                .len()
                .saturating_add(name.len())
                .saturating_add(value.len())
                .saturating_add(4)
                > 32 << 10
            {
                return Err(error("HTTP request headers limit exceeded"));
            }
            request.extend_from_slice(name.as_bytes());
            request.extend_from_slice(b": ");
            request.extend_from_slice(value.as_bytes());
            request.extend_from_slice(b"\r\n");
        }
    }
    request.extend_from_slice(b"\r\n");
    request.extend_from_slice(body);
    Ok(request)
}

pub(crate) fn install(
    lua: &Lua,
    c4: &Table,
    config: Option<&NetworkConfig>,
) -> mlua::Result<Rc<RefCell<HttpStore>>> {
    let store = Rc::new(RefCell::new(HttpStore {
        config: config.cloned(),
        jobs: BTreeMap::new(),
        next_ticket: 1,
        timeout: Duration::from_secs(20),
    }));
    let get = store.clone();
    c4.set(
        "urlGet",
        lua.create_function(
            move |_,
                  (_this, url, headers, fail, callback): (
                Table,
                String,
                Option<Table>,
                Option<bool>,
                Option<Function>,
            )| {
                let mut store = get.borrow_mut();
                let config = store
                    .config
                    .as_ref()
                    .ok_or_else(|| error("driver networking is not enabled"))?;
                let target = Target::parse(&url, config)?;
                let request = request(&target, "GET", &[], headers, config.max_pending_bytes)?;
                store.start(target, request, callback, fail.unwrap_or(true))
            },
        )?,
    )?;
    for (name, method) in [("urlPost", "POST"), ("urlPut", "PUT")] {
        let send = store.clone();
        c4.set(
            name,
            lua.create_function(
                move |_,
                      (_this, url, body, headers, fail, callback): (
                    Table,
                    String,
                    mlua::String,
                    Option<Table>,
                    Option<bool>,
                    Option<Function>,
                )| {
                    let mut store = send.borrow_mut();
                    let config = store
                        .config
                        .as_ref()
                        .ok_or_else(|| error("driver networking is not enabled"))?;
                    let target = Target::parse(&url, config)?;
                    let request = request(
                        &target,
                        method,
                        &body.as_bytes(),
                        headers,
                        config.max_pending_bytes,
                    )?;
                    store.start(target, request, callback, fail.unwrap_or(true))
                },
            )?,
        )?;
    }
    let cancel = store.clone();
    c4.set(
        "urlCancel",
        lua.create_function(move |_, (_this, ticket): (Table, u32)| {
            let store = cancel.borrow();
            let Some(job) = store.jobs.get(&ticket) else {
                return Ok(false);
            };
            if job.control.canceled.load(Ordering::SeqCst) {
                return Ok(false);
            }
            job.control.cancel();
            Ok(true)
        })?,
    )?;
    let cancel_all = store.clone();
    c4.set(
        "urlCancelAll",
        lua.create_function(move |lua, _this: Table| {
            let tickets = lua.create_table()?;
            let mut index = 1;
            for (&ticket, job) in &cancel_all.borrow().jobs {
                if !job.control.canceled.load(Ordering::SeqCst) {
                    job.control.cancel();
                    tickets.set(index, ticket)?;
                    index += 1;
                }
            }
            Ok(tickets)
        })?,
    )?;
    let tickets = store.clone();
    c4.set(
        "urlGetTickets",
        lua.create_function(move |lua, _this: Table| {
            let table = lua.create_table()?;
            for (index, (&ticket, _)) in tickets
                .borrow()
                .jobs
                .iter()
                .filter(|(_, job)| !job.control.canceled.load(Ordering::SeqCst))
                .enumerate()
            {
                table.set(index + 1, ticket)?;
            }
            Ok(table)
        })?,
    )?;
    let timeout = store.clone();
    c4.set(
        "urlSetTimeout",
        lua.create_function(move |_, (_this, seconds): (Table, u32)| {
            if !(1..=300).contains(&seconds) {
                return Err(error("HTTP timeout must be between 1 and 300 seconds"));
            }
            timeout.borrow_mut().timeout = Duration::from_secs(u64::from(seconds));
            Ok(())
        })?,
    )?;
    Ok(store)
}

pub(crate) fn poll(lua: &Lua, store: &Rc<RefCell<HttpStore>>) -> mlua::Result<u32> {
    let tickets = store.borrow().jobs.keys().copied().collect::<Vec<_>>();
    let mut callbacks = 0;
    for ticket in tickets {
        let result = match store
            .borrow()
            .jobs
            .get(&ticket)
            .map(|job| job.response.try_recv())
        {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Disconnected)) => Err("HTTP worker disconnected".into()),
            _ => continue,
        };
        let job = store
            .borrow_mut()
            .jobs
            .remove(&ticket)
            .expect("selected HTTP job");
        let _ = job.thread.join();
        if job.control.canceled.load(Ordering::SeqCst) {
            continue;
        }
        let (response, failure) = match result {
            Ok(response) => {
                let failure = if job.fail_on_error && response.code >= 400 {
                    Some(format!("HTTP response status {}", response.code))
                } else {
                    None
                };
                (response, failure)
            }
            Err(error) => (
                Response {
                    code: 0,
                    headers: BTreeMap::new(),
                    body: Vec::new(),
                },
                Some(error),
            ),
        };
        let callback = match job.callback {
            Some(callback) => Some(callback),
            None => match lua.globals().get::<Value>("ReceivedAsync")? {
                Value::Nil => None,
                Value::Function(callback) => Some(callback),
                _ => return Err(error("ReceivedAsync is not a function")),
            },
        };
        if let Some(callback) = callback {
            let headers = lua.create_table()?;
            for (name, value) in response.headers {
                headers.set(name, value)?;
            }
            callback.call::<()>((
                ticket,
                lua.create_string(response.body)?,
                response.code,
                headers,
                failure,
            ))?;
            callbacks += 1;
        }
    }
    Ok(callbacks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_framing_is_bounded_and_binary_safe() {
        let response = parse_response(&mut io::Cursor::new(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-Test: a\r\n\r\n3\r\na\0b\r\n0\r\nX-Trailer: ignored\r\n\r\n"), 3).unwrap();
        assert_eq!(response.code, 200);
        assert_eq!(response.body, b"a\0b");
        for wire in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 3\r\n\r\nabc"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\na"[..],
            &b"HTTP/1.1 200 OK\nContent-Length: 3\r\n\r\nabc"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n"[..],
        ] {
            assert!(parse_response(&mut io::Cursor::new(wire), 3).is_err());
        }
    }
}
