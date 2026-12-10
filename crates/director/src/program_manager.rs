//! Explicit service programming, separate from native code_items decoding.
//!
//! The operator selects a validated program library and working project. One
//! scheduler turn runs per service poll, so a poll dispatches at most one
//! effecting operation. Expression reads retain their separate AST/byte bounds.
//! Driver commands retain their existing supervised deadline. Host
//! feedback queues more tasks after the turn; it never recursively executes a
//! program while SQLite/driver callbacks are on the stack.
use crate::{driver_manager::DriverManager, program_config};
use c4_project::{
    ControllerStore, VariableEvent, VariableKey, VariableMutation,
    execution::{
        AdvanceReport, Command, Completion, ExecutionError, ExecutionHost, Scheduler, Value,
        checkpoint::{CheckpointError, CheckpointStore},
    },
};
use c4_protocol::{device_command::DeviceCommand, events::EventBroker};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const MAX_FEEDBACK_BYTES: usize = 4 * 1024 * 1024;
const MAX_FEEDBACK_EVENTS: usize = 256;
const MAX_READS_PER_TURN: usize = 64;
const HOST_ADMISSION_WINDOW: Duration = Duration::from_secs(5);

pub struct ProgramManager {
    scheduler: Scheduler,
    checkpoint: Option<CheckpointStore>,
    triggers: Vec<program_config::VariableTrigger>,
    origin: Option<Instant>,
    base_ms: u64,
}

impl ProgramManager {
    /// Validates all definitions first. Checkpoints are explicit OpenControl files;
    /// a corrupt or incompatible existing file fails startup, without reset.
    pub fn load(path: &Path) -> crate::Result<Self> {
        let loaded = program_config::load(path)?;
        let mut checkpoint = match &loaded.checkpoint {
            Some(path) => match fs::symlink_metadata(path) {
                Ok(metadata) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
                            return Err("program checkpoint must be a private regular file".into());
                        }
                    }
                    if !metadata.is_file() {
                        return Err("program checkpoint must be a regular file".into());
                    }
                    Some(CheckpointStore::open_existing(path)?)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Some(CheckpointStore::create(path)?)
                }
                Err(error) => return Err(error.into()),
            },
            None => None,
        };
        let (mut scheduler, initialize) = match checkpoint.as_mut() {
            Some(store) => match store.restore(loaded.library.clone()) {
                Ok(recovery) => {
                    if let Some(task) = recovery.interrupted {
                        crate::logging::warn(
                            "director.programming",
                            &format!("quarantined interrupted program task {}", task.task_id),
                        );
                    }
                    (recovery.scheduler, false)
                }
                Err(CheckpointError::Empty) => (loaded.library.scheduler(), true),
                Err(error) => return Err(error.into()),
            },
            None => (loaded.library.scheduler(), true),
        };
        if initialize {
            for program in loaded.startup {
                scheduler.start(program)?;
            }
            if let Some(store) = checkpoint.as_mut() {
                store.save(&scheduler)?;
            }
        }
        let base_ms = scheduler.now_milliseconds();
        Ok(Self {
            scheduler,
            checkpoint,
            triggers: loaded.variable_triggers,
            // Driver initialization and listener setup are outside program
            // execution time. The first service poll establishes this anchor.
            origin: None,
            base_ms,
        })
    }

    /// Queue exact-key Changed triggers after commit. Admission is bounded;
    /// failure cannot undo the project mutation and stops service programming.
    pub fn variable_changed(&mut self, key: VariableKey, value: &str) -> crate::Result<()> {
        let target = self.clock_now()?;
        self.scheduler.defer_due_work_to(target)?;
        let changed = admit_variable_change(&mut self.scheduler, &self.triggers, key, value)?;
        if (changed || self.scheduler.active_tasks() != 0)
            && let Some(checkpoint) = self.checkpoint.as_mut()
        {
            checkpoint.save(&self.scheduler)?;
        }
        Ok(())
    }

    /// Real monotonic elapsed time drives the existing virtual scheduler.
    /// Recovery freezes downtime and resumes at the saved logical clock.
    /// Overdue work is deferred to the present, preserving order while keeping
    /// newly executed delays relative to their real execution instant.
    pub fn poll(
        &mut self,
        store: &mut ControllerStore,
        drivers: &mut DriverManager,
        events: &EventBroker,
    ) -> crate::Result<()> {
        let target = self.clock_now()?;
        self.scheduler.defer_due_work_to(target)?;
        let origin = self.origin.expect("clock initialized");
        let base_ms = self.base_ms;
        let mut host = ProgramHost {
            store,
            drivers,
            events,
            feedback: Vec::new(),
            feedback_bytes: 0,
            feedback_failed: false,
            reads_left: MAX_READS_PER_TURN,
            started: Instant::now(),
        };
        // Idle logical time needs no disk write: there are no continuations to
        // recover. The next admission checkpoint captures the advanced clock.
        let report = if self.scheduler.active_tasks() == 0 {
            self.scheduler.advance_to(target, &mut host)?
        } else if let Some(checkpoint) = self.checkpoint.as_mut() {
            let triggers = &self.triggers;
            checkpoint.advance_to_with_hooks(
                &mut self.scheduler,
                target,
                &mut host,
                |scheduler, _| scheduler.defer_due_work_to(clock_at(origin, base_ms)?),
                |scheduler, host| {
                    if host.feedback_failed {
                        return Err(ExecutionError::Limit("program driver feedback"));
                    }
                    scheduler.defer_due_work_to(clock_at(origin, base_ms)?)?;
                    for (key, value) in std::mem::take(&mut host.feedback) {
                        admit_variable_change(scheduler, triggers, key, &value)?;
                    }
                    Ok(())
                },
            )?
        } else {
            self.scheduler.advance_to(target, &mut host)?
        };
        if host.feedback_failed {
            return Err("program driver feedback capacity or storage failure".into());
        }
        let feedback = std::mem::take(&mut host.feedback);
        drop(host);
        // Volatile execution uses the same receipt clock; durable execution
        // already records it in the after-turn hook before its commit.
        if self.checkpoint.is_none() {
            let receipt_time = self.clock_now()?;
            self.scheduler.defer_due_work_to(receipt_time)?;
        }
        log_outcomes(&report);
        for (key, value) in feedback {
            self.variable_changed(key, &value)?;
        }
        Ok(())
    }

    fn clock_now(&mut self) -> Result<u64, ExecutionError> {
        clock_at(*self.origin.get_or_insert_with(Instant::now), self.base_ms)
    }
}

fn clock_at(origin: Instant, base_ms: u64) -> Result<u64, ExecutionError> {
    let elapsed = u64::try_from(origin.elapsed().as_millis())
        .map_err(|_| ExecutionError::DeadlineOverflow)?;
    base_ms
        .checked_add(elapsed)
        .ok_or(ExecutionError::DeadlineOverflow)
}

fn admit_variable_change(
    scheduler: &mut Scheduler,
    triggers: &[program_config::VariableTrigger],
    key: VariableKey,
    value: &str,
) -> Result<bool, ExecutionError> {
    let programs: Vec<_> = triggers
        .iter()
        .filter(|trigger| {
            trigger.key == key
                && trigger
                    .equals
                    .as_deref()
                    .is_none_or(|expected| expected == value)
        })
        .map(|trigger| trigger.program_id)
        .collect();
    if programs.len() > program_config::SERVICE_MAX_TASKS - scheduler.active_tasks() {
        return Err(ExecutionError::Limit("program trigger tasks"));
    }
    let woken = scheduler.wake_waiters()?;
    for program in &programs {
        scheduler.start(*program)?;
    }
    Ok(woken != 0 || !programs.is_empty())
}

fn log_outcomes(report: &AdvanceReport) {
    for outcome in &report.outcomes {
        if matches!(outcome.completion, Completion::Failed(_)) {
            // Host errors may contain driver-provided text. Public diagnostics
            // retain identities only; explicit driver journals hold details.
            crate::logging::warn(
                "director.programming",
                &format!(
                    "program {} task {} failed",
                    outcome.program_id, outcome.task_id
                ),
            );
        }
    }
}

struct ProgramHost<'a> {
    store: &'a mut ControllerStore,
    drivers: &'a mut DriverManager,
    events: &'a EventBroker,
    feedback: Vec<(VariableKey, String)>,
    feedback_bytes: usize,
    feedback_failed: bool,
    reads_left: usize,
    started: Instant,
}

impl ProgramHost<'_> {
    fn admit(&self) -> Result<(), String> {
        if self.started.elapsed() >= HOST_ADMISSION_WINDOW {
            return Err("program host admission window exceeded".into());
        }
        Ok(())
    }

    fn record_event(&mut self, event: VariableEvent) {
        if let VariableEvent::Changed { key, value, .. } = event {
            if self.feedback.len() >= MAX_FEEDBACK_EVENTS
                || value.len() > MAX_FEEDBACK_BYTES.saturating_sub(self.feedback_bytes)
            {
                self.feedback_failed = true;
            } else {
                self.feedback_bytes += value.len();
                self.feedback.push((key, value));
            }
        }
    }

    fn collect_driver_feedback(&mut self) -> Result<(), String> {
        for event in self.drivers.take_project_feedback() {
            crate::controller::publish_variable_event(&event, self.events);
            self.record_event(event);
        }
        if self.drivers.check_project_feedback().is_err() {
            self.feedback_failed = true;
        }
        if self.feedback_failed {
            Err("program driver feedback capacity or storage failure".into())
        } else {
            Ok(())
        }
    }
}

impl ExecutionHost for ProgramHost<'_> {
    fn read_variable(&mut self, key: VariableKey) -> Result<Value, String> {
        self.admit()?;
        self.reads_left = self
            .reads_left
            .checked_sub(1)
            .ok_or("program variable read budget exceeded")?;
        self.store
            .variable(key)
            .map_err(|error| error.to_string())?
            .map(|variable| Value::Text(variable.value))
            .ok_or_else(|| "program variable does not exist".into())
    }

    fn write_variable(&mut self, key: VariableKey, value: Value) -> Result<(), String> {
        self.admit()?;
        let Value::Text(value) = value else {
            return Err("program project writes require exact lexical text".into());
        };
        if self.feedback.len() >= MAX_FEEDBACK_EVENTS
            || value.len() > MAX_FEEDBACK_BYTES.saturating_sub(self.feedback_bytes)
        {
            return Err("program feedback capacity reached before mutation".into());
        }
        let receipts = self
            .store
            .mutate_variables(&[VariableMutation::SetValue {
                key,
                value,
                expected: None,
            }])
            .map_err(|error| error.to_string())?;
        for receipt in receipts {
            crate::controller::notify_committed_change(&receipt, self.drivers, self.events);
            if let Some(event) = receipt.event {
                self.record_event(event);
            }
        }
        self.collect_driver_feedback()
    }

    fn command(&mut self, command: &Command) -> Result<(), String> {
        self.admit()?;
        let device_id = u32::try_from(command.device_id)
            .ok()
            .filter(|id| *id != 0)
            .ok_or("invalid program command target")?;
        let params = command
            .parameters
            .iter()
            .map(|(key, value)| {
                let Value::Text(value) = value else {
                    return Err("program driver parameters require text".to_owned());
                };
                Ok((key.clone(), value.clone()))
            })
            .collect::<Result<_, _>>()?;
        let result = self.drivers.execute_program(
            device_id,
            DeviceCommand {
                command: command.name.clone(),
                params,
            },
        );
        // A failed callback can have produced valid effects before its error.
        // Admit those child triggers before the same post-turn checkpoint.
        self.collect_driver_feedback()?;
        match result {
            Ok(true) => Ok(()),
            Ok(false) => Err("program driver command failed".into()),
            Err(_) => Err("program driver instance unavailable or command failed".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_protocol::events::{BrokerLimits, EventAccess, EventFilter};
    use serde_json::{Value as Json, json};
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    mod common {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../c4-project/tests/common/mod.rs"
        ));
    }

    const KEY: VariableKey = VariableKey {
        device_id: 100001,
        variable_id: 1,
    };
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "c4-program-service-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            }
            let path = path.canonicalize().unwrap();
            common::fixture(&path.join("project.db"));
            Self(path)
        }
        fn config(&self, mut data: Json, durable: bool) -> PathBuf {
            if durable {
                data["checkpoint"] = json!("program.sqlite");
            }
            let path = self.0.join("programs.json");
            fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
            path
        }
        fn store(&self) -> ControllerStore {
            ControllerStore::open_existing(self.0.join("project.db")).unwrap()
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn assign(value: &str) -> Json {
        json!({"op":"assign","device_id":100001,"variable_id":1,"value":{"op":"constant","value":{"type":"text","value":value}}})
    }
    fn broker() -> EventBroker {
        EventBroker::new(BrokerLimits::default()).unwrap()
    }
    fn write(store: &mut ControllerStore, value: &str) {
        store
            .mutate_variables(&[VariableMutation::SetValue {
                key: KEY,
                value: value.into(),
                expected: None,
            }])
            .unwrap();
    }

    #[test]
    fn service_timer_expiration_commits_a_project_change_and_survives_restart() {
        for durable in [false, true] {
            let scratch = Scratch::new();
            let path = scratch.config(json!({
                "schema_version":1,"startup":[1],
                "timers":[{"id":1,"name":"Service countdown","milliseconds":100,"on_expired":[2]}],
                "programs":[
                    {"id":1,"steps":[{"op":"start_timer","timer_id":1}]},
                    {"id":2,"steps":[assign("timer expired")]}
                ]
            }), durable);
            let mut store = scratch.store();
            let mut drivers = DriverManager::empty();
            let events = broker();
            let mut subscription = events
                .subscribe(vec![EventFilter::all()], EventAccess::all(), None)
                .unwrap();
            let mut manager = ProgramManager::load(&path).unwrap();
            manager.poll(&mut store, &mut drivers, &events).unwrap();
            manager.poll(&mut store, &mut drivers, &events).unwrap();
            assert!(manager.scheduler.timer_status(1).unwrap().running);
            assert_eq!(store.variable(KEY).unwrap().unwrap().value, "before");
            if durable {
                drop(manager);
                manager = ProgramManager::load(&path).unwrap();
                assert!(manager.scheduler.timer_status(1).unwrap().running);
            }
            // Advance the real-time adapter without a timing-sensitive sleep.
            manager.origin = Some(Instant::now() - Duration::from_millis(200));
            for _ in 0..4 {
                manager.poll(&mut store, &mut drivers, &events).unwrap();
            }
            assert_eq!(
                scratch.store().variable(KEY).unwrap().unwrap().value,
                "timer expired"
            );
            assert!(manager.scheduler.timer_status(1).unwrap().expired);
            assert_eq!(subscription.try_next().unwrap().unwrap().topic.event_id, 38);
            assert!(subscription.try_next().unwrap().is_none());
            if durable {
                drop(manager);
                write(&mut store, "manual");
                manager = ProgramManager::load(&path).unwrap();
                manager.origin = Some(Instant::now() - Duration::from_millis(400));
                for _ in 0..4 {
                    manager.poll(&mut store, &mut drivers, &events).unwrap();
                }
                assert_eq!(store.variable(KEY).unwrap().unwrap().value, "manual");
                assert!(manager.scheduler.timer_status(1).unwrap().expired);
            }
        }
    }

    #[test]
    fn durable_startup_mutation_publishes_after_commit_and_does_not_repeat() {
        let scratch = Scratch::new();
        let path=scratch.config(json!({"schema_version":1,"startup":[1],"programs":[{"id":1,"steps":[assign("committed")]}]}),true);
        let mut store = scratch.store();
        let mut drivers = DriverManager::empty();
        let events = broker();
        let mut subscription = events
            .subscribe(vec![EventFilter::all()], EventAccess::all(), None)
            .unwrap();
        let mut manager = ProgramManager::load(&path).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "before");
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        let event = subscription.try_next().unwrap().unwrap();
        assert_eq!(event.topic.event_id, 38);
        let wire: Json = serde_json::from_slice(&event.payload).unwrap();
        assert_eq!(wire["c4soap"]["params"][3]["value"], "committed");
        // An independent connection observes the committed row by delivery.
        assert_eq!(
            scratch.store().variable(KEY).unwrap().unwrap().value,
            "committed"
        );
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(manager.scheduler.active_tasks(), 0);
        drop(manager);
        write(&mut store, "manual");
        let mut recovered = ProgramManager::load(&path).unwrap();
        recovered.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "manual");
        assert!(subscription.try_next().unwrap().is_none());
    }

    #[test]
    fn variable_feedback_queues_new_tasks_without_recursive_execution() {
        let scratch = Scratch::new();
        let path = scratch.config(
            json!({"schema_version":1,
            "programs":[{"id":1,"steps":[assign("A")]},{"id":2,"steps":[assign("B")]}],
            "on_variable_changed":[
                {"device_id":100001,"variable_id":1,"equals":"A","program_id":2},
                {"device_id":100001,"variable_id":1,"equals":"B","program_id":1}
            ]}),
            false,
        );
        let mut store = scratch.store();
        let mut drivers = DriverManager::empty();
        let events = broker();
        let mut manager = ProgramManager::load(&path).unwrap();
        write(&mut store, "A");
        manager.variable_changed(KEY, "A").unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "A");
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "B");
        // The A-trigger created another task, but no nested turn ran in this poll.
        assert_eq!(manager.scheduler.active_tasks(), 2);
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "B");
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "A");
        assert!(manager.scheduler.active_tasks() <= 2);
    }

    #[test]
    fn driver_failure_preserves_prior_program_commit_and_stops_later_steps() {
        let scratch = Scratch::new();
        let path=scratch.config(json!({"schema_version":1,"startup":[1],"programs":[{"id":1,"steps":[
            assign("committed"),{"op":"command","device_id":123,"name":"Missing"},assign("must-not-run")]}]}),true);
        let mut store = scratch.store();
        let mut drivers = DriverManager::empty();
        let events = broker();
        let mut manager = ProgramManager::load(&path).unwrap();
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(manager.scheduler.active_tasks(), 0);
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "committed");
        drop(manager);
        let recovered = ProgramManager::load(&path).unwrap();
        assert_eq!(recovered.scheduler.active_tasks(), 0);
    }

    #[test]
    fn checkpoint_failures_do_not_reset_or_modify_foreign_state() {
        let scratch = Scratch::new();
        let path = scratch.config(
            json!({"schema_version":1,"programs":[{"id":1,"steps":[]}]}),
            true,
        );
        drop(ProgramManager::load(&path).unwrap());
        let checkpoint = scratch.0.join("program.sqlite");
        let before = fs::read(&checkpoint).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&checkpoint, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(ProgramManager::load(&path).is_err());
            assert_eq!(fs::read(&checkpoint).unwrap(), before);
            fs::set_permissions(&checkpoint, fs::Permissions::from_mode(0o600)).unwrap();
            fs::remove_file(&checkpoint).unwrap();
            std::os::unix::fs::symlink(scratch.0.join("project.db"), &checkpoint).unwrap();
            let project_before = fs::read(scratch.0.join("project.db")).unwrap();
            assert!(ProgramManager::load(&path).is_err());
            assert_eq!(
                fs::read(scratch.0.join("project.db")).unwrap(),
                project_before
            );
        }
    }

    #[test]
    fn internal_trigger_survives_restart_with_its_committed_source_turn() {
        let scratch = Scratch::new();
        let path=scratch.config(json!({"schema_version":1,"startup":[1],
            "programs":[{"id":1,"steps":[assign("go")]},{"id":2,"steps":[assign("child")]}],
            "on_variable_changed":[{"device_id":100001,"variable_id":1,"equals":"go","program_id":2}]}),true);
        let mut store = scratch.store();
        let mut drivers = DriverManager::empty();
        let events = broker();
        let mut manager = ProgramManager::load(&path).unwrap();
        manager.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "go");
        assert_eq!(manager.scheduler.active_tasks(), 2);
        drop(manager);
        write(&mut store, "manual");
        let mut recovered = ProgramManager::load(&path).unwrap();
        recovered.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "manual");
        recovered.poll(&mut store, &mut drivers, &events).unwrap();
        assert_eq!(store.variable(KEY).unwrap().unwrap().value, "child");
    }
}
