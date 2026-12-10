use c4_project::VariableKey;
use c4_project::execution::checkpoint::{CheckpointError, CheckpointStore};
use c4_project::execution::{
    Block, Command, Completion, ExecutionError, ExecutionHost, ExecutionLimits, Expression,
    ProgramLibrary, Step, Value,
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Default)]
struct Host {
    commands: Vec<String>,
    ready: bool,
    panic_after_delivery: bool,
}

impl ExecutionHost for Host {
    fn read_variable(&mut self, _: VariableKey) -> Result<Value, String> {
        Ok(Value::Boolean(self.ready))
    }

    fn write_variable(&mut self, _: VariableKey, _: Value) -> Result<(), String> {
        Err("not used".into())
    }

    fn command(&mut self, command: &Command) -> Result<(), String> {
        self.commands.push(command.name.clone());
        assert!(!self.panic_after_delivery, "simulated process interruption");
        Ok(())
    }
}

fn command(name: &str) -> Step {
    Step::Command(Command {
        device_id: 99,
        name: name.into(),
        parameters: BTreeMap::new(),
    })
}

fn library() -> ProgramLibrary {
    ProgramLibrary::new(
        BTreeMap::from([
            (
                1,
                Block::new(vec![
                    command("BEFORE"),
                    Step::Branch {
                        condition: Expression::Constant(Value::Boolean(true)),
                        when_true: vec![Step::Call { program_id: 2 }, command("AFTER_BRANCH")]
                            .into(),
                        when_false: vec![command("NEVER")].into(),
                    },
                    command("AFTER"),
                ]),
            ),
            (
                2,
                Block::new(vec![
                    Step::Delay { milliseconds: 100 },
                    command("MACRO"),
                    Step::Wait {
                        condition: Expression::Variable(VariableKey {
                            device_id: 100001,
                            variable_id: 1,
                        }),
                        poll_milliseconds: 50,
                        timeout_milliseconds: Some(100),
                    },
                ]),
            ),
            (3, Block::new(vec![command("INDEPENDENT")])),
            (4, Block::new(vec![command("OTHER")])),
        ]),
        ExecutionLimits::default(),
    )
    .unwrap()
}

#[test]
fn checkpoints_restore_nested_frames_waits_identity_and_frozen_virtual_time() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("scheduler.db");
    let programs = library();
    let mut scheduler = programs.clone().scheduler();
    let mut host = Host::default();
    let first_id = scheduler.start(1).unwrap();
    scheduler.advance_to(25, &mut host).unwrap();
    assert_eq!(host.commands, ["BEFORE"]);
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    drop(store);

    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let restored = store.restore(programs.clone()).unwrap();
    assert!(restored.interrupted.is_none());
    let mut scheduler = restored.scheduler;
    assert_eq!(scheduler.now_milliseconds(), 25);
    assert_eq!(scheduler.next_deadline_milliseconds(), Some(100));
    assert!(scheduler.start(3).unwrap() > first_id);
    store.advance_to(&mut scheduler, 125, &mut host).unwrap();
    assert_eq!(host.commands, ["BEFORE", "INDEPENDENT", "MACRO"]);
    drop(store);

    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let mut scheduler = store.restore(programs).unwrap().scheduler;
    assert_eq!(scheduler.now_milliseconds(), 125);
    assert_eq!(scheduler.next_deadline_milliseconds(), Some(150));
    host.ready = true;
    scheduler.wake_waiters().unwrap();
    let report = store.advance_to(&mut scheduler, 125, &mut host).unwrap();
    assert_eq!(report.outcomes[0].completion, Completion::Completed);
    assert_eq!(
        host.commands,
        ["BEFORE", "INDEPENDENT", "MACRO", "AFTER_BRANCH", "AFTER"]
    );
    assert_eq!(scheduler.active_tasks(), 0);
}

#[test]
fn interrupted_host_turn_is_quarantined_and_never_silently_replayed() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("scheduler.db");
    let programs = library();
    let mut scheduler = programs.clone().scheduler();
    let interrupted_id = scheduler.start(3).unwrap();
    scheduler.start(4).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    let mut host = Host {
        panic_after_delivery: true,
        ..Host::default()
    };
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.advance_to(&mut scheduler, 0, &mut host).unwrap();
    }));
    assert!(failure.is_err());
    assert_eq!(host.commands, ["INDEPENDENT"]);
    drop(store);

    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let recovery = store.restore(programs.clone()).unwrap();
    let outcome = recovery.interrupted.unwrap();
    assert_eq!(outcome.task_id, interrupted_id);
    assert_eq!(
        outcome.completion,
        Completion::Failed(ExecutionError::Interrupted)
    );
    let mut scheduler = recovery.scheduler;
    assert_eq!(scheduler.active_tasks(), 1);
    host.panic_after_delivery = false;
    store.advance_to(&mut scheduler, 500, &mut host).unwrap();
    assert_eq!(host.commands, ["INDEPENDENT", "OTHER"]);
    drop(store);
    // Quarantine itself was committed before releasing the scheduler.
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let recovery = store.restore(programs).unwrap();
    assert!(recovery.interrupted.is_none());
    assert_eq!(recovery.scheduler.active_tasks(), 0);
}

#[test]
fn stale_writers_fail_before_host_delivery_and_library_drift_is_rejected() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("scheduler.db");
    let programs = library();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(3).unwrap();
    let mut first = CheckpointStore::create(&path).unwrap();
    first.save(&scheduler).unwrap();
    let mut stale = CheckpointStore::open_existing(&path).unwrap();
    first.save(&scheduler).unwrap();
    let mut host = Host::default();
    assert!(matches!(
        stale.advance_to(&mut scheduler, 0, &mut host),
        Err(CheckpointError::Conflict)
    ));
    assert!(host.commands.is_empty());
    let mut other = CheckpointStore::open_existing(&path).unwrap();
    let changed = ProgramLibrary::new(
        BTreeMap::from([(3, vec![command("CHANGED")].into())]),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        other.restore(changed.clone()),
        Err(CheckpointError::LibraryMismatch)
    ));
    assert!(matches!(
        other.save(&changed.scheduler()),
        Err(CheckpointError::LibraryMismatch)
    ));
}

#[test]
fn corruption_truncation_and_forged_counts_fail_without_recovery_effects() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("scheduler.db");
    let programs = library();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(1).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    drop(store);
    let connection = Connection::open(&path).unwrap();
    let original: Vec<u8> = connection
        .query_row("SELECT payload FROM scheduler_checkpoint", [], |row| {
            row.get(0)
        })
        .unwrap();
    let mut tampered = original.clone();
    tampered[0] ^= 1;
    connection
        .execute(
            "UPDATE scheduler_checkpoint SET payload=?1",
            params![tampered],
        )
        .unwrap();
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    assert!(matches!(
        store.restore(programs.clone()),
        Err(CheckpointError::Invalid("payload checksum mismatch"))
    ));
    drop(store);
    for payload in [
        original[..original.len() - 1].to_vec(),
        {
            let mut forged = original.clone();
            // Header: magic, optional in-flight tag, clock, next task, next
            // queue turn, then task count. Force an impossible count.
            forged[41..49].copy_from_slice(&u64::MAX.to_le_bytes());
            forged
        },
        {
            let mut trailing = original;
            trailing.push(0);
            trailing
        },
    ] {
        let digest = Sha256::digest(&payload);
        connection
            .execute(
                "UPDATE scheduler_checkpoint SET payload=?1,digest=?2",
                params![payload, digest.as_slice()],
            )
            .unwrap();
        let mut store = CheckpointStore::open_existing(&path).unwrap();
        assert!(matches!(
            store.restore(programs.clone()),
            Err(CheckpointError::Invalid(_))
        ));
    }
}

#[test]
fn explicit_checkpoint_creation_and_schema_profile_never_replace_unknown_files() {
    let temporary = tempfile::tempdir().unwrap();
    let missing = temporary.path().join("missing.db");
    assert!(CheckpointStore::open_existing(&missing).is_err());
    assert!(!missing.exists());
    let path = temporary.path().join("scheduler.db");
    let mut store = CheckpointStore::create(&path).unwrap();
    assert!(matches!(
        store.restore(library()),
        Err(CheckpointError::Empty)
    ));
    assert!(CheckpointStore::create(&path).is_err());
    drop(store);
    let unknown = temporary.path().join("unknown.db");
    let connection = Connection::open(&unknown).unwrap();
    connection
        .execute_batch("CREATE TABLE private(value TEXT); INSERT INTO private VALUES('retain');")
        .unwrap();
    assert!(matches!(
        CheckpointStore::open_existing(&unknown),
        Err(CheckpointError::Invalid("unrecognized schema profile"))
    ));
    assert_eq!(
        connection
            .query_row("SELECT value FROM private", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "retain"
    );
}

#[test]
fn durable_feedback_and_source_continuation_are_committed_together() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("feedback.db");
    let programs = ProgramLibrary::new(
        BTreeMap::from([
            (1, vec![command("SOURCE")].into()),
            (2, vec![command("CHILD")].into()),
        ]),
        ExecutionLimits {
            max_steps_per_advance: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(1).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    let mut host = Host::default();
    store
        .advance_to_with_feedback(&mut scheduler, 0, &mut host, |scheduler, _| {
            scheduler.start(2)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(host.commands, ["SOURCE"]);
    drop(store);
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let mut recovery = store.restore(programs).unwrap();
    assert!(recovery.interrupted.is_none());
    assert_eq!(recovery.scheduler.active_tasks(), 2);
    let mut resumed = Host::default();
    while recovery.scheduler.active_tasks() != 0 {
        store
            .advance_to(&mut recovery.scheduler, 0, &mut resumed)
            .unwrap();
    }
    assert_eq!(resumed.commands, ["CHILD"]);
}

#[test]
fn feedback_admission_failure_retains_visible_inflight_quarantine() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("feedback.db");
    let programs = ProgramLibrary::new(
        BTreeMap::from([(1, vec![command("DELIVERED")].into())]),
        ExecutionLimits {
            max_steps_per_advance: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(1).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    let mut host = Host::default();
    let result = store.advance_to_with_feedback(&mut scheduler, 0, &mut host, |_, _| {
        Err(ExecutionError::Limit("simulated feedback admission"))
    });
    assert!(matches!(
        result,
        Err(CheckpointError::Execution(ExecutionError::Limit(_)))
    ));
    assert_eq!(host.commands, ["DELIVERED"]);
    drop(store);
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let recovery = store.restore(programs).unwrap();
    assert_eq!(
        recovery.interrupted.unwrap().completion,
        Completion::Failed(ExecutionError::Interrupted)
    );
    assert_eq!(recovery.scheduler.active_tasks(), 0);
}

#[test]
fn service_clock_hooks_do_not_backdate_delays_after_checkpoint_io() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("clock.db");
    let programs = ProgramLibrary::new(
        BTreeMap::from([(
            1,
            vec![Step::Delay { milliseconds: 100 }, command("AFTER_DELAY")].into(),
        )]),
        ExecutionLimits {
            max_steps_per_advance: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(1).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    let mut host = Host::default();
    // Model checkpoint I/O completing200ms after the requested polling instant.
    let report = store
        .advance_to_with_hooks(
            &mut scheduler,
            0,
            &mut host,
            |scheduler, _| scheduler.defer_due_work_to(200),
            |_, _| Ok(()),
        )
        .unwrap();
    assert_eq!(report.at_milliseconds, 200);
    assert_eq!(scheduler.next_deadline_milliseconds(), Some(300));
    drop(store);
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let mut recovered = store.restore(programs).unwrap().scheduler;
    store.advance_to(&mut recovered, 299, &mut host).unwrap();
    assert!(host.commands.is_empty());
    store.advance_to(&mut recovered, 300, &mut host).unwrap();
    assert_eq!(host.commands, ["AFTER_DELAY"]);
}

#[test]
fn deferred_expired_wait_checkpoint_retains_its_original_timeout() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("wait.db");
    let programs = ProgramLibrary::new(
        BTreeMap::from([(
            1,
            vec![Step::Wait {
                condition: Expression::Variable(VariableKey {
                    device_id: 1,
                    variable_id: 1,
                }),
                poll_milliseconds: 50,
                timeout_milliseconds: Some(100),
            }]
            .into(),
        )]),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut scheduler = programs.clone().scheduler();
    scheduler.start(1).unwrap();
    let mut host = Host::default();
    scheduler.advance_to(0, &mut host).unwrap();
    scheduler.defer_due_work_to(200).unwrap();
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&scheduler).unwrap();
    drop(store);
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    let mut recovered = store.restore(programs).unwrap().scheduler;
    let report = store.advance_to(&mut recovered, 200, &mut host).unwrap();
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::WaitTimeout)
    );
}
