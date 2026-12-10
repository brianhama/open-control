use c4_project::{
    VariableKey,
    execution::{
        Block, Command, Completion, ExecutionError, ExecutionHost, ExecutionLimits, Expression,
        ProgramLibrary, Scheduler, Step, TimerAction, TimerDefinition, Value,
        checkpoint::{CheckpointError, CheckpointStore},
    },
};
use std::collections::BTreeMap;

#[derive(Default)]
struct Host(Vec<String>);
impl ExecutionHost for Host {
    fn read_variable(&mut self, _: VariableKey) -> Result<Value, String> {
        Err("unused".into())
    }
    fn write_variable(&mut self, _: VariableKey, _: Value) -> Result<(), String> {
        Err("unused".into())
    }
    fn command(&mut self, command: &Command) -> Result<(), String> {
        self.0.push(command.name.clone());
        Ok(())
    }
}
fn command(name: &str) -> Step {
    Step::Command(Command {
        device_id: 1,
        name: name.into(),
        parameters: BTreeMap::new(),
    })
}
fn definition(repeating: bool) -> TimerDefinition {
    TimerDefinition {
        id: 1,
        name: "Countdown".into(),
        milliseconds: 100,
        repeating,
        on_started: vec![1],
        on_stopped: vec![2],
        on_expired: vec![3],
        on_reset: vec![4],
        on_paused: vec![5],
        on_resumed: vec![6],
    }
}
fn programs() -> BTreeMap<u64, Block> {
    [
        "started", "stopped", "expired", "reset", "paused", "resumed",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, name)| (i as u64 + 1, vec![command(name)].into()))
    .collect()
}
fn library(repeating: bool) -> ProgramLibrary {
    ProgramLibrary::with_timers(
        programs(),
        vec![definition(repeating)],
        ExecutionLimits::default(),
    )
    .unwrap()
}
fn drain(scheduler: &mut Scheduler, host: &mut Host, at: u64) {
    loop {
        let report = scheduler.advance_to(at, host).unwrap();
        assert!(
            report
                .outcomes
                .iter()
                .all(|outcome| outcome.completion == Completion::Completed),
            "{report:?}"
        );
        if !report.yielded {
            break;
        }
    }
}
fn action(scheduler: &mut Scheduler, host: &mut Host, action: TimerAction) {
    scheduler.control_timer(1, action).unwrap();
    drain(scheduler, host, scheduler.now_milliseconds());
}

#[test]
fn start_reset_stop_restart_and_one_shot_events_match_recovered_transitions() {
    let mut scheduler = library(false).scheduler();
    let mut host = Host::default();
    action(&mut scheduler, &mut host, TimerAction::Reset); // stopped reset is inert
    action(&mut scheduler, &mut host, TimerAction::Start);
    drain(&mut scheduler, &mut host, 30);
    action(&mut scheduler, &mut host, TimerAction::Start); // resets instead of resuming
    assert_eq!(
        scheduler.timer_status(1).unwrap().deadline_milliseconds,
        Some(130)
    );
    drain(&mut scheduler, &mut host, 70);
    action(&mut scheduler, &mut host, TimerAction::Reset);
    assert_eq!(
        scheduler.timer_status(1).unwrap().deadline_milliseconds,
        Some(170)
    );
    action(&mut scheduler, &mut host, TimerAction::Stop);
    action(&mut scheduler, &mut host, TimerAction::Stop);
    action(&mut scheduler, &mut host, TimerAction::Restart);
    action(&mut scheduler, &mut host, TimerAction::Restart);
    assert_eq!(
        host.0,
        [
            "started", "reset", "reset", "stopped", "started", "stopped", "reset", "started"
        ]
    );
    drain(&mut scheduler, &mut host, 169);
    assert!(scheduler.timer_status(1).unwrap().running);
    drain(&mut scheduler, &mut host, 170);
    let status = scheduler.timer_status(1).unwrap();
    assert!(status.expired && !status.running && !status.paused);
    assert_eq!(host.0.last().unwrap(), "expired");
    let count = host.0.len();
    action(&mut scheduler, &mut host, TimerAction::Reset);
    action(&mut scheduler, &mut host, TimerAction::Stop);
    action(&mut scheduler, &mut host, TimerAction::Resume);
    assert_eq!(host.0.len(), count);
    assert!(scheduler.timer_status(1).unwrap().expired);
    action(&mut scheduler, &mut host, TimerAction::Start);
    assert!(!scheduler.timer_status(1).unwrap().expired);
}

#[test]
fn pause_resume_reset_and_start_distinguish_saved_remaining_time() {
    let mut scheduler = library(false).scheduler();
    let mut host = Host::default();
    action(&mut scheduler, &mut host, TimerAction::Start);
    drain(&mut scheduler, &mut host, 30);
    action(&mut scheduler, &mut host, TimerAction::Pause);
    let status = scheduler.timer_status(1).unwrap();
    assert!(status.paused && !status.running);
    assert_eq!(status.remaining_milliseconds, 70);
    drain(&mut scheduler, &mut host, 200);
    action(&mut scheduler, &mut host, TimerAction::Pause);
    assert_eq!(host.0, ["started", "paused"]);
    action(&mut scheduler, &mut host, TimerAction::Resume);
    assert_eq!(
        scheduler.timer_status(1).unwrap().deadline_milliseconds,
        Some(270)
    );
    drain(&mut scheduler, &mut host, 220);
    action(&mut scheduler, &mut host, TimerAction::Pause);
    action(&mut scheduler, &mut host, TimerAction::Reset);
    let status = scheduler.timer_status(1).unwrap();
    assert!(status.paused && !status.running);
    assert_eq!(status.remaining_milliseconds, 100);
    action(&mut scheduler, &mut host, TimerAction::Start);
    assert_eq!(
        host.0,
        [
            "started", "paused", "resumed", "paused", "reset", "reset", "started"
        ]
    );
    assert_eq!(
        scheduler.timer_status(1).unwrap().deadline_milliseconds,
        Some(320)
    );
    action(&mut scheduler, &mut host, TimerAction::Pause);
    action(&mut scheduler, &mut host, TimerAction::Restart);
    assert_eq!(&host.0[host.0.len() - 3..], ["stopped", "reset", "started"]);
}

#[test]
fn repeating_timer_coalesces_overdue_service_work_and_can_cancel_itself() {
    let mut definitions = definition(true);
    definitions.on_expired = vec![7];
    let mut programs = programs();
    programs.insert(
        7,
        vec![
            command("expiration"),
            Step::Timer {
                timer_id: 1,
                action: TimerAction::Stop,
            },
        ]
        .into(),
    );
    let mut scheduler =
        ProgramLibrary::with_timers(programs, vec![definitions], ExecutionLimits::default())
            .unwrap()
            .scheduler();
    let mut host = Host::default();
    action(&mut scheduler, &mut host, TimerAction::Start);
    scheduler.defer_due_work_to(350).unwrap();
    drain(&mut scheduler, &mut host, 350);
    assert_eq!(host.0, ["started", "expiration", "reset", "stopped"]);
    assert!(!scheduler.timer_status(1).unwrap().running);
    assert!(!scheduler.timer_status(1).unwrap().expired);
    drain(&mut scheduler, &mut host, 1000);
    assert_eq!(host.0.len(), 4);
}

#[test]
fn repeat_virtual_clock_has_full_intervals_and_service_clock_avoids_catchup_bursts() {
    let mut scheduler = library(true).scheduler();
    let mut host = Host::default();
    action(&mut scheduler, &mut host, TimerAction::Start);
    drain(&mut scheduler, &mut host, 250);
    assert_eq!(host.0, ["started", "expired", "reset", "expired", "reset"]);
    scheduler.defer_due_work_to(900).unwrap();
    drain(&mut scheduler, &mut host, 900);
    assert_eq!(host.0.len(), 7);
    assert_eq!(
        scheduler.timer_status(1).unwrap().deadline_milliseconds,
        Some(1000)
    );
    assert!(!scheduler.timer_status(1).unwrap().expired);
}

#[test]
fn operations_and_timer_predicates_work_in_programs_and_wake_waiters() {
    let mut programs = programs();
    programs.insert(
        7,
        vec![
            Step::Timer {
                timer_id: 1,
                action: TimerAction::Start,
            },
            Step::Branch {
                condition: Expression::TimerRunning(1),
                when_true: vec![command("running")].into(),
                when_false: Block::default(),
            },
            Step::Wait {
                condition: Expression::TimerExpired(1),
                poll_milliseconds: 500,
                timeout_milliseconds: Some(600),
            },
            command("woken"),
        ]
        .into(),
    );
    let mut scheduler = ProgramLibrary::with_timers(
        programs,
        vec![definition(false)],
        ExecutionLimits::default(),
    )
    .unwrap()
    .scheduler();
    let mut host = Host::default();
    scheduler.start(7).unwrap();
    drain(&mut scheduler, &mut host, 99);
    assert_eq!(host.0, ["started", "running"]);
    drain(&mut scheduler, &mut host, 100);
    assert_eq!(host.0, ["started", "running", "expired", "woken"]);
    assert_eq!(scheduler.active_tasks(), 0);
}

#[test]
fn failed_capacity_and_overflow_transitions_preserve_existing_timer() {
    let mut definition = definition(false);
    definition.on_started.clear();
    definition.on_reset.clear();
    let mut scheduler = ProgramLibrary::with_timers(
        programs(),
        vec![definition],
        ExecutionLimits {
            max_tasks: 1,
            ..ExecutionLimits::default()
        },
    )
    .unwrap()
    .scheduler();
    scheduler.control_timer(1, TimerAction::Start).unwrap();
    let before = scheduler.timer_status(1).unwrap();
    assert!(matches!(
        scheduler.control_timer(1, TimerAction::Restart),
        Err(ExecutionError::Limit(_))
    ));
    assert_eq!(scheduler.timer_status(1).unwrap(), before);
    scheduler.defer_due_work_to(u64::MAX - 10).unwrap();
    assert_eq!(
        scheduler.control_timer(1, TimerAction::Reset),
        Err(ExecutionError::DeadlineOverflow)
    );
    assert!(scheduler.timer_status(1).unwrap().running);
    let report = scheduler
        .advance_to(u64::MAX - 10, &mut Host::default())
        .unwrap();
    assert!(
        report
            .outcomes
            .iter()
            .all(|outcome| outcome.completion == Completion::Completed)
    );
}

#[test]
fn checkpoints_restore_running_paused_expired_timers_and_reject_definition_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timer.sqlite");
    let library = library(false);
    let mut scheduler = library.clone().scheduler();
    let mut checkpoint = CheckpointStore::create(&path).unwrap();
    let mut host = Host::default();
    scheduler.control_timer(1, TimerAction::Start).unwrap();
    checkpoint
        .advance_to(&mut scheduler, 25, &mut host)
        .unwrap();
    scheduler = checkpoint.restore(library.clone()).unwrap().scheduler;
    assert_eq!(
        scheduler.timer_status(1).unwrap().remaining_milliseconds,
        75
    );
    scheduler.control_timer(1, TimerAction::Pause).unwrap();
    checkpoint
        .advance_to(&mut scheduler, 500, &mut host)
        .unwrap();
    scheduler = checkpoint.restore(library.clone()).unwrap().scheduler;
    assert!(scheduler.timer_status(1).unwrap().paused);
    assert_eq!(
        scheduler.timer_status(1).unwrap().remaining_milliseconds,
        75
    );
    scheduler.control_timer(1, TimerAction::Resume).unwrap();
    checkpoint
        .advance_to(&mut scheduler, 574, &mut host)
        .unwrap();
    assert!(scheduler.timer_status(1).unwrap().running);
    checkpoint
        .advance_to(&mut scheduler, 575, &mut host)
        .unwrap();
    scheduler = checkpoint.restore(library).unwrap().scheduler;
    assert!(scheduler.timer_status(1).unwrap().expired);
    assert_eq!(host.0, ["started", "paused", "resumed", "expired"]);
    let mut changed = definition(false);
    changed.milliseconds += 1;
    let changed =
        ProgramLibrary::with_timers(programs(), vec![changed], ExecutionLimits::default()).unwrap();
    assert!(matches!(
        checkpoint.restore(changed),
        Err(CheckpointError::LibraryMismatch)
    ));
}

#[test]
fn admission_validates_all_timer_references_and_definitions_before_execution() {
    for action in [
        Step::Timer {
            timer_id: 2,
            action: TimerAction::Start,
        },
        Step::Branch {
            condition: Expression::TimerPaused(2),
            when_true: Block::default(),
            when_false: Block::default(),
        },
    ] {
        let mut p = programs();
        p.insert(
            7,
            vec![command("must not run"), Step::Disabled(vec![action].into())].into(),
        );
        assert!(matches!(
            ProgramLibrary::with_timers(p, vec![definition(false)], ExecutionLimits::default()),
            Err(ExecutionError::MissingTimer(2))
        ));
    }
    for field in ["id", "duration", "event", "name", "duplicate"] {
        let mut d = definition(false);
        match field {
            "id" => d.id = 0,
            "duration" => d.milliseconds = 0,
            "event" => d.on_expired = vec![999],
            "name" => d.name.clear(),
            _ => d.on_reset = vec![4, 4],
        }
        assert!(
            ProgramLibrary::with_timers(programs(), vec![d], ExecutionLimits::default()).is_err()
        );
    }
}

#[test]
fn final_program_operation_reserves_its_continuation_and_expiration_overload_fails_cleanly() {
    let mut d = definition(true);
    d.on_started.clear();
    let mut p = programs();
    p.insert(
        7,
        vec![Step::Timer {
            timer_id: 1,
            action: TimerAction::Start,
        }]
        .into(),
    );
    let library = ProgramLibrary::with_timers(
        p,
        vec![d],
        ExecutionLimits {
            max_tasks: 1,
            ..ExecutionLimits::default()
        },
    )
    .unwrap();
    let mut scheduler = library.scheduler();
    scheduler.start(7).unwrap();
    let report = scheduler.advance_to(0, &mut Host::default()).unwrap();
    assert!(matches!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::Limit(_))
    ));
    assert!(!scheduler.timer_status(1).unwrap().running);
    scheduler.control_timer(1, TimerAction::Start).unwrap();
    let report = scheduler.advance_to(100, &mut Host::default()).unwrap();
    assert!(matches!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::Limit(_))
    ));
    let status = scheduler.timer_status(1).unwrap();
    assert!(!status.running && !status.paused && !status.expired);
    assert_eq!(scheduler.active_tasks(), 0);
}

#[test]
fn recovery_quarantines_an_interrupted_expiration_without_replaying_its_event() {
    let dir = tempfile::tempdir().unwrap();
    let library = library(true);
    let mut scheduler = library.clone().scheduler();
    let mut store = CheckpointStore::create(dir.path().join("checkpoint.sqlite")).unwrap();
    let mut host = Host::default();
    action(&mut scheduler, &mut host, TimerAction::Start);
    store.save(&scheduler).unwrap();
    let result = store.advance_to_with_hooks(
        &mut scheduler,
        100,
        &mut host,
        |_, _| {
            Err(ExecutionError::Host(
                "simulated interruption after marker".into(),
            ))
        },
        |_, _| Ok(()),
    );
    assert!(result.is_err());
    let recovery = store.restore(library).unwrap();
    assert_eq!(
        recovery.interrupted.unwrap().completion,
        Completion::Failed(ExecutionError::Interrupted)
    );
    let mut scheduler = recovery.scheduler;
    drain(&mut scheduler, &mut host, 1000);
    assert_eq!(host.0, ["started"]);
    assert!(!scheduler.timer_status(1).unwrap().running);
    assert_eq!(scheduler.active_tasks(), 0);
}

#[test]
fn checkpoint_rejects_impossible_repeating_expired_state_even_with_valid_checksum() {
    use rusqlite::{Connection, params};
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkpoint.sqlite");
    let library = library(true);
    let mut store = CheckpointStore::create(&path).unwrap();
    store.save(&library.clone().scheduler()).unwrap();
    drop(store);
    let connection = Connection::open(&path).unwrap();
    let mut payload: Vec<u8> = connection
        .query_row("SELECT payload FROM scheduler_checkpoint", [], |row| {
            row.get(0)
        })
        .unwrap();
    *payload.last_mut().unwrap() = 1; // final timer state's expired flag
    let digest = Sha256::digest(&payload);
    connection
        .execute(
            "UPDATE scheduler_checkpoint SET payload=?1,digest=?2",
            params![payload, digest.as_slice()],
        )
        .unwrap();
    let mut store = CheckpointStore::open_existing(&path).unwrap();
    assert!(matches!(
        store.restore(library),
        Err(CheckpointError::Invalid("invalid timer state"))
    ));
}
