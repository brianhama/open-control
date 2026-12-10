//! Synchronous ordered command routing between isolated Lua workers.
use crate::{
    DeviceDelivery, RuntimeConfig, SupervisedDriver, WorkerError, WorkerLimits, WorkerRequest,
    WorkerResponse,
    device_channel::{DeviceCallOperation, WorkerPacket},
    worker::{MAX_WORKER_FRAME, encode_bounded},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct RouterLimits {
    pub max_drivers: usize,
    pub max_call_depth: usize,
    pub max_dispatches: usize,
    pub max_observations: usize,
    pub max_observation_bytes: usize,
}
impl Default for RouterLimits {
    fn default() -> Self {
        Self {
            max_drivers: 128,
            max_call_depth: 32,
            max_dispatches: 1024,
            max_observations: 2048,
            max_observation_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DriverObservation {
    pub device_id: u32,
    pub operation: String,
    /// "host-call" flushes preceding effects before a receiver executes;
    /// "completed" records an ordinary or reentrant callback completion.
    pub phase: &'static str,
    pub response: WorkerResponse,
}

pub struct DriverRouter {
    drivers: BTreeMap<u32, SupervisedDriver>,
    faulted: BTreeSet<u32>,
    unavailable_targets: BTreeMap<u32, String>,
    active: Vec<u32>,
    observations: Vec<DriverObservation>,
    observation_bytes: usize,
    dispatches: usize,
    next_request: u64,
    last_call: BTreeMap<u32, u64>,
    limits: RouterLimits,
    listeners: crate::listeners::ListenerState,
}
impl Default for DriverRouter {
    fn default() -> Self {
        Self::new(RouterLimits::default()).expect("valid default router limits")
    }
}
impl DriverRouter {
    pub fn new(limits: RouterLimits) -> Result<Self, WorkerError> {
        if limits.max_drivers == 0
            || limits.max_drivers > 1024
            || limits.max_call_depth == 0
            || limits.max_call_depth > 64
            || limits.max_dispatches == 0
            || limits.max_dispatches > 100_000
            || limits.max_observations == 0
            || limits.max_observation_bytes < MAX_WORKER_FRAME
        {
            return Err(WorkerError::InvalidLimits);
        }
        Ok(Self {
            drivers: BTreeMap::new(),
            faulted: BTreeSet::new(),
            unavailable_targets: BTreeMap::new(),
            active: Vec::new(),
            observations: Vec::new(),
            observation_bytes: 0,
            dispatches: 0,
            next_request: 0,
            last_call: BTreeMap::new(),
            listeners: crate::listeners::ListenerState::new(
                limits.max_observation_bytes,
                limits.max_dispatches,
            ),
            limits,
        })
    }
    pub fn len(&self) -> usize {
        self.drivers.len()
    }
    pub fn is_empty(&self) -> bool {
        self.drivers.is_empty()
    }
    pub fn contains_key(&self, id: u32) -> bool {
        self.drivers.contains_key(&id)
    }
    pub fn ids(&self) -> Vec<u32> {
        self.drivers.keys().copied().collect()
    }
    pub fn process_id(&self, id: u32) -> Option<u32> {
        self.drivers.get(&id).and_then(SupervisedDriver::process_id)
    }
    pub fn is_faulted(&self, id: u32) -> bool {
        self.faulted.contains(&id)
    }
    /// Reserve a real non-Lua instance whose callback bridge is unavailable.
    /// This distinguishes an existing native factory from an absent device.
    pub fn register_unavailable_target(
        &mut self,
        id: u32,
        reason: String,
    ) -> Result<(), WorkerError> {
        if id == 0
            || self.drivers.contains_key(&id)
            || self.unavailable_targets.contains_key(&id)
            || self.drivers.len() + self.unavailable_targets.len() >= self.limits.max_drivers
            || reason.len() > 4096
        {
            return Err(WorkerError::Protocol(
                "invalid or duplicate unavailable driver target".into(),
            ));
        }
        self.unavailable_targets.insert(id, reason);
        Ok(())
    }
    pub fn stop(&mut self, id: u32) {
        self.listeners.remove_receiver(id);
        if let Some(driver) = self.drivers.get_mut(&id) {
            driver.stop();
            self.faulted.insert(id);
        }
    }
    pub fn take_observations(&mut self) -> Vec<DriverObservation> {
        self.observation_bytes = 0;
        std::mem::take(&mut self.observations)
    }
    pub fn spawn(
        &mut self,
        id: u32,
        worker: impl AsRef<Path>,
        package: impl AsRef<Path>,
        mut config: RuntimeConfig,
        limits: WorkerLimits,
    ) -> Result<WorkerResponse, WorkerError> {
        if id == 0
            || self.drivers.contains_key(&id)
            || self.unavailable_targets.contains_key(&id)
            || self.drivers.len() + self.unavailable_targets.len() >= self.limits.max_drivers
        {
            return Err(WorkerError::Protocol(
                "driver identity must be nonzero, unique, and within router capacity".into(),
            ));
        }
        config.device_id = id;
        config.synchronous_device_routing = true;
        self.drivers
            .insert(id, SupervisedDriver::launch(worker, limits)?);
        self.request(
            id,
            WorkerRequest::Initialize {
                path: package.as_ref().to_owned(),
                config: Box::new(config),
            },
        )
    }
    /// Factory-level JIT -> PUC fallback. Only typed pre-source VM setup or
    /// launch failure can retry; callbacks and phase-unknown failures cannot.
    pub fn spawn_with_jit_fallback(
        &mut self,
        id: u32,
        jit_worker: impl AsRef<Path>,
        puc_worker: impl AsRef<Path>,
        package: impl AsRef<Path>,
        mut config: RuntimeConfig,
        limits: WorkerLimits,
    ) -> Result<WorkerResponse, WorkerError> {
        let factory_deadline = Instant::now()
            .checked_add(limits.deadline)
            .ok_or(WorkerError::InvalidLimits)?;
        if id == 0
            || self.drivers.contains_key(&id)
            || self.unavailable_targets.contains_key(&id)
            || self.drivers.len() + self.unavailable_targets.len() >= self.limits.max_drivers
        {
            return Err(WorkerError::Protocol(
                "driver identity must be nonzero, unique, and within router capacity".into(),
            ));
        }
        config.device_id = id;
        config.synchronous_device_routing = true;
        let reason = match SupervisedDriver::launch(jit_worker, limits.clone()) {
            Ok(worker) => {
                self.drivers.insert(id, worker);
                let observations_before = self.observations.len();
                let response = self.request_until(
                    id,
                    WorkerRequest::Initialize {
                        path: package.as_ref().to_owned(),
                        config: Box::new(config.clone()),
                    },
                    factory_deadline,
                )?;
                let Some(reason) = response.safe_jit_fallback() else {
                    return Ok(response);
                };
                if self.observations[observations_before..]
                    .iter()
                    .any(|entry| entry.phase == "host-call")
                {
                    // A contradictory/faulty peer cannot claim safe setup
                    // failure after it has already routed observable work.
                    return Ok(response);
                }
                let mut failed = self.drivers.remove(&id).expect("registered worker");
                failed.stop();
                self.faulted.remove(&id);
                self.last_call.remove(&id);
                reason
            }
            Err(WorkerError::Io(_)) => crate::JitSetupFailure::WorkerLaunch,
            Err(error) => return Err(error),
        };
        self.drivers
            .insert(id, SupervisedDriver::launch(puc_worker, limits)?);
        self.request_until(
            id,
            WorkerRequest::InitializePucFallback {
                path: package.as_ref().to_owned(),
                config: Box::new(config),
                reason,
            },
            factory_deadline,
        )
    }
    pub fn lifecycle(&mut self, id: u32, name: &str) -> Result<WorkerResponse, WorkerError> {
        self.request(id, WorkerRequest::Lifecycle { name: name.into() })
    }
    pub fn execute_command(
        &mut self,
        id: u32,
        command: &str,
        params: BTreeMap<String, String>,
    ) -> Result<WorkerResponse, WorkerError> {
        self.request(
            id,
            WorkerRequest::ExecuteCommand {
                command: command.into(),
                params,
            },
        )
    }
    pub fn variable_changed(
        &mut self,
        id: u32,
        variable_id: u32,
        value: &str,
    ) -> Result<WorkerResponse, WorkerError> {
        self.request(
            id,
            WorkerRequest::VariableChanged {
                device_id: id,
                variable_id,
                value: value.into(),
            },
        )
    }
    pub fn poll_timers(&mut self, id: u32) -> Result<WorkerResponse, WorkerError> {
        self.request(id, WorkerRequest::PollTimers { elapsed_ms: None })
    }
    pub fn poll_timers_at(
        &mut self,
        id: u32,
        elapsed_ms: u64,
    ) -> Result<WorkerResponse, WorkerError> {
        self.request(
            id,
            WorkerRequest::PollTimers {
                elapsed_ms: Some(elapsed_ms),
            },
        )
    }
    pub fn request(
        &mut self,
        id: u32,
        request: WorkerRequest,
    ) -> Result<WorkerResponse, WorkerError> {
        let timeout = self
            .drivers
            .get(&id)
            .ok_or(WorkerError::Unavailable)?
            .operation_deadline();
        self.request_until(id, request, Instant::now() + timeout)
    }
    /// Restrict an operation to its caller's existing absolute deadline. This
    /// never extends the target worker's configured per-operation deadline.
    pub fn request_until(
        &mut self,
        id: u32,
        request: WorkerRequest,
        deadline: Instant,
    ) -> Result<WorkerResponse, WorkerError> {
        if !self.active.is_empty() {
            return Err(WorkerError::Protocol(
                "a router operation is already active".into(),
            ));
        }
        let operation = match &request {
            WorkerRequest::Initialize { .. } => "load".into(),
            WorkerRequest::InitializePucFallback { .. } => "load-puc-fallback".into(),
            WorkerRequest::Lifecycle { name } => name.clone(),
            WorkerRequest::ExecuteCommand { .. } => "ExecuteCommand".into(),
            WorkerRequest::PropertyChanged { .. } => "OnPropertyChanged".into(),
            WorkerRequest::ReceivedFromProxy { .. } => "ReceivedFromProxy".into(),
            WorkerRequest::VariableChanged { .. } => "OnVariableChanged".into(),
            WorkerRequest::WatchedVariableChanged { .. } => "OnWatchedVariableChanged".into(),
            WorkerRequest::PollTimers { .. } => "timers".into(),
            WorkerRequest::HostReply { .. }
            | WorkerRequest::ReentrantCommand { .. }
            | WorkerRequest::ReentrantWatchedVariable { .. } => {
                return Err(WorkerError::Protocol(
                    "internal routing request is not an external operation".into(),
                ));
            }
        };
        let timeout = self
            .drivers
            .get(&id)
            .ok_or(WorkerError::Unavailable)?
            .operation_deadline();
        let deadline = deadline.min(Instant::now() + timeout);
        self.dispatches = 0;
        let mut result = self.invoke(id, request, None, operation, deadline, timeout);
        if result.is_ok()
            && let Err(error) = self.drain_watchers(deadline)
        {
            result = Err(error);
        }
        if result.is_err() {
            // Every suspended caller in this chain is waiting for a response
            // which cannot now be completed. Kill/reap all of them; completed
            // child callbacks and their already recorded effects remain real.
            let active = std::mem::take(&mut self.active);
            for id in active {
                self.stop(id)
            }
        }
        self.active.clear();
        result
    }
    fn observe(
        &mut self,
        id: u32,
        operation: String,
        phase: &'static str,
        response: WorkerResponse,
    ) -> Result<(), WorkerError> {
        let bytes = encode_bounded(&response, MAX_WORKER_FRAME)
            .map_err(WorkerError::Protocol)?
            .len()
            .saturating_add(operation.len());
        if self.observations.len() >= self.limits.max_observations
            || bytes
                > self
                    .limits
                    .max_observation_bytes
                    .saturating_sub(self.observation_bytes)
        {
            return Err(WorkerError::Protocol(
                "router observation capacity reached; drain observations between operations".into(),
            ));
        }
        self.observation_bytes += bytes;
        self.observations.push(DriverObservation {
            device_id: id,
            operation,
            phase,
            response,
        });
        self.listeners
            .effects(
                id,
                &self
                    .observations
                    .last()
                    .expect("recorded observation")
                    .response
                    .effects,
            )
            .map_err(WorkerError::Protocol)?;
        Ok(())
    }
    /// Seed project-owned variables without dispatching callbacks.
    pub fn seed_variable(
        &mut self,
        owner: u32,
        variable: u32,
        value: String,
    ) -> Result<(), WorkerError> {
        self.listeners
            .seed(owner, variable, value)
            .map_err(WorkerError::Protocol)
    }
    pub fn remove_variable_snapshot(&mut self, owner: u32, variable: u32) {
        self.listeners.remove_variable(owner, variable);
    }
    pub fn stage_variable_change(
        &mut self,
        owner: u32,
        variable: u32,
        value: &str,
    ) -> Result<(), WorkerError> {
        self.listeners
            .change(owner, variable, value.into())
            .map_err(WorkerError::Protocol)
    }

    /// Deliver a committed external change, including an agent-owned variable.
    pub fn publish_variable_change(
        &mut self,
        owner: u32,
        variable: u32,
        value: &str,
    ) -> Result<(), WorkerError> {
        if !self.active.is_empty() {
            return Err(WorkerError::Protocol(
                "external variable publication during an active operation".into(),
            ));
        }
        self.stage_variable_change(owner, variable, value)?;
        self.flush_variable_listeners()
    }
    pub fn flush_variable_listeners(&mut self) -> Result<(), WorkerError> {
        if !self.active.is_empty() {
            return Err(WorkerError::Protocol(
                "external variable publication during an active operation".into(),
            ));
        }
        self.dispatches = 0;
        let result = self.drain_watchers(Instant::now() + Duration::from_secs(5));
        if result.is_err() {
            let active = std::mem::take(&mut self.active);
            for id in active {
                self.stop(id)
            }
        }
        self.active.clear();
        result
    }

    fn drain_watchers(&mut self, deadline: Instant) -> Result<(), WorkerError> {
        while let Some(pending) = self.listeners.next() {
            if self.faulted.contains(&pending.receiver)
                || !self.drivers.contains_key(&pending.receiver)
            {
                continue;
            }
            self.dispatches = self
                .dispatches
                .checked_add(1)
                .ok_or_else(|| WorkerError::Protocol("listener dispatch count overflow".into()))?;
            if self.dispatches > self.limits.max_dispatches {
                return Err(WorkerError::Protocol(
                    "listener dispatch count exceeded".into(),
                ));
            }
            let (request, reentrant) = if self.active.contains(&pending.receiver) {
                self.next_request = self.next_request.checked_add(1).ok_or_else(|| {
                    WorkerError::Protocol("reentrant callback identifier exhausted".into())
                })?;
                (
                    WorkerRequest::ReentrantWatchedVariable {
                        request_id: self.next_request,
                        device_id: pending.owner,
                        variable_id: pending.variable,
                        value: pending.value,
                    },
                    Some(self.next_request),
                )
            } else {
                (
                    WorkerRequest::WatchedVariableChanged {
                        device_id: pending.owner,
                        variable_id: pending.variable,
                        value: pending.value,
                    },
                    None,
                )
            };
            self.invoke(
                pending.receiver,
                request,
                reentrant,
                "OnWatchedVariableChanged".into(),
                deadline,
                deadline.saturating_duration_since(Instant::now()),
            )?;
        }
        Ok(())
    }

    fn invoke(
        &mut self,
        id: u32,
        request: WorkerRequest,
        reentrant: Option<u64>,
        operation: String,
        deadline: Instant,
        timeout: Duration,
    ) -> Result<WorkerResponse, WorkerError> {
        let started = Instant::now();
        let target_timeout = self
            .drivers
            .get(&id)
            .ok_or(WorkerError::Unavailable)?
            .operation_deadline();
        let deadline = deadline.min(started + target_timeout);
        let timeout = timeout.min(deadline.saturating_duration_since(started));
        if self.active.len() >= self.limits.max_call_depth {
            return Err(WorkerError::Protocol(
                "synchronous device call depth exceeded".into(),
            ));
        }
        if Instant::now() >= deadline {
            return Err(WorkerError::Deadline {
                timeout_ms: timeout.as_millis(),
            });
        }
        self.drivers
            .get_mut(&id)
            .ok_or(WorkerError::Unavailable)?
            .send_request(&request)?;
        self.active.push(id);
        loop {
            let packet = self
                .drivers
                .get_mut(&id)
                .ok_or(WorkerError::Unavailable)?
                .receive_until(deadline)?;
            match packet {
                WorkerPacket::Response(response) if reentrant.is_none() => {
                    self.observe(id, operation, "completed", response.clone())?;
                    if Instant::now() >= deadline {
                        return Err(WorkerError::Deadline {
                            timeout_ms: timeout.as_millis(),
                        });
                    }
                    self.active.pop();
                    return Ok(response);
                }
                WorkerPacket::Reentrant(frame)
                    if Some(frame.reentrant_response.request_id) == reentrant =>
                {
                    let response = frame.reentrant_response.response;
                    self.observe(id, operation, "completed", response.clone())?;
                    if Instant::now() >= deadline {
                        return Err(WorkerError::Deadline {
                            timeout_ms: timeout.as_millis(),
                        });
                    }
                    self.active.pop();
                    return Ok(response);
                }
                WorkerPacket::Call(frame) => {
                    self.dispatches = self.dispatches.checked_add(1).ok_or_else(|| {
                        WorkerError::Protocol("device call counter overflow".into())
                    })?;
                    if self.dispatches > self.limits.max_dispatches {
                        return Err(WorkerError::Protocol(
                            "synchronous device dispatch count exceeded".into(),
                        ));
                    }
                    let call = frame.host_call;
                    if call.call_id == 0
                        || call.call_id <= self.last_call.get(&id).copied().unwrap_or(0)
                    {
                        return Err(WorkerError::Protocol(
                            "invalid device host-call identifier".into(),
                        ));
                    }
                    self.last_call.insert(id, call.call_id);
                    self.observe(
                        id,
                        operation.clone(),
                        "host-call",
                        WorkerResponse {
                            ok: true,
                            callback_invoked: None,
                            timer_expirations: None,
                            effects: call.effects,
                            error: None,
                            partial_effects_available: true,
                            effects_delivered_to_devices: false,
                            jit_setup_failure: None,
                            jit_fallback: None,
                        },
                    )?;
                    let outcome = match call.operation {
                        DeviceCallOperation::RegisterVariable { variable_id } => {
                            let value = self
                                .listeners
                                .register(id, call.device_id, variable_id)
                                .map_err(WorkerError::Protocol)?;
                            DeviceDelivery {
                                found: value.is_some(),
                                succeeded: value.is_some(),
                                callback_invoked: None,
                                error: None,
                                variable_value: value,
                            }
                        }
                        DeviceCallOperation::UnregisterVariable { variable_id } => {
                            let removed =
                                self.listeners.unregister(id, call.device_id, variable_id);
                            DeviceDelivery {
                                found: removed,
                                succeeded: removed,
                                callback_invoked: None,
                                error: None,
                                variable_value: None,
                            }
                        }
                        DeviceCallOperation::UnregisterAllVariables => {
                            self.listeners.remove_receiver(id);
                            DeviceDelivery {
                                found: true,
                                succeeded: true,
                                callback_invoked: None,
                                error: None,
                                variable_value: None,
                            }
                        }
                        DeviceCallOperation::PublishVariable { variable_id } => {
                            if call.device_id != id || variable_id == 0 {
                                return Err(WorkerError::Protocol(
                                    "invalid published variable owner".into(),
                                ));
                            }
                            self.drain_watchers(deadline)?;
                            DeviceDelivery {
                                found: true,
                                succeeded: true,
                                callback_invoked: None,
                                error: None,
                                variable_value: None,
                            }
                        }
                        DeviceCallOperation::Command => {
                            if let Some(reason) = self.unavailable_targets.get(&call.device_id) {
                                DeviceDelivery {
                                    found: true,
                                    succeeded: false,
                                    callback_invoked: None,

                                    error: Some(reason.clone()),
                                    variable_value: None,
                                }
                            } else if !self.drivers.contains_key(&call.device_id) {
                                DeviceDelivery {
                                    found: false,
                                    succeeded: false,
                                    callback_invoked: None,

                                    error: None,
                                    variable_value: None,
                                }
                            } else if self.faulted.contains(&call.device_id) {
                                DeviceDelivery {
                                    found: true,
                                    succeeded: false,
                                    callback_invoked: None,

                                    error: Some("target driver worker is unavailable".into()),
                                    variable_value: None,
                                }
                            } else {
                                let (request, reentrant) = if self.active.contains(&call.device_id)
                                {
                                    self.next_request =
                                        self.next_request.checked_add(1).ok_or_else(|| {
                                            WorkerError::Protocol(
                                                "reentrant command identifier exhausted".into(),
                                            )
                                        })?;
                                    (
                                        WorkerRequest::ReentrantCommand {
                                            request_id: self.next_request,
                                            command: call.command,
                                            params: call.params,
                                        },
                                        Some(self.next_request),
                                    )
                                } else {
                                    (
                                        WorkerRequest::ExecuteCommand {
                                            command: call.command,
                                            params: call.params,
                                        },
                                        None,
                                    )
                                };
                                let response = self.invoke(
                                    call.device_id,
                                    request,
                                    reentrant,
                                    "ExecuteCommand".into(),
                                    deadline,
                                    timeout,
                                )?;
                                DeviceDelivery {
                                    found: true,
                                    succeeded: response.ok,
                                    callback_invoked: response.callback_invoked,

                                    error: response.error,
                                    variable_value: None,
                                }
                            }
                        }
                    };
                    if Instant::now() >= deadline {
                        return Err(WorkerError::Deadline {
                            timeout_ms: timeout.as_millis(),
                        });
                    }
                    self.drivers
                        .get_mut(&id)
                        .ok_or(WorkerError::Unavailable)?
                        .send_request(&WorkerRequest::HostReply {
                            call_id: call.call_id,
                            outcome,
                        })?;
                }
                _ => {
                    return Err(WorkerError::Protocol(
                        "unexpected worker response in synchronous device call".into(),
                    ));
                }
            }
        }
    }
}
