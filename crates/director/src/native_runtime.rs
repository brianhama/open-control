//! A single owner for steady native callbacks, independent of the controller lock.
//!
//! Only successfully initialized native instances belong here. Factory-only
//! diagnostics must retain their session without starting this actor. The actor
//! owns the worker pipes and its registry lifetime; controller code only drains
//! bounded observations or reads a small status snapshot.
use crate::native_registry::NativeRegistration;
use c4_native::{
    NativeCommand, NativeCommandReport, NativePollReport, NativeSession, ShutdownReport,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, MutexGuard, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_OBSERVATIONS: usize = 256;
const MAX_OBSERVATION_BYTES: usize = 8 << 20;
const MAX_ERROR_BYTES: usize = 16 << 10;
const MAX_PENDING_COMMANDS: usize = 16;
const MAX_COMMAND_INPUT_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeRuntimePhase {
    Running,
    Stopping,
    Stopped,
    Faulted,
}

#[derive(Clone, Debug, Serialize)]
pub struct NativeRuntimeObservation {
    /// Each record contains receipts from exactly one completed or failed RPC.
    pub operation: &'static str,
    pub report: Option<NativePollReport>,
    pub events: Vec<Value>,
    /// Caught native callback exceptions are receipts, not a dead worker.
    pub callback_failures: usize,
    /// Actual SDK response bytes from an operation such as ProjectLoaded.
    pub response_bytes: Option<Vec<u8>>,
    pub error: Option<String>,
    pub shutdown_report: Option<ShutdownReport>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NativeRuntimeStatus {
    pub phase: NativeRuntimePhase,
    pub poll_operations: u64,
    pub last_report: Option<NativePollReport>,
    pub callback_failures: u64,
    pub project_loaded_requested: bool,
    pub project_loaded_pending: bool,
    /// The queue RPC ended; callback dispatch happens on a subsequent poll.
    pub project_loaded_completed: bool,
    pub project_loaded_error: Option<String>,
    pub last_error: Option<String>,
    pub shutdown_error: Option<String>,
    pub shutdown_report: Option<ShutdownReport>,
    /// Session destruction and its configured cleanup attempt returned, and
    /// registry ownership was removed. External cleanup-command success is
    /// governed by NativeSession; this is not container-state attestation.
    pub cleanup_complete: bool,
    pub queued_observations: usize,
    pub queued_bytes: usize,
    pub overflowed: bool,
    pub dropped_observations: u64,
    pub dropped_events: u64,
    pub dropped_bytes: u64,
    pub commands_accepted: u64,
    pub commands_completed: u64,
    pub commands_failed: u64,
    pub pending_commands: usize,
    pub command_input_bytes: usize,
}

struct QueuedObservation {
    bytes: usize,
    value: NativeRuntimeObservation,
}

struct RuntimeState {
    status: NativeRuntimeStatus,
    queue: VecDeque<QueuedObservation>,
    max_observations: usize,
    max_bytes: usize,
}

impl RuntimeState {
    fn new(max_observations: usize, max_bytes: usize) -> Self {
        Self {
            status: NativeRuntimeStatus {
                phase: NativeRuntimePhase::Running,
                poll_operations: 0,
                last_report: None,
                callback_failures: 0,
                project_loaded_requested: false,
                project_loaded_pending: false,
                project_loaded_completed: false,
                project_loaded_error: None,
                last_error: None,
                shutdown_error: None,
                shutdown_report: None,
                cleanup_complete: false,
                queued_observations: 0,
                queued_bytes: 0,
                overflowed: false,
                dropped_observations: 0,
                dropped_events: 0,
                dropped_bytes: 0,
                commands_accepted: 0,
                commands_completed: 0,
                commands_failed: 0,
                pending_commands: 0,
                command_input_bytes: 0,
            },
            queue: VecDeque::new(),
            max_observations,
            max_bytes,
        }
    }

    fn fault(&mut self, error: impl ToString) {
        self.status.phase = NativeRuntimePhase::Faulted;
        if self.status.last_error.is_none() {
            self.status.last_error = Some(bounded_error(error));
        }
    }

    fn cancel_project_loaded(&mut self, error: &str) {
        if self.status.project_loaded_pending {
            self.status.project_loaded_pending = false;
            self.status.project_loaded_error = Some(error.to_owned());
            self.enqueue(NativeRuntimeObservation {
                operation: "native_project_loaded",
                report: None,
                events: Vec::new(),
                callback_failures: 0,
                response_bytes: None,
                error: Some(error.to_owned()),
                shutdown_report: None,
            });
        }
    }

    /// Never discard earlier receipts to make space for a newer operation.
    /// Overflow stops further polling and is visible even if the queue is full.
    fn enqueue(&mut self, value: NativeRuntimeObservation) -> bool {
        let bytes = match serde_json::to_vec(&value) {
            Ok(bytes) => bytes.len(),
            Err(error) => {
                self.fault(format!("native observation serialization failed: {error}"));
                return false;
            }
        };
        if self.queue.len() >= self.max_observations
            || bytes > self.max_bytes.saturating_sub(self.status.queued_bytes)
        {
            self.status.overflowed = true;
            self.status.dropped_observations = self.status.dropped_observations.saturating_add(1);
            self.status.dropped_events = self
                .status
                .dropped_events
                .saturating_add(value.events.len() as u64);
            self.status.dropped_bytes = self.status.dropped_bytes.saturating_add(bytes as u64);
            self.fault("native runtime observation queue capacity reached");
            return false;
        }
        self.queue.push_back(QueuedObservation { bytes, value });
        self.status.queued_observations = self.queue.len();
        self.status.queued_bytes += bytes;
        true
    }
}

type SharedState = Arc<Mutex<RuntimeState>>;

fn state_lock(state: &SharedState) -> MutexGuard<'_, RuntimeState> {
    // No native operation or user callback runs while this small mutex is held.
    // A panic must not make existing receipts or the failure status inaccessible.
    state.lock().unwrap_or_else(|error| error.into_inner())
}

fn bounded_error(error: impl ToString) -> String {
    let mut text = error.to_string();
    if text.len() > MAX_ERROR_BYTES {
        let mut boundary = MAX_ERROR_BYTES;
        while !text.is_char_boundary(boundary) {
            boundary -= 1;
        }
        text.truncate(boundary);
    }
    text
}

/// Owns both resources even if thread creation fails or a Rust panic unwinds.
/// Native Release runs while its real registry identity is still available.
struct NativeOwner {
    session: NativeSession,
    _registration: NativeRegistration,
    release_attempted: bool,
}

impl Drop for NativeOwner {
    fn drop(&mut self) {
        // NativeSession bounds Release and cleanup by its configured deadlines.
        // Its subsequent Drop kills/reaps an unfinished worker. Fields then drop
        // in declaration order, removing ownership only after session cleanup.
        if !self.release_attempted {
            self.release_attempted = true;
            let _ = self.session.shutdown();
        }
    }
}

pub struct NativeRuntime {
    shared: SharedState,
    stop: mpsc::SyncSender<()>,
    project_loaded: mpsc::SyncSender<()>,
    commands: mpsc::SyncSender<CommandRequest>,
    finished: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

struct CommandRequest {
    command: NativeCommand,
    input_bytes: usize,
    reply: mpsc::SyncSender<Result<NativeCommandReport, String>>,
}

/// Acceptance is separate from completion. Dropping or timing out a ticket
/// does not cancel accepted native work or make it safe to retry that work.
pub struct NativeCommandTicket {
    reply: mpsc::Receiver<Result<NativeCommandReport, String>>,
}
impl NativeCommandTicket {
    pub fn wait(self, wait: Duration) -> Result<NativeCommandReport, String> {
        self.reply.recv_timeout(wait).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => "accepted native command outcome is still unavailable; caller wait expired and does not cancel the command".to_owned(),
            mpsc::RecvTimeoutError::Disconnected => "native command owner stopped without a completion receipt".to_owned(),
        })?
    }
}

impl NativeRuntime {
    /// Transfer an actual Initialize-returned-zero instance to a dedicated owner.
    /// The caller must never use this for a factory-only diagnostic session.
    pub fn spawn(
        session: NativeSession,
        registration: NativeRegistration,
        interval: Duration,
    ) -> Result<Self, String> {
        Self::spawn_with_limits(
            session,
            registration,
            interval,
            MAX_OBSERVATIONS,
            MAX_OBSERVATION_BYTES,
        )
    }

    fn spawn_with_limits(
        session: NativeSession,
        registration: NativeRegistration,
        interval: Duration,
        max_observations: usize,
        max_bytes: usize,
    ) -> Result<Self, String> {
        let owner = NativeOwner {
            session,
            _registration: registration,
            release_attempted: false,
        };
        if interval < Duration::from_millis(1) || interval > Duration::from_secs(1) {
            return Err("native runtime poll interval must be 1..1000ms".into());
        }
        let shared = Arc::new(Mutex::new(RuntimeState::new(max_observations, max_bytes)));
        let actor_state = Arc::clone(&shared);
        let (stop, requests) = mpsc::sync_channel(1);
        let (project_loaded, project_loaded_requests) = mpsc::sync_channel(1);
        let (commands, command_requests) = mpsc::sync_channel(MAX_PENDING_COMMANDS);
        let (done, finished) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("native-runtime".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    run_actor(
                        owner,
                        &actor_state,
                        requests,
                        project_loaded_requests,
                        command_requests,
                        interval,
                    );
                }));
                if result.is_err() {
                    let mut state = state_lock(&actor_state);
                    state.fault("native runtime owner thread panicked");
                    state.cancel_project_loaded(
                        "native runtime owner panicked before ProjectLoaded request completed",
                    );
                    // The owned session and registration have already unwound.
                    state.status.cleanup_complete = true;
                }
                let _ = done.try_send(());
            })
            .map_err(|error| format!("cannot start native runtime owner: {error}"))?;
        Ok(Self {
            shared,
            stop,
            project_loaded,
            commands,
            finished,
            thread: Some(thread),
        })
    }

    /// Drain completed RPC observations without waiting for a native callback.
    pub fn take_events(&self) -> Vec<NativeRuntimeObservation> {
        let mut state = state_lock(&self.shared);
        let queue = std::mem::take(&mut state.queue);
        let mut result = Vec::with_capacity(queue.len());
        for observation in queue {
            state.status.queued_bytes -= observation.bytes;
            result.push(observation.value);
        }
        state.status.queued_observations = 0;
        debug_assert_eq!(state.status.queued_bytes, 0);
        result
    }

    pub fn status(&self) -> NativeRuntimeStatus {
        state_lock(&self.shared).status.clone()
    }

    pub fn submit_command(&self, command: NativeCommand) -> Result<NativeCommandTicket, String> {
        let input_bytes = command.encoded_len().map_err(bounded_error)?;
        let mut state = state_lock(&self.shared);
        if state.status.phase != NativeRuntimePhase::Running {
            return Err("native runtime is not accepting commands".into());
        }
        if state.status.pending_commands >= MAX_PENDING_COMMANDS
            || input_bytes
                > MAX_COMMAND_INPUT_BYTES.saturating_sub(state.status.command_input_bytes)
        {
            return Err("native command queue capacity reached".into());
        }
        let (reply, result) = mpsc::sync_channel(1);
        self.commands
            .try_send(CommandRequest {
                command,
                input_bytes,
                reply,
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => "native command queue capacity reached",
                mpsc::TrySendError::Disconnected(_) => "native command owner is unavailable",
            })?;
        state.status.commands_accepted = state.status.commands_accepted.saturating_add(1);
        state.status.pending_commands += 1;
        state.status.command_input_bytes += input_bytes;
        Ok(NativeCommandTicket { reply: result })
    }

    /// Enqueue the one startup ProjectLoaded RPC without waiting for a callback.
    /// Success here means accepted only. Its actual SDK response or failure is
    /// emitted as `native_project_loaded` by the single session owner. The real
    /// shared project-loading flag must already be false when this is requested.
    pub fn request_project_loaded(&self) -> Result<(), String> {
        let mut state = state_lock(&self.shared);
        if state.status.phase != NativeRuntimePhase::Running {
            return Err("native runtime is not accepting lifecycle requests".into());
        }
        if state.status.project_loaded_requested {
            return Err("native ProjectLoaded has already been requested".into());
        }
        self.project_loaded
            .try_send(())
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => "native lifecycle request queue capacity reached",
                mpsc::TrySendError::Disconnected(_) => "native runtime owner is unavailable",
            })?;
        state.status.project_loaded_requested = true;
        state.status.project_loaded_pending = true;
        Ok(())
    }

    /// Nonblocking; an in-flight RPC retains its original absolute deadline.
    pub fn request_shutdown(&self) {
        {
            let mut state = state_lock(&self.shared);
            if state.status.phase == NativeRuntimePhase::Running {
                state.status.phase = NativeRuntimePhase::Stopping;
            }
        }
        let _ = self.stop.try_send(());
    }

    /// Wait at most `wait` for Release, kill/reap/cleanup, and guard removal.
    /// A timeout leaves the actor finishing under the NativeSession deadlines;
    /// it never joins an unfinished callback thread or acquires controller state.
    pub fn shutdown(&mut self, wait: Duration) -> Result<NativeRuntimeStatus, String> {
        self.request_shutdown();
        if !self.status().cleanup_complete {
            match self.finished.recv_timeout(wait) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err("native runtime shutdown wait deadline exceeded".into());
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if !self.status().cleanup_complete {
                        return Err("native runtime stopped without a cleanup receipt".into());
                    }
                }
            }
        }
        if let Some(thread) = self.thread.take() {
            // Completion is sent after owner destruction, so this cannot wait
            // for a native callback. A panic is also recorded in shared status.
            let _ = thread.join();
        }
        Ok(self.status())
    }
}

impl Drop for NativeRuntime {
    fn drop(&mut self) {
        self.request_shutdown();
        // Dropping the JoinHandle detaches rather than joining. In particular,
        // DriverManager Drop may hold the controller mutex needed elsewhere.
        // The actor retains both the actual session and the registry guard and
        // independently completes bounded Release and process cleanup.
    }
}

fn run_actor(
    mut owner: NativeOwner,
    shared: &SharedState,
    stop: mpsc::Receiver<()>,
    project_loaded: mpsc::Receiver<()>,
    commands: mpsc::Receiver<CommandRequest>,
    interval: Duration,
) {
    let initial_events = owner.session.take_events();
    let mut can_poll = initial_events.is_empty()
        || state_lock(shared).enqueue(NativeRuntimeObservation {
            operation: "native_handoff",
            report: None,
            events: initial_events,
            callback_failures: 0,
            response_bytes: None,
            error: None,
            shutdown_report: None,
        });
    while can_poll {
        match stop.try_recv() {
            Ok(()) | Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if project_loaded.try_recv().is_ok() {
            let response = owner.session.queue_project_loaded();
            let events = owner.session.take_events();
            let error = response.as_ref().err().map(bounded_error);
            let response_bytes = response.ok();
            let mut state = state_lock(shared);
            state.status.project_loaded_pending = false;
            state.status.project_loaded_completed = true;
            state.status.project_loaded_error = error.clone();
            if let Some(error) = &error {
                state.fault(error);
                can_poll = false;
            }
            can_poll &= state.enqueue(NativeRuntimeObservation {
                operation: "native_project_loaded",
                report: None,
                events,
                callback_failures: 0,
                response_bytes,
                error,
                shutdown_report: None,
            });
        }
        if !can_poll {
            break;
        }
        if let Ok(request) = commands.try_recv() {
            let response = owner.session.execute_command(&request.command);
            let fatal = response
                .as_ref()
                .is_err_and(|error| !matches!(error, c4_native::NativeError::Operation(_)));
            let response = response.map_err(bounded_error);
            let mut events = owner.session.take_events();
            if let Ok(report) = &response {
                events.push(serde_json::json!({"kind":"native-command-return","native_result":report.native_result,"return_bytes":report.return_bytes.len(),"command_recognition_verified":false}));
            }
            let error = response.as_ref().err().cloned();
            let mut state = state_lock(shared);
            state.status.pending_commands -= 1;
            state.status.command_input_bytes -= request.input_bytes;
            state.status.commands_completed = state.status.commands_completed.saturating_add(1);
            if let Some(error) = &error {
                state.status.commands_failed = state.status.commands_failed.saturating_add(1);
                if fatal {
                    state.fault(error);
                    can_poll = false;
                }
            }
            can_poll &= state.enqueue(NativeRuntimeObservation {
                operation: "native_command",
                report: None,
                events,
                callback_failures: 0,
                response_bytes: response
                    .as_ref()
                    .ok()
                    .map(|report| report.return_bytes.clone()),
                error,
                shutdown_report: None,
            });
            let _ = request.reply.try_send(response);
        }
        if !can_poll {
            break;
        }
        let response = owner.session.poll(Duration::ZERO);
        // Drain even when an operation failed after observing partial effects.
        let events = owner.session.take_events();
        let callback_failures = events
            .iter()
            .filter(|event| event["kind"] == "native-timer-callback-error")
            .count();
        let error = response.as_ref().err().map(bounded_error);
        let report = response.ok();
        {
            let mut state = state_lock(shared);
            state.status.poll_operations = state.status.poll_operations.saturating_add(1);
            state.status.callback_failures = state
                .status
                .callback_failures
                .saturating_add(callback_failures as u64);
            let noteworthy = error.is_some()
                || !events.is_empty()
                || report.as_ref().is_some_and(|report| {
                    report.handlers > 0
                        || state.status.last_report.as_ref().map_or(
                            report.timer_callbacks > 0 || report.active_timers > 0,
                            |previous| {
                                report.timer_callbacks != previous.timer_callbacks
                                    || report.active_timers != previous.active_timers
                            },
                        )
                });
            if let Some(report) = &report {
                state.status.last_report = Some(report.clone());
            }
            if let Some(error) = &error {
                state.fault(error);
                can_poll = false;
            }
            if noteworthy {
                can_poll &= state.enqueue(NativeRuntimeObservation {
                    operation: "native_poll",
                    report,
                    events,
                    callback_failures,
                    response_bytes: None,
                    error,
                    shutdown_report: None,
                });
            }
        }
        if !can_poll {
            break;
        }
        match stop.recv_timeout(interval) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    {
        let mut state = state_lock(shared);
        state.cancel_project_loaded("native runtime stopped before ProjectLoaded request executed");
        if state.status.phase != NativeRuntimePhase::Faulted {
            state.status.phase = NativeRuntimePhase::Stopping;
        }
        // Each accepted but undispatched command receives a terminal outcome.
        // The currently executing command always finishes before this point.
        for request in commands.try_iter() {
            let error = "native runtime stopped before accepted command executed".to_owned();
            state.status.pending_commands -= 1;
            state.status.command_input_bytes -= request.input_bytes;
            state.status.commands_completed = state.status.commands_completed.saturating_add(1);
            state.status.commands_failed = state.status.commands_failed.saturating_add(1);
            let _ = request.reply.try_send(Err(error.clone()));
            state.enqueue(NativeRuntimeObservation {
                operation: "native_command_cancelled",
                report: None,
                events: Vec::new(),
                callback_failures: 0,
                response_bytes: None,
                error: Some(error),
                shutdown_report: None,
            });
        }
    }
    owner.release_attempted = true;
    let release = owner.session.shutdown();
    let events = owner.session.take_events();
    let error = release.err().map(bounded_error);
    let report = owner.session.shutdown_report().cloned();
    {
        let mut state = state_lock(shared);
        state.status.shutdown_error = error.clone();
        state.status.shutdown_report = report.clone();
        if let Some(error) = &error {
            state.fault(error);
        }
        state.enqueue(NativeRuntimeObservation {
            operation: "native_shutdown",
            report: None,
            events,
            callback_failures: 0,
            response_bytes: None,
            error,
            shutdown_report: report,
        });
    }
    // NativeSession cleanup and real native registration removal precede the
    // externally visible terminal status and the completion notification.
    drop(owner);
    let mut state = state_lock(shared);
    state.status.cleanup_complete = true;
    if state.status.phase != NativeRuntimePhase::Faulted {
        state.status.phase = NativeRuntimePhase::Stopped;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::native_registry::{self, NativeContext};
    use c4_native::{
        CommandSpec, HostServices, NativeCommandParameter, NativeCommandValue,
        NativeDriverReference, WorkerConfig,
    };
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
        time::{Instant, SystemTime, UNIX_EPOCH},
    };

    static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(1);

    // These are synthetic framed-worker scheduling/supervision tests. They do
    // not execute i386 C4Ls and make no claim about native ABI conformance.
    const SYNTHETIC_WORKER: &str = r#"
import sys,struct,json,time,os
mode=sys.argv[1]
directory=sys.argv[2]
def record(value):
 if mode.startswith('command-'):
  with open(os.path.join(directory,'operations.jsonl'),'a') as output:
   output.write(json.dumps(value)+'\n')
def command_fields(body):
 owner,context,name_length,count=struct.unpack('>IIII',body[:16])
 offset=16+name_length
 parameters=[]
 for _ in range(count):
  name_size,type_size,kind,value_size=struct.unpack('>IIBI',body[offset:offset+13])
  offset+=13
  name=body[offset:offset+name_size]; offset+=name_size
  type_name=body[offset:offset+type_size]; offset+=type_size
  value=body[offset:offset+value_size]; offset+=value_size
  parameters.append({'name_hex':name.hex(),'type_hex':type_name.hex(),'kind':kind,'value_hex':value.hex()})
 if offset!=len(body): raise SystemExit(5)
 return {'owner_id':owner,'context_word':context,'name_hex':body[16:16+name_length].hex(),'parameters':parameters}
def read():
 h=sys.stdin.buffer.read(16)
 if len(h)!=16: raise SystemExit(1)
 magic,version,op,ident,length=struct.unpack('>4sHHII',h)
 body=sys.stdin.buffer.read(length)
 if magic!=b'C4NW' or version!=1 or len(body)!=length: raise SystemExit(2)
 return op,ident,body
def send(op,ident,value):
 body=json.dumps(value).encode()
 sys.stdout.buffer.write(struct.pack('>4sHHII',b'C4NW',1,op,ident,len(body))+body)
 sys.stdout.buffer.flush()
def write(ident,key,value):
 send(0x4001,ident,{'service':'persistence.write','device_id':205,'key_hex':key.hex(),'value_hex':value.hex(),'encrypted':False})
 op,rid,body=read()
 if op!=0x4002 or rid!=ident or body!=b'\x01\x01': raise SystemExit(3)
polls=0
commands=0
project_pending=False
while True:
 op,ident,body=read()
 if op==1: send(0x8001,ident,{'ok':True,'protocol':1,'architecture':'i386','pointer_width':32})
 elif op==6: send(0x8006,ident,{'ok':True,'services':[body.decode()]})
 elif op==2: send(0x8002,ident,{'ok':True,'phase':'factory-constructed','module':body.decode(),'callback_support':['GetDriverType'],'lifecycle_ready':False,'missing_services':[]})
 elif op==10: send(0x800a,ident,{'ok':True,'native_result':0,'lifecycle_ready':False,'missing_services':[]})
 elif op==17:
  record({'operation':'project_loaded'})
  send(0x4000,ident,{'kind':'synthetic-project-loaded-request'})
  if mode=='event-error': send(0x8011,ident,{'ok':False,'error':'synthetic ProjectLoaded failure'})
  else:
   send(0x4001,ident,{'service':'project.is_loading'})
   replyop,replyid,reply=read()
   if replyop!=0x4002 or replyid!=ident or reply!=b'\x01\x00': raise SystemExit(4)
   send(0x8011,ident,{'ok':True,'response_hex':b'<synthetic_project_loaded/>'.hex()})
   project_pending=True
 elif op==20:
  commands+=1
  fields=command_fields(body)
  record({'operation':'command','sequence':commands})
  send(0x4000,ident,dict({'kind':'synthetic-command-received','sequence':commands,'pid':os.getpid()},**fields))
  write(ident,b'command-effect',b'partial-side-effect')
  with open(os.path.join(directory,'command-entered'),'w') as receipt: receipt.write(str(commands))
  if mode=='command-gated' and commands==1:
   while not os.path.exists(os.path.join(directory,'command-continue')): time.sleep(.002)
  if mode=='command-timeout': time.sleep(30)
  if mode=='command-error' and commands==1:
   send(0x8014,ident,{'ok':False,'error':'synthetic command operation failure'})
  else: send(0x8014,ident,{'ok':True,'native_result':-17,'return_hex':'00ff806c6f00'})
 elif op==16:
  record({'operation':'poll'})
  polls+=1
  if project_pending:
   send(0x4000,ident,{'kind':'synthetic-project-loaded-delivered'})
   project_pending=False
  if mode in ('hung','blocked-host'):
   send(0x4000,ident,{'kind':'synthetic-partial-receipt','poll':polls,'pid':os.getpid()})
   if mode=='blocked-host': write(ident,b'blocked',b'1')
   time.sleep(30)
  if mode=='progress':
   write(ident,str(polls).encode(),b'observed')
   send(0x4000,ident,{'kind':'synthetic-callback','poll':polls})
  if mode=='flood': send(0x4000,ident,{'kind':'synthetic-flood','payload':'x'*2048,'poll':polls})
  if mode=='callback-error' and polls==1: send(0x4000,ident,{'kind':'native-timer-callback-error','timer_id':7})
  send(0x8010,ident,{'ok':True,'handlers':1 if mode in ('progress','flood') else 0,'timer_callbacks':polls if mode=='progress' else 0,'active_timers':1 if mode=='progress' else 0})
 elif op==5:
  record({'operation':'release'})
  if mode=='progress' or mode.startswith('command-'): write(ident,b'release',b'identity-still-live')
  send(0x8005,ident,{'ok':True,'release_remaining':0})
  raise SystemExit(0)
 else: send(op|0x8000,ident,{'ok':False,'error':'unknown synthetic operation'})
"#;

    struct SyntheticServices {
        context: NativeContext,
        writes: Arc<AtomicUsize>,
        entered: Arc<AtomicUsize>,
        database: rusqlite::Connection,
        unblock: Option<mpsc::Receiver<()>>,
    }

    impl HostServices for SyntheticServices {
        fn persistence_read(
            &mut self,
            _: u32,
            _: &[u8],
            _: bool,
        ) -> Result<Option<Vec<u8>>, String> {
            Ok(None)
        }

        fn project_loading(&mut self) -> Result<bool, String> {
            self.context.project_loading()
        }

        fn persistence_write(
            &mut self,
            id: u32,
            key: &[u8],
            value: &[u8],
            _: bool,
        ) -> Result<bool, String> {
            if self.context.track(id)? != NativeDriverReference::CurrentDriver {
                return Err("synthetic callback lost its native registry ownership".into());
            }
            self.entered.fetch_add(1, Ordering::SeqCst);
            if let Some(unblock) = self.unblock.take() {
                unblock.recv().map_err(|error| error.to_string())?;
                return Ok(true);
            }
            self.database
                .execute(
                    "INSERT INTO receipts (key,value) VALUES (?1,?2)",
                    (key, value),
                )
                .map_err(|error| error.to_string())?;
            self.writes.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        }
    }

    struct Fixture {
        directory: PathBuf,
        database: PathBuf,
        cleanup: PathBuf,
        registry: native_registry::SharedRegistry,
        context: NativeContext,
        writes: Arc<AtomicUsize>,
        entered: Arc<AtomicUsize>,
    }

    impl Fixture {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "c4-native-runtime-synthetic-{}-{nonce}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&directory).unwrap();
            let registry = native_registry::registry();
            Self {
                database: directory.join("receipts.sqlite"),
                cleanup: directory.join("cleanup"),
                directory,
                context: NativeContext::new(Arc::clone(&registry)).unwrap(),
                registry,
                writes: Arc::new(AtomicUsize::new(0)),
                entered: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn session(
            &self,
            mode: &str,
            unblock: Option<mpsc::Receiver<()>>,
        ) -> (NativeSession, NativeRegistration) {
            self.session_with_timeout(mode, unblock, Duration::from_millis(400))
        }

        fn session_with_timeout(
            &self,
            mode: &str,
            unblock: Option<mpsc::Receiver<()>>,
            operation_timeout: Duration,
        ) -> (NativeSession, NativeRegistration) {
            let database = rusqlite::Connection::open(&self.database).unwrap();
            database
                .execute("CREATE TABLE receipts (key BLOB, value BLOB)", [])
                .unwrap();
            let services = SyntheticServices {
                context: self.context.clone(),
                writes: Arc::clone(&self.writes),
                entered: Arc::clone(&self.entered),
                database,
                unblock,
            };
            let mut command = CommandSpec::new("/usr/bin/python3");
            command.args = vec![
                "-c".into(),
                SYNTHETIC_WORKER.into(),
                mode.into(),
                self.directory.as_os_str().to_owned(),
            ];
            let mut config = WorkerConfig::new(command);
            config.operation_timeout = operation_timeout;
            let mut cleanup = CommandSpec::new("/usr/bin/python3");
            cleanup.args = [
                "-c".into(),
                "import pathlib,sys; pathlib.Path(sys.argv[1]).open('ab').write(b'cleaned')".into(),
                self.cleanup.as_os_str().to_owned(),
            ]
            .into();
            config.cleanup = Some(cleanup);
            let mut session =
                NativeSession::spawn_with_services(config, Box::new(services)).unwrap();
            session.enable_director_context().unwrap();
            session.enable_native_timers().unwrap();
            session.enable_system_events().unwrap();
            session.enable_variable_manager().unwrap();
            session.load("synthetic.c4l").unwrap();
            let registration = self.context.register(205).unwrap();
            assert_eq!(
                session
                    .probe_initialize_with_xml(205, b"<devicedata/>")
                    .unwrap()
                    .native_result,
                0
            );
            (session, registration)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "synthetic runtime condition timed out"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn assert_cleaned(fixture: &Fixture) {
        assert_eq!(std::fs::read(&fixture.cleanup).unwrap(), b"cleaned");
        assert_eq!(
            fixture.context.track(205).unwrap(),
            NativeDriverReference::Missing
        );
    }

    fn explicit_command() -> NativeCommand {
        NativeCommand {
            name: vec![b'X', 0, 255],
            owner_id: 205,
            context_word: 0x8765_4321,
            parameters: [
                (
                    b"text".as_slice(),
                    b"STRING".as_slice(),
                    NativeCommandValue::Text(vec![0, 128, 255]),
                ),
                (b"signed", b"INTEGER", NativeCommandValue::Integer(i32::MIN)),
                (b"unsigned", b"UINT", NativeCommandValue::Unsigned(u32::MAX)),
                (b"boolean", b"BOOL", NativeCommandValue::Boolean(true)),
                (b"double", b"NUMBER", NativeCommandValue::Double(-0.0)),
            ]
            .into_iter()
            .map(|(name, type_name, value)| NativeCommandParameter {
                name: name.to_vec(),
                type_name: type_name.to_vec(),
                value,
            })
            .collect(),
        }
    }

    fn small_command() -> NativeCommand {
        NativeCommand {
            name: b"small".to_vec(),
            owner_id: 205,
            context_word: 0,
            parameters: Vec::new(),
        }
    }

    fn command_with_encoded_size(size: usize) -> NativeCommand {
        let mut command = small_command();
        // Four individually valid text values can fill an aggregate frame.
        let mut remaining = size - command.encoded_len().unwrap() - 4 * (13 + 6);
        for _ in 0..4 {
            let len = remaining.min(256 * 1024);
            command.parameters.push(NativeCommandParameter {
                name: Vec::new(),
                type_name: b"STRING".to_vec(),
                value: NativeCommandValue::Text(vec![b'x'; len]),
            });
            remaining -= len;
        }
        assert_eq!(remaining, 0);
        assert_eq!(command.encoded_len().unwrap(), size);
        command
    }

    fn command_entered(fixture: &Fixture) {
        wait_until(|| fixture.directory.join("command-entered").exists());
    }

    fn continue_command(fixture: &Fixture) {
        std::fs::write(fixture.directory.join("command-continue"), b"continue").unwrap();
    }

    fn worker_operations(fixture: &Fixture) -> Vec<Value> {
        std::fs::read_to_string(fixture.directory.join("operations.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn operation_count(fixture: &Fixture, operation: &str) -> usize {
        worker_operations(fixture)
            .iter()
            .filter(|value| value["operation"] == operation)
            .count()
    }

    fn assert_command_cleanup_once(fixture: &Fixture) {
        assert_cleaned(fixture);
        assert_eq!(operation_count(fixture, "release"), 1);
        let database = rusqlite::Connection::open(&fixture.database).unwrap();
        let releases: usize = database
            .query_row(
                "SELECT count(*) FROM receipts WHERE key=?1 AND value=?2",
                (b"release".as_slice(), b"identity-still-live".as_slice()),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(releases, 1, "Release must retain ownership and run once");
    }

    #[test]
    fn synthetic_explicit_typed_command_returns_exact_binary_callback_result() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("command-return", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let report = runtime
            .submit_command(explicit_command())
            .unwrap()
            .wait(Duration::from_secs(2))
            .unwrap();
        assert_eq!(report.native_result, -17);
        assert_eq!(report.return_bytes, [0, 255, 128, b'l', b'o', 0]);
        let status = runtime.status();
        assert_eq!(status.commands_accepted, 1);
        assert_eq!(status.commands_completed, 1);
        assert_eq!(status.commands_failed, 0);
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.command_input_bytes, 0);
        let observations = runtime.take_events();
        let completion = observations
            .iter()
            .find(|value| value.operation == "native_command")
            .unwrap();
        assert_eq!(
            completion.response_bytes.as_deref(),
            Some([0, 255, 128, b'l', b'o', 0].as_slice())
        );
        assert!(completion.error.is_none());
        let fields = completion
            .events
            .iter()
            .find(|value| value["kind"] == "synthetic-command-received")
            .unwrap();
        assert_eq!(fields["name_hex"], "5800ff");
        assert_eq!(fields["owner_id"], 205);
        assert_eq!(fields["context_word"], 0x8765_4321u32);
        assert_eq!(
            fields["parameters"],
            serde_json::json!([
                {"name_hex":"74657874","type_hex":"535452494e47","kind":1,"value_hex":"0080ff"},
                {"name_hex":"7369676e6564","type_hex":"494e5445474552","kind":2,"value_hex":"80000000"},
                {"name_hex":"756e7369676e6564","type_hex":"55494e54","kind":3,"value_hex":"ffffffff"},
                {"name_hex":"626f6f6c65616e","type_hex":"424f4f4c","kind":4,"value_hex":"01"},
                {"name_hex":"646f75626c65","type_hex":"4e554d424552","kind":5,"value_hex":"8000000000000000"}
            ])
        );
        let callback_return = completion
            .events
            .iter()
            .find(|value| value["kind"] == "native-command-return")
            .unwrap();
        assert_eq!(callback_return["native_result"], -17);
        assert_eq!(callback_return["command_recognition_verified"], false);
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_command_cleanup_once(&fixture);
    }

    #[test]
    fn synthetic_command_operation_error_keeps_responsive_worker_and_owner_alive() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("command-error", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let error = runtime
            .submit_command(small_command())
            .unwrap()
            .wait(Duration::from_secs(2))
            .unwrap_err();
        assert!(error.contains("synthetic command operation failure"));
        let before = runtime.status().poll_operations;
        let report = runtime
            .submit_command(small_command())
            .unwrap()
            .wait(Duration::from_secs(2))
            .unwrap();
        assert_eq!(report.native_result, -17);
        wait_until(|| runtime.status().poll_operations > before);
        let status = runtime.status();
        assert_eq!(status.phase, NativeRuntimePhase::Running);
        assert_eq!(status.commands_completed, 2);
        assert_eq!(status.commands_failed, 1);
        assert!(status.last_error.is_none());
        let observations = runtime.take_events();
        let commands: Vec<_> = observations
            .iter()
            .filter(|value| value.operation == "native_command")
            .collect();
        assert_eq!(commands.len(), 2);
        assert!(
            commands[0]
                .error
                .as_ref()
                .unwrap()
                .contains("synthetic command operation failure")
        );
        assert_eq!(commands[0].events[0]["kind"], "synthetic-command-received");
        assert!(commands[1].error.is_none());
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_eq!(operation_count(&fixture, "command"), 2);
        assert_command_cleanup_once(&fixture);
    }

    #[test]
    fn synthetic_command_transport_timeout_retains_effects_and_fails_queued_tickets() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("command-timeout", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let executing = runtime.submit_command(small_command()).unwrap();
        command_entered(&fixture);
        let queued: Vec<_> = (0..2)
            .map(|_| runtime.submit_command(small_command()).unwrap())
            .collect();
        assert!(
            executing
                .wait(Duration::from_secs(2))
                .unwrap_err()
                .contains("deadline exceeded")
        );
        for ticket in queued {
            assert!(
                ticket
                    .wait(Duration::from_secs(2))
                    .unwrap_err()
                    .contains("stopped before accepted command executed")
            );
        }
        let status = runtime.shutdown(Duration::from_secs(2)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Faulted);
        assert_eq!(status.commands_accepted, 3);
        assert_eq!(status.commands_completed, 3);
        assert_eq!(status.commands_failed, 3);
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.command_input_bytes, 0);
        assert_eq!(operation_count(&fixture, "command"), 1);
        let observations = runtime.take_events();
        let partial = observations
            .iter()
            .find(|value| value.operation == "native_command")
            .unwrap();
        assert_eq!(partial.events[0]["kind"], "synthetic-command-received");
        assert!(partial.response_bytes.is_none());
        assert!(
            partial
                .error
                .as_ref()
                .unwrap()
                .contains("deadline exceeded")
        );
        assert_eq!(
            observations
                .iter()
                .filter(|value| value.operation == "native_command_cancelled")
                .count(),
            2
        );
        let database = rusqlite::Connection::open(&fixture.database).unwrap();
        let value: Vec<u8> = database
            .query_row(
                "SELECT value FROM receipts WHERE key=?1",
                [b"command-effect".as_slice()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(value, b"partial-side-effect");
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_expired_caller_wait_does_not_cancel_or_retry_and_owner_serializes_rpcs() {
        let fixture = Fixture::new();
        let (session, registration) =
            fixture.session_with_timeout("command-gated", None, Duration::from_secs(3));
        let controller = Mutex::new(());
        let _controller_guard = controller.lock().unwrap();
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let ticket = runtime.submit_command(small_command()).unwrap();
        command_entered(&fixture);
        let polls = runtime.status().poll_operations;
        runtime.request_project_loaded().unwrap();
        let error = ticket.wait(Duration::from_millis(20)).unwrap_err();
        assert!(error.contains("caller wait expired and does not cancel"));
        let pending = runtime.status();
        assert_eq!(pending.commands_completed, 0);
        assert_eq!(pending.pending_commands, 1);
        assert_eq!(pending.poll_operations, polls);
        assert!(pending.project_loaded_pending);
        assert!(!pending.project_loaded_completed);
        assert_eq!(operation_count(&fixture, "project_loaded"), 0);
        assert_eq!(operation_count(&fixture, "command"), 1);
        continue_command(&fixture);
        wait_until(|| {
            runtime.status().commands_completed == 1
                && runtime.status().project_loaded_completed
                && runtime.status().poll_operations > polls
        });
        let observations = runtime.take_events();
        let command_index = observations
            .iter()
            .position(|value| value.operation == "native_command")
            .unwrap();
        let loaded_index = observations
            .iter()
            .position(|value| value.operation == "native_project_loaded")
            .unwrap();
        assert!(command_index < loaded_index);
        assert_eq!(
            observations[command_index].response_bytes.as_deref(),
            Some([0, 255, 128, b'l', b'o', 0].as_slice())
        );
        assert_eq!(
            observations[loaded_index].response_bytes.as_deref(),
            Some(b"<synthetic_project_loaded/>".as_slice())
        );
        assert_eq!(runtime.status().commands_failed, 0);
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_eq!(operation_count(&fixture, "command"), 1);
        assert_command_cleanup_once(&fixture);
    }

    #[test]
    fn synthetic_command_count_bound_and_shutdown_cancel_queued_work_once() {
        let fixture = Fixture::new();
        let (session, registration) =
            fixture.session_with_timeout("command-gated", None, Duration::from_secs(3));
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let executing = runtime.submit_command(small_command()).unwrap();
        command_entered(&fixture);
        let queued: Vec<_> = (1..MAX_PENDING_COMMANDS)
            .map(|_| runtime.submit_command(small_command()).unwrap())
            .collect();
        let rejected = runtime
            .submit_command(small_command())
            .err()
            .expect("seventeenth command must be rejected");
        assert!(rejected.contains("capacity reached"));
        let pending = runtime.status();
        assert_eq!(pending.commands_accepted, MAX_PENDING_COMMANDS as u64);
        assert_eq!(pending.pending_commands, MAX_PENDING_COMMANDS);
        assert_eq!(
            pending.command_input_bytes,
            MAX_PENDING_COMMANDS * small_command().encoded_len().unwrap()
        );
        runtime.request_shutdown();
        runtime.request_shutdown();
        assert!(runtime.submit_command(small_command()).is_err());
        continue_command(&fixture);
        assert_eq!(
            executing
                .wait(Duration::from_secs(2))
                .unwrap()
                .native_result,
            -17
        );
        for ticket in queued {
            assert!(
                ticket
                    .wait(Duration::from_secs(2))
                    .unwrap_err()
                    .contains("stopped before accepted command executed")
            );
        }
        let status = runtime.shutdown(Duration::from_secs(2)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Stopped);
        assert_eq!(status.commands_completed, MAX_PENDING_COMMANDS as u64);
        assert_eq!(status.commands_failed, MAX_PENDING_COMMANDS as u64 - 1);
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.command_input_bytes, 0);
        assert_eq!(operation_count(&fixture, "command"), 1);
        assert_eq!(
            runtime
                .take_events()
                .iter()
                .filter(|value| value.operation == "native_command_cancelled")
                .count(),
            MAX_PENDING_COMMANDS - 1
        );
        runtime.shutdown(Duration::from_secs(2)).unwrap();
        assert_command_cleanup_once(&fixture);
    }

    #[test]
    fn synthetic_command_aggregate_byte_bound_counts_in_flight_and_queued_input() {
        let fixture = Fixture::new();
        let (session, registration) =
            fixture.session_with_timeout("command-gated", None, Duration::from_secs(3));
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        let executing = runtime.submit_command(small_command()).unwrap();
        command_entered(&fixture);
        let remaining = MAX_COMMAND_INPUT_BYTES - small_command().encoded_len().unwrap();
        let queued = runtime
            .submit_command(command_with_encoded_size(remaining))
            .unwrap();
        let pending = runtime.status();
        assert_eq!(pending.pending_commands, 2);
        assert_eq!(pending.command_input_bytes, MAX_COMMAND_INPUT_BYTES);
        assert!(
            runtime
                .submit_command(small_command())
                .err()
                .unwrap()
                .contains("capacity reached")
        );
        assert_eq!(runtime.status().commands_accepted, 2);
        runtime.request_shutdown();
        continue_command(&fixture);
        executing.wait(Duration::from_secs(2)).unwrap();
        assert!(
            queued
                .wait(Duration::from_secs(2))
                .unwrap_err()
                .contains("stopped before accepted command executed")
        );
        let status = runtime.shutdown(Duration::from_secs(2)).unwrap();
        assert_eq!(status.command_input_bytes, 0);
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.commands_completed, 2);
        assert_eq!(operation_count(&fixture, "command"), 1);
        assert_command_cleanup_once(&fixture);
    }

    #[test]
    fn synthetic_background_callbacks_progress_while_controller_lock_is_held() {
        let fixture = Fixture::new();
        let controller = Mutex::new(());
        let _controller_guard = controller.lock().unwrap();
        let (session, registration) = fixture.session("progress", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, DEFAULT_POLL_INTERVAL).unwrap();
        wait_until(|| fixture.writes.load(Ordering::SeqCst) >= 3);
        assert_eq!(
            fixture.context.track(205).unwrap(),
            NativeDriverReference::CurrentDriver
        );
        let status = runtime.shutdown(Duration::from_secs(3)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Stopped);
        assert_eq!(status.shutdown_report.unwrap().release_remaining, Some(0));
        assert!(status.cleanup_complete);
        assert_cleaned(&fixture);
        let database = rusqlite::Connection::open(&fixture.database).unwrap();
        let writes: usize = database
            .query_row("SELECT count(*) FROM receipts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(writes, fixture.writes.load(Ordering::SeqCst));
        let release: Vec<u8> = database
            .query_row(
                "SELECT value FROM receipts WHERE key=?1",
                [b"release".as_slice()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(release, b"identity-still-live");
        let observations = runtime.take_events();
        assert!(
            observations
                .iter()
                .flat_map(|value| &value.events)
                .any(|event| event["kind"] == "synthetic-callback")
        );
        assert_eq!(observations.last().unwrap().operation, "native_shutdown");
        assert!(runtime.take_events().is_empty());
    }

    #[test]
    fn synthetic_hard_timeout_preserves_partial_receipts_and_removes_ownership() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("hung", None);
        let start = Instant::now();
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(5)).unwrap();
        wait_until(|| runtime.status().cleanup_complete);
        let status = runtime.shutdown(Duration::from_secs(1)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Faulted);
        assert!(status.last_error.unwrap().contains("deadline exceeded"));
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_cleaned(&fixture);
        let events = runtime.take_events();
        let partial: Vec<_> = events
            .iter()
            .flat_map(|value| &value.events)
            .filter(|event| event["kind"] == "synthetic-partial-receipt")
            .collect();
        assert_eq!(
            partial.len(),
            1,
            "a failed shutdown must not duplicate the prior RPC receipt"
        );
        let pid = partial[0]["pid"].as_u64().unwrap();
        assert!(
            !std::process::Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success(),
            "synthetic timed-out process was not reaped"
        );
    }

    #[test]
    fn synthetic_drop_does_not_join_a_blocked_host_callback() {
        let fixture = Fixture::new();
        let (unblock, blocked) = mpsc::channel();
        let (session, registration) = fixture.session("blocked-host", Some(blocked));
        let runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(5)).unwrap();
        wait_until(|| fixture.entered.load(Ordering::SeqCst) == 1);
        let start = Instant::now();
        drop(runtime);
        assert!(start.elapsed() < Duration::from_millis(100));
        // A deliberately blocked Rust provider cannot be killed. The bounded
        // native RPC still expires and drops registry ownership independently.
        wait_until(|| fixture.context.track(205).unwrap() == NativeDriverReference::Missing);
        assert_cleaned(&fixture);
        unblock.send(()).unwrap();
    }

    #[test]
    fn synthetic_shutdown_wait_deadline_does_not_join_a_blocked_host_callback() {
        let fixture = Fixture::new();
        let (unblock, blocked) = mpsc::channel();
        let (session, registration) = fixture.session("blocked-host", Some(blocked));
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(5)).unwrap();
        wait_until(|| fixture.entered.load(Ordering::SeqCst) == 1);
        let request_start = Instant::now();
        runtime.request_project_loaded().unwrap();
        assert!(request_start.elapsed() < Duration::from_millis(100));
        assert!(runtime.status().project_loaded_pending);
        let start = Instant::now();
        assert!(
            runtime
                .shutdown(Duration::from_millis(20))
                .unwrap_err()
                .contains("wait deadline exceeded")
        );
        assert!(start.elapsed() < Duration::from_millis(150));
        let status = runtime.shutdown(Duration::from_secs(3)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Faulted);
        assert!(status.cleanup_complete);
        assert!(!status.project_loaded_completed);
        assert!(!status.project_loaded_pending);
        assert!(
            status
                .project_loaded_error
                .unwrap()
                .contains("stopped before ProjectLoaded")
        );
        let observations = runtime.take_events();
        let cancellation = observations
            .iter()
            .find(|observation| observation.operation == "native_project_loaded")
            .unwrap();
        assert!(cancellation.response_bytes.is_none());
        assert!(
            cancellation
                .error
                .as_ref()
                .unwrap()
                .contains("stopped before")
        );
        assert_cleaned(&fixture);
        unblock.send(()).unwrap();
    }

    #[test]
    fn synthetic_project_loaded_request_records_actual_owner_thread_completion() {
        let fixture = Fixture::new();
        native_registry::set_project_loading(&fixture.registry, true).unwrap();
        let (session, registration) = fixture.session("idle", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        native_registry::set_project_loading(&fixture.registry, false).unwrap();
        runtime.request_project_loaded().unwrap();
        assert!(
            runtime
                .request_project_loaded()
                .unwrap_err()
                .contains("already")
        );
        wait_until(|| runtime.status().project_loaded_completed);
        let status = runtime.status();
        wait_until(|| runtime.status().poll_operations > status.poll_operations);
        assert_eq!(status.phase, NativeRuntimePhase::Running);
        assert!(!status.project_loaded_pending);
        assert!(status.project_loaded_error.is_none());
        let observations = runtime.take_events();
        let completion = observations
            .iter()
            .find(|observation| observation.operation == "native_project_loaded")
            .unwrap();
        assert_eq!(
            completion.response_bytes.as_deref(),
            Some(b"<synthetic_project_loaded/>".as_slice())
        );
        assert!(completion.error.is_none());
        assert_eq!(
            completion.events[0]["kind"],
            "synthetic-project-loaded-request"
        );
        assert!(
            observations
                .iter()
                .filter(|observation| observation.operation == "native_poll")
                .flat_map(|observation| &observation.events)
                .any(|event| event["kind"] == "synthetic-project-loaded-delivered")
        );
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_project_loaded_failure_preserves_its_partial_operation_receipt() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("event-error", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        runtime.request_project_loaded().unwrap();
        wait_until(|| runtime.status().cleanup_complete);
        let status = runtime.shutdown(Duration::from_secs(2)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Faulted);
        assert!(status.project_loaded_completed);
        assert!(
            status
                .project_loaded_error
                .unwrap()
                .contains("synthetic ProjectLoaded failure")
        );
        let observations = runtime.take_events();
        let completion = observations
            .iter()
            .find(|observation| observation.operation == "native_project_loaded")
            .unwrap();
        assert!(completion.response_bytes.is_none());
        assert_eq!(completion.events.len(), 1);
        assert_eq!(
            completion.events[0]["kind"],
            "synthetic-project-loaded-request"
        );
        assert!(completion.error.is_some());
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_idle_reports_do_not_fill_the_bounded_queue() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("idle", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        wait_until(|| runtime.status().poll_operations >= 100);
        let status = runtime.status();
        assert_eq!(status.queued_observations, 0);
        assert_eq!(status.queued_bytes, 0);
        assert!(!status.overflowed);
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_eq!(runtime.take_events().len(), 1);
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_callback_error_receipt_does_not_mark_a_responding_worker_dead() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("callback-error", None);
        let mut runtime =
            NativeRuntime::spawn(session, registration, Duration::from_millis(1)).unwrap();
        wait_until(|| runtime.status().poll_operations >= 10);
        let status = runtime.status();
        assert_eq!(status.phase, NativeRuntimePhase::Running);
        assert_eq!(status.callback_failures, 1);
        assert!(status.last_error.is_none());
        let observations = runtime.take_events();
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].callback_failures, 1);
        assert_eq!(observations[0].events[0]["timer_id"], 7);
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap().phase,
            NativeRuntimePhase::Stopped
        );
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_overflow_retains_prior_receipts_and_faults_explicitly() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("flood", None);
        let mut runtime = NativeRuntime::spawn_with_limits(
            session,
            registration,
            Duration::from_millis(1),
            2,
            8192,
        )
        .unwrap();
        wait_until(|| runtime.status().cleanup_complete);
        let status = runtime.shutdown(Duration::from_secs(1)).unwrap();
        assert_eq!(status.phase, NativeRuntimePhase::Faulted);
        assert!(status.overflowed);
        assert_eq!(status.queued_observations, 2);
        assert!(status.queued_bytes <= 8192);
        assert_eq!(status.dropped_events, 1);
        assert!(status.dropped_observations >= 1);
        let observations = runtime.take_events();
        assert_eq!(observations[0].events[0]["poll"], 1);
        assert_eq!(observations[1].events[0]["poll"], 2);
        assert_eq!(runtime.status().queued_bytes, 0);
        assert_cleaned(&fixture);
    }

    #[test]
    fn synthetic_byte_limit_also_stops_an_oversized_first_observation() {
        let fixture = Fixture::new();
        let (session, registration) = fixture.session("flood", None);
        let mut runtime = NativeRuntime::spawn_with_limits(
            session,
            registration,
            Duration::from_millis(1),
            256,
            1024,
        )
        .unwrap();
        wait_until(|| runtime.status().cleanup_complete);
        let status = runtime.shutdown(Duration::from_secs(1)).unwrap();
        assert!(status.overflowed);
        assert!(status.queued_bytes <= 1024);
        assert!(status.dropped_bytes > 2048);
        assert_eq!(status.dropped_events, 1);
        assert_cleaned(&fixture);
    }
}
