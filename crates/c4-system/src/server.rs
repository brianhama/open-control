//! Optional TCP host for the bounded raw-MIB subset. Binding is explicit.
use crate::protocol::{DEFAULT_MAX_FRAME_BYTES, FrameDecoder, Message, parse_request};
use crate::service::{ButtonState, SystemAdapter, SystemService};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Clients = Arc<Mutex<HashMap<u64, Arc<Mutex<TcpStream>>>>>;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    pub max_clients: usize,
    pub max_frame_bytes: usize,
    pub read_poll_interval: Duration,
    pub write_timeout: Duration,
}
impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:15116".parse().expect("literal address"),
            max_clients: 16,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
            read_poll_interval: Duration::from_millis(100),
            write_timeout: Duration::from_secs(1),
        }
    }
}
impl ServerConfig {
    fn validate(&self) -> io::Result<()> {
        if !(1..=4096).contains(&self.max_clients)
            || !(1..=16 * 1024 * 1024).contains(&self.max_frame_bytes)
            || self.read_poll_interval.is_zero()
            || self.read_poll_interval > Duration::from_secs(1)
            || self.write_timeout.is_zero()
            || self.write_timeout > Duration::from_secs(60)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid MIB server resource bounds",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerReport {
    pub local_addr: SocketAddr,
    pub accepted_connections: u64,
    pub rejected_connections: u64,
    pub active_connections: usize,
    pub handled_requests: u64,
    pub protocol_errors: u64,
    pub effect_failures: u64,
    pub worker_failures: u64,
    pub button_state: ButtonState,
}
#[derive(Default)]
struct Metrics {
    accepted: AtomicU64,
    rejected: AtomicU64,
    handled: AtomicU64,
    protocol_errors: AtomicU64,
    effect_failures: AtomicU64,
    worker_failures: AtomicU64,
}
struct State<A> {
    service: SystemService,
    adapter: A,
}

/// A caller-bound TCP service. The server broadcasts traps to its active
/// clients, and forwards logical effects to the supplied adapter. It never
/// opens discovery multicast sockets or invokes operating-system commands.
pub struct SystemServer<A> {
    listener: TcpListener,
    config: ServerConfig,
    state: Arc<Mutex<State<A>>>,
    clients: Clients,
    metrics: Arc<Metrics>,
    running: AtomicBool,
}
impl<A: SystemAdapter + Send + 'static> SystemServer<A> {
    pub fn bind(config: ServerConfig, service: SystemService, adapter: A) -> io::Result<Self> {
        config.validate()?;
        if service.max_frame_bytes() != config.max_frame_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "service and server frame bounds must match",
            ));
        }
        let listener = TcpListener::bind(config.listen)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            config,
            state: Arc::new(Mutex::new(State { service, adapter })),
            clients: Arc::new(Mutex::new(HashMap::new())),
            metrics: Arc::new(Metrics::default()),
            running: AtomicBool::new(false),
        })
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
    pub fn with_adapter<R>(&self, inspect: impl FnOnce(&A) -> R) -> io::Result<R> {
        Ok(inspect(&lock(&self.state)?.adapter))
    }
    /// Publish a locally generated hardware trap through the same serialized
    /// writers as network-generated notifications. Effects retain the adapter
    /// ordering used by the request dispatcher.
    pub fn broadcast_trap(&self, message: &Message) -> io::Result<()> {
        if message.kind != crate::MessageKind::Trap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a trap",
            ));
        }
        let mut state = lock(&self.state)?;
        NetworkAdapter {
            clients: &self.clients,
            adapter: &mut state.adapter,
            config: &self.config,
        }
        .broadcast_trap(message)
    }

    /// Trigger the configured discovery identify effect for a physical button.
    pub fn identify_discovery(&self) -> io::Result<()> {
        lock(&self.state)?.adapter.identify_discovery()
    }
    pub fn snapshot(&self) -> io::Result<ServerReport> {
        let button_state = lock(&self.state)?.service.button_state();
        Ok(ServerReport {
            local_addr: self.local_addr()?,
            accepted_connections: self.metrics.accepted.load(Ordering::Relaxed),
            rejected_connections: self.metrics.rejected.load(Ordering::Relaxed),
            active_connections: lock(&self.clients)?.len(),
            handled_requests: self.metrics.handled.load(Ordering::Relaxed),
            protocol_errors: self.metrics.protocol_errors.load(Ordering::Relaxed),
            effect_failures: self.metrics.effect_failures.load(Ordering::Relaxed),
            worker_failures: self.metrics.worker_failures.load(Ordering::Relaxed),
            button_state,
        })
    }
    /// Runs until shutdown or an accept/spawn error. Workers are bounded, reaped
    /// during service, and joined before return. Inspect the adapter after run
    /// to obtain a RecordingAdapter's bounded effect log.
    pub fn run(&self, shutdown: Arc<AtomicBool>) -> io::Result<ServerReport> {
        if self
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "MIB server is already running",
            ));
        }
        struct Running<'a>(&'a AtomicBool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _running = Running(&self.running);
        let mut workers: Vec<JoinHandle<()>> = Vec::new();
        let mut next_id = 0u64;
        let accepted = loop {
            reap(&mut workers, &self.metrics);
            if shutdown.load(Ordering::Acquire) {
                break Ok(());
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let mut clients = match lock(&self.clients) {
                        Ok(clients) => clients,
                        Err(error) => break Err(error),
                    };
                    if clients.len() >= self.config.max_clients {
                        self.metrics.rejected.fetch_add(1, Ordering::Relaxed);
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    }
                    next_id = next_id.wrapping_add(1);
                    let id = next_id;
                    let prepared = (|| -> io::Result<_> {
                        stream.set_read_timeout(Some(self.config.read_poll_interval))?;
                        stream.set_nodelay(true)?;
                        Ok(Arc::new(Mutex::new(stream.try_clone()?)))
                    })();
                    let writer = match prepared {
                        Ok(writer) => writer,
                        Err(error) => break Err(error),
                    };
                    clients.insert(id, writer.clone());
                    drop(clients);
                    let context = WorkerContext {
                        state: self.state.clone(),
                        clients: self.clients.clone(),
                        metrics: self.metrics.clone(),
                        shutdown: shutdown.clone(),
                        config: self.config.clone(),
                    };
                    match thread::Builder::new()
                        .name(format!("c4-mib-{id}"))
                        .spawn(move || {
                            worker(stream, id, writer, context);
                        }) {
                        Ok(handle) => {
                            workers.push(handle);
                            self.metrics.accepted.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(error) => {
                            if let Ok(mut clients) = lock(&self.clients) {
                                clients.remove(&id);
                            }
                            break Err(error);
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break Err(error),
            }
        };
        // Wake all readers even when the application did not set its stop flag.
        if let Ok(clients) = lock(&self.clients) {
            for stream in clients.values() {
                if let Ok(stream) = lock(stream) {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        }
        for worker in workers {
            if worker.join().is_err() {
                self.metrics.worker_failures.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Ok(mut clients) = lock(&self.clients) {
            clients.clear();
        }
        accepted?;
        self.snapshot()
    }
}
fn reap(workers: &mut Vec<JoinHandle<()>>, metrics: &Metrics) {
    let mut index = 0;
    while index < workers.len() {
        if workers[index].is_finished() {
            if workers.swap_remove(index).join().is_err() {
                metrics.worker_failures.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            index += 1;
        }
    }
}
struct WorkerContext<A> {
    state: Arc<Mutex<State<A>>>,
    clients: Clients,
    metrics: Arc<Metrics>,
    shutdown: Arc<AtomicBool>,
    config: ServerConfig,
}
fn worker<A: SystemAdapter + Send>(
    mut stream: TcpStream,
    id: u64,
    writer: Arc<Mutex<TcpStream>>,
    context: WorkerContext<A>,
) {
    let WorkerContext {
        state,
        clients,
        metrics,
        shutdown,
        config,
    } = context;
    let mut decoder = FrameDecoder::new(config.max_frame_bytes);
    let mut buffer = [0u8; 4096];
    'connection: while !shutdown.load(Ordering::Acquire) {
        let size = match stream.read(&mut buffer) {
            Ok(0) => {
                if decoder.finish().is_err() {
                    metrics.protocol_errors.fetch_add(1, Ordering::Relaxed);
                }
                break;
            }
            Ok(size) => size,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        };
        let frames = match decoder.push(&buffer[..size]) {
            Ok(frames) => frames,
            Err(_) => {
                metrics.protocol_errors.fetch_add(1, Ordering::Relaxed);
                break;
            }
        };
        for frame in frames {
            let request = match parse_request(&frame, config.max_frame_bytes) {
                Ok(request) => request,
                Err(_) => {
                    metrics.protocol_errors.fetch_add(1, Ordering::Relaxed);
                    break 'connection;
                }
            };
            let result = match lock(&state) {
                Ok(mut shared) => {
                    let State { service, adapter } = &mut *shared;
                    service.handle(
                        &request,
                        &mut NetworkAdapter {
                            clients: &clients,
                            adapter,
                            config: &config,
                        },
                    )
                }
                Err(_) => {
                    metrics.worker_failures.fetch_add(1, Ordering::Relaxed);
                    break 'connection;
                }
            };
            let result = match result {
                Ok(result) => result,
                Err(_) => {
                    metrics.protocol_errors.fetch_add(1, Ordering::Relaxed);
                    break 'connection;
                }
            };
            metrics.handled.fetch_add(1, Ordering::Relaxed);
            metrics.effect_failures.fetch_add(
                result.effects.iter().filter(|e| !e.succeeded).count() as u64,
                Ordering::Relaxed,
            );
            if let Some(response) = result.response {
                match response
                    .encode(config.max_frame_bytes)
                    .map_err(io::Error::other)
                    .and_then(|bytes| send(&writer, &bytes, config.write_timeout))
                {
                    Ok(()) => {}
                    Err(_) => break 'connection,
                }
            }
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    if let Ok(mut clients) = lock(&clients) {
        clients.remove(&id);
    }
}
struct NetworkAdapter<'a, A> {
    clients: &'a Clients,
    adapter: &'a mut A,
    config: &'a ServerConfig,
}
impl<A: SystemAdapter> SystemAdapter for NetworkAdapter<'_, A> {
    fn broadcast_trap(&mut self, message: &Message) -> io::Result<()> {
        let bytes = message
            .encode(self.config.max_frame_bytes)
            .map_err(io::Error::other)?;
        let clients: Vec<_> = lock(self.clients)?
            .iter()
            .map(|(id, stream)| (*id, stream.clone()))
            .collect();
        let mut failed = Vec::new();
        for (id, stream) in clients {
            if send(&stream, &bytes, self.config.write_timeout).is_err() {
                if let Ok(stream) = lock(&stream) {
                    let _ = stream.shutdown(Shutdown::Both);
                }
                failed.push(id);
            }
        }
        if !failed.is_empty() {
            let mut clients = lock(self.clients)?;
            for id in &failed {
                clients.remove(id);
            }
        }
        let observed = self.adapter.broadcast_trap(message);
        if !failed.is_empty() {
            return Err(io::Error::other(format!(
                "{} MIB trap recipient(s) failed",
                failed.len()
            )));
        }
        observed
    }
    fn identify_discovery(&mut self) -> io::Result<()> {
        self.adapter.identify_discovery()
    }
    fn drain_button_input(&mut self, max_bytes: usize) -> io::Result<usize> {
        self.adapter.drain_button_input(max_bytes)
    }
    fn button_state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        self.adapter.button_state_changed(state)
    }
}
fn send(stream: &Mutex<TcpStream>, bytes: &[u8], timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut stream = lock_until(stream, deadline)?;
    let mut remaining = bytes;
    while !remaining.is_empty() {
        let time = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "MIB write deadline"))?;
        stream.set_write_timeout(Some(time))?;
        match stream.write(remaining) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "MIB connection stopped accepting bytes",
                ));
            }
            Ok(size) => remaining = &remaining[size..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
fn lock_until<T>(mutex: &Mutex<T>, deadline: Instant) -> io::Result<MutexGuard<'_, T>> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(io::Error::other("MIB writer lock poisoned"));
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "MIB writer lock deadline",
                    ));
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
fn lock<T>(mutex: &Mutex<T>) -> io::Result<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| io::Error::other("MIB server state lock poisoned"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_contended_writer_cannot_hold_a_frame_past_its_lock_deadline() {
        let mutex = Arc::new(Mutex::new(()));
        let held = mutex.lock().unwrap();
        let other = mutex.clone();
        let (send, receive) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let result = lock_until(&other, Instant::now() + Duration::from_millis(30));
            send.send(result.err().map(|error| error.kind())).unwrap();
        });
        assert_eq!(
            receive.recv_timeout(Duration::from_secs(2)).unwrap(),
            Some(io::ErrorKind::TimedOut)
        );
        drop(held);
        worker.join().unwrap();
        assert!(lock_until(&mutex, Instant::now() + Duration::from_millis(30)).is_ok());
    }
}
