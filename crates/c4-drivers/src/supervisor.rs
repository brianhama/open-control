use crate::{
    RuntimeConfig, WorkerRequest, WorkerResponse,
    device_channel::WorkerPacket,
    worker::{MAX_WORKER_FRAME, encode_bounded, read_frame, write_frame},
};
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct WorkerLimits {
    pub deadline: Duration,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
}
impl Default for WorkerLimits {
    fn default() -> Self {
        Self {
            deadline: Duration::from_secs(5),
            max_request_bytes: MAX_WORKER_FRAME,
            max_response_bytes: MAX_WORKER_FRAME,
        }
    }
}

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error("invalid worker limits")]
    InvalidLimits,
    #[error("worker I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("worker request/response: {0}")]
    Protocol(String),
    #[error(
        "worker exceeded {timeout_ms}ms deadline and was killed and reaped; pending effects are unavailable"
    )]
    Deadline { timeout_ms: u128 },
    #[error("worker is unavailable; process was stopped and pending effects may be unavailable")]
    Unavailable,
}

/// One private driver process, with a wall-clock deadline for every operation.
/// Any timeout or transport failure invalidates and kills/reaps the worker.
/// Drop also kills/reaps it. These APIs never report device delivery.
pub struct SupervisedDriver {
    child: Option<Child>,
    requests: Option<SyncSender<Vec<u8>>>,
    responses: Option<Receiver<Result<Vec<u8>, String>>>,
    io_threads: Vec<JoinHandle<()>>,
    limits: WorkerLimits,
}

impl SupervisedDriver {
    /// Try JIT once, then a fresh PUC worker only after proven pre-source
    /// creation/setup failure. Transport errors and timeouts are phase-unknown
    /// and never retried. The first worker is killed/reaped before replacement.
    pub fn spawn_with_jit_fallback(
        jit_worker: impl AsRef<Path>,
        puc_worker: impl AsRef<Path>,
        package_path: impl AsRef<Path>,
        config: RuntimeConfig,
        limits: WorkerLimits,
    ) -> Result<(Self, WorkerResponse), WorkerError> {
        let deadline = Instant::now()
            .checked_add(limits.deadline)
            .ok_or(WorkerError::InvalidLimits)?;
        let reason = match Self::launch(jit_worker, limits.clone()) {
            Ok(mut worker) => {
                let response = worker.request_before(
                    WorkerRequest::Initialize {
                        path: package_path.as_ref().to_owned(),
                        config: Box::new(config.clone()),
                    },
                    deadline,
                )?;
                let Some(reason) = response.safe_jit_fallback() else {
                    return Ok((worker, response));
                };
                worker.stop();
                reason
            }
            // launch never sends Initialize, so these failures cannot have
            // executed driver source. Invalid global limits do not retry.
            Err(WorkerError::Io(_)) => crate::JitSetupFailure::WorkerLaunch,
            Err(error) => return Err(error),
        };
        let mut worker = Self::launch(puc_worker, limits)?;
        let response = worker.request_before(
            WorkerRequest::InitializePucFallback {
                path: package_path.as_ref().to_owned(),
                config: Box::new(config),
                reason,
            },
            deadline,
        )?;
        Ok((worker, response))
    }

    pub fn spawn(
        worker_binary: impl AsRef<Path>,
        package_path: impl AsRef<Path>,
        config: RuntimeConfig,
        limits: WorkerLimits,
    ) -> Result<(Self, WorkerResponse), WorkerError> {
        let mut supervisor = Self::launch(worker_binary, limits)?;
        let initialized = supervisor.request(WorkerRequest::Initialize {
            path: package_path.as_ref().to_owned(),
            config: Box::new(config),
        })?;
        Ok((supervisor, initialized))
    }

    /// Start a supervised process before Initialize, so a router can register
    /// its actual identity while top-level Lua source is executing.
    pub fn launch(
        worker_binary: impl AsRef<Path>,
        limits: WorkerLimits,
    ) -> Result<Self, WorkerError> {
        if limits.deadline.is_zero()
            || limits.max_request_bytes == 0
            || limits.max_request_bytes > MAX_WORKER_FRAME
            || limits.max_response_bytes == 0
            || limits.max_response_bytes > MAX_WORKER_FRAME
        {
            return Err(WorkerError::InvalidLimits);
        }
        let mut command = Command::new(worker_binary.as_ref());
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let mut stdout = child.stdout.take().expect("piped stdout");
        let (send_request, receive_request) = mpsc::sync_channel::<Vec<u8>>(1);
        let (send_response, receive_response) = mpsc::sync_channel(1);
        let max_response = limits.max_response_bytes;
        let write_errors = send_response.clone();
        let writer = thread::Builder::new()
            .name("c4-driver-input".into())
            .spawn(move || {
                while let Ok(request) = receive_request.recv() {
                    if let Err(error) = write_frame(&mut stdin, &request) {
                        let _ = write_errors.send(Err(error.to_string()));
                        return;
                    }
                }
            });
        let writer = match writer {
            Ok(thread) => thread,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.into());
            }
        };
        let reader = thread::Builder::new()
            .name("c4-driver-output".into())
            .spawn(move || {
                loop {
                    let response =
                        read_frame(&mut stdout, max_response).map_err(|error| error.to_string());
                    let failed = response.is_err();
                    if send_response.send(response).is_err() || failed {
                        return;
                    }
                }
            });
        let reader = match reader {
            Ok(reader) => reader,
            Err(error) => {
                drop(send_request);
                drop(receive_response);
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                return Err(error.into());
            }
        };
        Ok(Self {
            child: Some(child),
            requests: Some(send_request),
            responses: Some(receive_response),
            io_threads: vec![writer, reader],
            limits,
        })
    }

    pub fn request(&mut self, request: WorkerRequest) -> Result<WorkerResponse, WorkerError> {
        self.request_before(request, Instant::now() + self.limits.deadline)
    }

    fn request_before(
        &mut self,
        request: WorkerRequest,
        deadline: Instant,
    ) -> Result<WorkerResponse, WorkerError> {
        if matches!(
            request,
            WorkerRequest::HostReply { .. }
                | WorkerRequest::ReentrantCommand { .. }
                | WorkerRequest::ReentrantWatchedVariable { .. }
        ) {
            return Err(WorkerError::Protocol(
                "internal routing messages require DriverRouter".into(),
            ));
        }
        let deadline = deadline.min(Instant::now() + self.limits.deadline);
        if Instant::now() >= deadline {
            self.stop();
            return Err(WorkerError::Deadline {
                timeout_ms: self.limits.deadline.as_millis(),
            });
        }
        self.send_request(&request)?;
        match self.receive_until(deadline)? {
            WorkerPacket::Response(response) => Ok(response),
            _ => {
                self.stop();
                Err(WorkerError::Protocol(
                    "worker host call requires DriverRouter".into(),
                ))
            }
        }
    }

    pub(crate) fn operation_deadline(&self) -> Duration {
        self.limits.deadline
    }
    pub(crate) fn send_request(&mut self, request: &WorkerRequest) -> Result<(), WorkerError> {
        if self.child.is_none() {
            return Err(WorkerError::Unavailable);
        }
        let bytes = encode_bounded(request, self.limits.max_request_bytes)
            .map_err(WorkerError::Protocol)?;
        if self
            .requests
            .as_ref()
            .ok_or(WorkerError::Unavailable)?
            .try_send(bytes)
            .is_err()
        {
            self.stop();
            return Err(WorkerError::Unavailable);
        }
        Ok(())
    }

    pub(crate) fn receive_until(&mut self, deadline: Instant) -> Result<WorkerPacket, WorkerError> {
        let wait_budget = self
            .limits
            .deadline
            .min(deadline.saturating_duration_since(Instant::now()));
        if Instant::now() >= deadline {
            self.stop();
            return Err(WorkerError::Deadline {
                timeout_ms: wait_budget.as_millis(),
            });
        }
        let received = self
            .responses
            .as_ref()
            .ok_or(WorkerError::Unavailable)?
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        match received {
            Ok(Ok(bytes)) => match serde_json::from_slice::<WorkerPacket>(&bytes) {
                Ok(response) => {
                    if Instant::now() >= deadline {
                        self.stop();
                        Err(WorkerError::Deadline {
                            timeout_ms: wait_budget.as_millis(),
                        })
                    } else {
                        Ok(response)
                    }
                }
                Err(e) => {
                    self.stop();
                    Err(WorkerError::Protocol(e.to_string()))
                }
            },
            Ok(Err(e)) => {
                self.stop();
                Err(WorkerError::Protocol(e))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stop();
                Err(WorkerError::Deadline {
                    timeout_ms: wait_budget.as_millis(),
                })
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.stop();
                Err(WorkerError::Unavailable)
            }
        }
    }

    pub fn lifecycle(&mut self, name: &str) -> Result<WorkerResponse, WorkerError> {
        self.request(WorkerRequest::Lifecycle { name: name.into() })
    }
    pub fn execute_command(
        &mut self,
        command: &str,
        params: BTreeMap<String, String>,
    ) -> Result<WorkerResponse, WorkerError> {
        self.request(WorkerRequest::ExecuteCommand {
            command: command.into(),
            params,
        })
    }
    pub fn process_id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
    pub fn variable_changed(
        &mut self,
        device_id: u32,
        variable_id: u32,
        value: &str,
    ) -> Result<WorkerResponse, WorkerError> {
        self.request(WorkerRequest::VariableChanged {
            device_id,
            variable_id,
            value: value.into(),
        })
    }
    pub fn poll_timers(&mut self) -> Result<WorkerResponse, WorkerError> {
        self.request(WorkerRequest::PollTimers { elapsed_ms: None })
    }
    pub fn poll_timers_at(&mut self, elapsed_ms: u64) -> Result<WorkerResponse, WorkerError> {
        self.request(WorkerRequest::PollTimers {
            elapsed_ms: Some(elapsed_ms),
        })
    }

    pub fn stop(&mut self) {
        self.requests.take();
        // Release a reader blocked on the bounded output channel before join.
        self.responses.take();
        if let Some(mut child) = self.child.take() {
            #[cfg(unix)]
            {
                // The child owns a new process group. Kill any future helper
                // descendants too, so inherited pipes cannot defeat teardown.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        for thread in self.io_threads.drain(..) {
            let _ = thread.join();
        }
    }
}
impl Drop for SupervisedDriver {
    fn drop(&mut self) {
        self.stop();
    }
}
