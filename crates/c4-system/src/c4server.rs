//! Runnable c4server composition: TCP MIB service and optional native SSDP.

use crate::buttons::ButtonAction;
use crate::input_devices::{InputDeviceConfig, InputDevices};
use crate::server_discovery::{ServerDiscovery, ServerDiscoveryConfig};
use crate::{
    ButtonState, Message, ServerConfig, ServerReport, SystemAdapter, SystemServer, SystemService,
};
use std::io;
use std::net::SocketAddr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct C4ServerConfig {
    pub server: ServerConfig,
    pub version: String,
    pub discovery: Option<ServerDiscoveryConfig>,
    pub input: Option<InputDeviceConfig>,
}

impl Default for C4ServerConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            version: format!("OpenControl-{}", env!("CARGO_PKG_VERSION")),
            discovery: None,
            input: None,
        }
    }
}

type SharedDiscovery = Arc<Mutex<Option<ServerDiscovery>>>;
type SharedInput = Arc<Mutex<Option<InputDevices>>>;

struct StopOnExit(Arc<AtomicBool>);
impl Drop for StopOnExit {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct InputReport {
    pub actions: u64,
    pub failures: u64,
    pub reboot_requests: u64,
    pub power_off_requests: u64,
    pub last_error: Option<String>,
}

struct RuntimeAdapter {
    discovery: SharedDiscovery,
    input: SharedInput,
}

impl SystemAdapter for RuntimeAdapter {
    // SystemServer delivers traps to every active TCP client before this hook.
    fn broadcast_trap(&mut self, _: &Message) -> io::Result<()> {
        Ok(())
    }

    fn identify_discovery(&mut self) -> io::Result<()> {
        let mut discovery = self
            .discovery
            .lock()
            .map_err(|_| io::Error::other("discovery lock poisoned"))?;
        match discovery.as_mut() {
            Some(discovery) => discovery.identify().map_err(io::Error::other),
            None => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "discovery is not configured",
            )),
        }
    }

    fn drain_button_input(&mut self, max_bytes: usize) -> io::Result<usize> {
        match self
            .input
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))?
            .as_mut()
        {
            Some(input) => input.drain(max_bytes),
            None => Ok(0),
        }
    }
    fn button_state_changed(&mut self, state: ButtonState) -> io::Result<()> {
        if let Some(input) = self
            .input
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))?
            .as_mut()
        {
            input.state_changed(state)?;
        }
        Ok(())
    }
}

/// Binding validates configuration and opens sockets without advertising.
/// `run` advertises only after both listeners exist, and withdraws on every
/// normal/error exit. All spawned workers are joined before it returns.
pub struct C4ServerRuntime {
    server: Arc<SystemServer<RuntimeAdapter>>,
    discovery: SharedDiscovery,
    input: SharedInput,
    input_report: Arc<Mutex<InputReport>>,
    running: AtomicBool,
}

impl C4ServerRuntime {
    pub fn bind(config: C4ServerConfig) -> io::Result<Self> {
        Self::bind_inner(config, None)
    }

    /// Embed an already-open, nonblocking input source (for example a supervisor
    /// stream). Readers must obey InputDevices' prompt-return contract.
    pub fn bind_with_input(config: C4ServerConfig, input: InputDevices) -> io::Result<Self> {
        if config.input.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "select configured files or supplied input readers",
            ));
        }
        Self::bind_inner(config, Some(input))
    }

    fn bind_inner(
        config: C4ServerConfig,
        supplied_input: Option<InputDevices>,
    ) -> io::Result<Self> {
        let service = SystemService::with_limit(config.version, config.server.max_frame_bytes)
            .map_err(io::Error::other)?;
        if let Some(discovery) = &config.discovery {
            discovery.validate().map_err(io::Error::other)?;
        }
        if let Some(input) = &config.input {
            input.validate()?;
        }
        let discovery = Arc::new(Mutex::new(None));
        let input = Arc::new(Mutex::new(None));
        let server = Arc::new(SystemServer::bind(
            config.server,
            service,
            RuntimeAdapter {
                discovery: discovery.clone(),
                input: input.clone(),
            },
        )?);
        *input
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))? = match supplied_input {
            Some(input) => Some(input),
            None => config.input.map(InputDevices::open).transpose()?,
        };
        *discovery
            .lock()
            .map_err(|_| io::Error::other("discovery lock poisoned"))? = config
            .discovery
            .map(ServerDiscovery::bind)
            .transpose()
            .map_err(io::Error::other)?;
        Ok(Self {
            server,
            discovery,
            input,
            input_report: Arc::new(Mutex::new(InputReport::default())),
            running: AtomicBool::new(false),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.server.local_addr()
    }

    pub fn discovery_addr(&self) -> io::Result<Option<SocketAddr>> {
        self.discovery
            .lock()
            .map_err(|_| io::Error::other("discovery lock poisoned"))?
            .as_ref()
            .map(ServerDiscovery::local_addr)
            .transpose()
            .map_err(io::Error::other)
    }

    pub fn snapshot(&self) -> io::Result<ServerReport> {
        self.server.snapshot()
    }

    pub fn input_report(&self) -> io::Result<InputReport> {
        Ok(self
            .input_report
            .lock()
            .map_err(|_| io::Error::other("input report lock poisoned"))?
            .clone())
    }

    pub fn run(&self, stop: Arc<AtomicBool>) -> io::Result<ServerReport> {
        // One run per instance: discovery shutdown is terminal.
        if self.running.swap(true, Ordering::AcqRel) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "c4server has already run",
            ));
        }
        let outcome = self.run_inner(stop);
        let withdrawal = self
            .discovery
            .lock()
            .map_err(|_| io::Error::other("discovery lock poisoned"))?
            .as_mut()
            .map(ServerDiscovery::shutdown)
            .transpose()
            .map_err(io::Error::other);
        match (outcome, withdrawal) {
            (Err(run), Err(shutdown)) => Err(io::Error::other(format!(
                "{run}; discovery shutdown: {shutdown}"
            ))),
            (Err(error), _) | (_, Err(error)) => Err(error),
            (Ok(report), Ok(_)) => Ok(report),
        }
    }

    fn run_inner(&self, stop: Arc<AtomicBool>) -> io::Result<ServerReport> {
        if stop.load(Ordering::Acquire) {
            return self.server.snapshot();
        }
        let configured = {
            let mut discovery = self
                .discovery
                .lock()
                .map_err(|_| io::Error::other("discovery lock poisoned"))?;
            if let Some(discovery) = discovery.as_mut() {
                discovery.announce().map_err(io::Error::other)?;
                true
            } else {
                false
            }
        };
        let input_configured = self
            .input
            .lock()
            .map_err(|_| io::Error::other("input lock poisoned"))?
            .is_some();
        let worker = if configured || input_configured {
            let discovery = self.discovery.clone();
            let input = self.input.clone();
            let input_report = self.input_report.clone();
            let server = self.server.clone();
            let worker_stop = stop.clone();
            Some(
                thread::Builder::new()
                    .name("c4server-events".into())
                    .spawn(move || {
                        // A caller-supplied reader may panic. Always stop the
                        // TCP host so it can join and report a failed worker.
                        let _stop_on_exit = StopOnExit(worker_stop.clone());
                        let clock = Instant::now();
                        let result = (|| -> io::Result<()> {
                            while !worker_stop.load(Ordering::Acquire) {
                                if let Some(discovery) = discovery
                                    .lock()
                                    .map_err(|_| io::Error::other("discovery lock poisoned"))?
                                    .as_mut()
                                {
                                    discovery.poll().map_err(io::Error::other)?;
                                }
                                let actions = {
                                    let mut input = input
                                        .lock()
                                        .map_err(|_| io::Error::other("input lock poisoned"))?;
                                    match input.as_mut() {
                                        Some(input) => input.poll(
                                            clock
                                                .elapsed()
                                                .as_millis()
                                                .try_into()
                                                .map_err(io::Error::other)?,
                                        )?,
                                        None => Vec::new(),
                                    }
                                };
                                // Release the device lock before taking SystemServer's
                                // state lock: MIB resume acquires these in reverse order.
                                for action in actions {
                                    let outcome = match action {
                                        ButtonAction::Trap(ref message) => {
                                            server.broadcast_trap(message)
                                        }
                                        ButtonAction::Identify => server.identify_discovery(),
                                        ButtonAction::RebootRequested
                                        | ButtonAction::PowerOffRequested => Ok(()),
                                    };
                                    let mut report = input_report.lock().map_err(|_| {
                                        io::Error::other("input report lock poisoned")
                                    })?;
                                    report.actions = report.actions.saturating_add(1);
                                    match action {
                                        ButtonAction::RebootRequested => {
                                            report.reboot_requests =
                                                report.reboot_requests.saturating_add(1)
                                        }
                                        ButtonAction::PowerOffRequested => {
                                            report.power_off_requests =
                                                report.power_off_requests.saturating_add(1)
                                        }
                                        _ => {}
                                    }
                                    if let Err(error) = outcome {
                                        report.failures = report.failures.saturating_add(1);
                                        report.last_error = Some(error.to_string());
                                    }
                                }
                                thread::sleep(Duration::from_millis(10));
                            }
                            Ok(())
                        })();
                        if result.is_err() {
                            worker_stop.store(true, Ordering::Release);
                        }
                        result
                    })?,
            )
        } else {
            None
        };
        let result = self.server.run(stop.clone());
        stop.store(true, Ordering::Release);
        let discovery_result = match worker {
            Some(worker) => worker
                .join()
                .map_err(|_| io::Error::other("c4server event worker panicked"))
                .and_then(|r| r),
            None => Ok(()),
        };
        match (result, discovery_result) {
            (Err(tcp), Err(discovery)) => {
                Err(io::Error::other(format!("{tcp}; discovery: {discovery}")))
            }
            (Err(error), _) | (_, Err(error)) => Err(error),
            (Ok(report), Ok(())) => Ok(report),
        }
    }
}
