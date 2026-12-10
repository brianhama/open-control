use c4_project::VariableKey;
use c4_project::execution::{
    Block, Command, Completion, ExecutionError, ExecutionHost, ExecutionLimits, Expression,
    ProgramLibrary, Scheduler, Step, Value,
};
use std::collections::BTreeMap;

mod common;

const KEY: VariableKey = VariableKey {
    device_id: 100001,
    variable_id: 1,
};

#[derive(Default)]
struct Host {
    variables: BTreeMap<VariableKey, Value>,
    commands: Vec<String>,
    reads: Vec<VariableKey>,
}

impl ExecutionHost for Host {
    fn read_variable(&mut self, key: VariableKey) -> Result<Value, String> {
        self.reads.push(key);
        self.variables
            .get(&key)
            .cloned()
            .ok_or_else(|| "missing variable".into())
    }

    fn write_variable(&mut self, key: VariableKey, value: Value) -> Result<(), String> {
        self.variables.insert(key, value);
        Ok(())
    }

    fn command(&mut self, command: &Command) -> Result<(), String> {
        if command.name == "FAIL" {
            return Err("simulated delivery error".into());
        }
        self.commands.push(command.name.clone());
        Ok(())
    }
}

fn command(name: &str) -> Step {
    Step::Command(Command {
        device_id: 123,
        name: name.into(),
        parameters: BTreeMap::new(),
    })
}

fn constant(value: bool) -> Expression {
    Expression::Constant(Value::Boolean(value))
}

fn scheduler(programs: Vec<(u64, Vec<Step>)>) -> Scheduler {
    library(programs, ExecutionLimits::default())
        .unwrap()
        .scheduler()
}

fn library(
    programs: Vec<(u64, Vec<Step>)>,
    limits: ExecutionLimits,
) -> Result<ProgramLibrary, ExecutionError> {
    ProgramLibrary::new(
        programs
            .into_iter()
            .map(|(id, steps)| (id, Block::new(steps)))
            .collect(),
        limits,
    )
}

#[test]
fn variables_branches_and_short_circuit_are_typed_and_left_to_right() {
    let absent = VariableKey {
        variable_id: 999,
        ..KEY
    };
    let mut runtime = scheduler(vec![(
        1,
        vec![
            Step::Assign {
                key: KEY,
                value: Expression::Constant(Value::Integer(42)),
            },
            Step::Branch {
                condition: Expression::All(vec![
                    Expression::Equal(
                        Box::new(Expression::Variable(KEY)),
                        Box::new(Expression::Constant(Value::Integer(42))),
                    ),
                    Expression::Any(vec![constant(true), Expression::Variable(absent)]),
                    Expression::Not(Box::new(Expression::All(vec![
                        constant(false),
                        Expression::Variable(absent),
                    ]))),
                ]),
                when_true: vec![command("TRUE")].into(),
                when_false: vec![command("FALSE")].into(),
            },
        ],
    )]);
    let mut host = Host::default();
    runtime.start(1).unwrap();
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(host.commands, ["TRUE"]);
    assert_eq!(host.reads, [KEY]);
    assert_eq!(report.outcomes[0].completion, Completion::Completed);
    assert_eq!(runtime.active_tasks(), 0);
}

#[test]
fn delayed_macros_resume_in_order_and_tasks_at_equal_time_are_fair() {
    let mut runtime = scheduler(vec![
        (
            1,
            vec![command("A1"), Step::Call { program_id: 3 }, command("A2")],
        ),
        (2, vec![command("B1"), command("B2")]),
        (
            3,
            vec![
                Step::Delay { milliseconds: 50 },
                command("MACRO"),
                Step::Disabled(vec![command("DISABLED")].into()),
            ],
        ),
    ]);
    let mut host = Host::default();
    runtime.start(1).unwrap();
    runtime.start(2).unwrap();
    let early = runtime.advance_to(49, &mut host).unwrap();
    assert_eq!(host.commands, ["A1", "B1", "B2"]);
    assert_eq!(early.outcomes.len(), 1);
    assert_eq!(early.outcomes[0].program_id, 2);
    assert_eq!(runtime.next_deadline_milliseconds(), Some(50));
    let late = runtime.advance_to(50, &mut host).unwrap();
    assert_eq!(host.commands, ["A1", "B1", "B2", "MACRO", "A2"]);
    assert_eq!(late.outcomes[0].completion, Completion::Completed);
    assert_eq!(late.outcomes[0].at_milliseconds, 50);
}

#[test]
fn feedback_wakes_waits_and_does_not_accelerate_delays() {
    let mut runtime = scheduler(vec![
        (
            1,
            vec![
                Step::Wait {
                    condition: Expression::Variable(KEY),
                    poll_milliseconds: 100,
                    timeout_milliseconds: Some(200),
                },
                command("AFTER_WAIT"),
            ],
        ),
        (
            2,
            vec![Step::Delay { milliseconds: 200 }, command("AFTER_DELAY")],
        ),
    ]);
    let mut host = Host::default();
    host.variables.insert(KEY, Value::Boolean(false));
    runtime.start(1).unwrap();
    runtime.start(2).unwrap();
    runtime.advance_to(25, &mut host).unwrap();
    host.variables.insert(KEY, Value::Boolean(true));
    assert_eq!(runtime.wake_waiters().unwrap(), 1);
    runtime.advance_to(25, &mut host).unwrap();
    assert_eq!(host.commands, ["AFTER_WAIT"]);
    assert_eq!(runtime.next_deadline_milliseconds(), Some(200));
    runtime.advance_to(200, &mut host).unwrap();
    assert_eq!(host.commands, ["AFTER_WAIT", "AFTER_DELAY"]);
}

#[test]
fn future_trigger_and_feedback_instants_preserve_prior_work_and_wait_deadlines() {
    let mut runtime = scheduler(vec![
        (1, vec![command("FUTURE")]),
        (
            2,
            vec![
                Step::Wait {
                    condition: Expression::Variable(KEY),
                    poll_milliseconds: 200,
                    timeout_milliseconds: Some(500),
                },
                command("FEEDBACK"),
            ],
        ),
        (3, vec![Step::Delay { milliseconds: 400 }, command("DELAY")]),
    ]);
    let mut host = Host::default();
    host.variables.insert(KEY, Value::Boolean(false));
    runtime.start_at(1, 50).unwrap();
    runtime.start(2).unwrap();
    runtime.start(3).unwrap();
    runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(runtime.wake_waiters_at(100).unwrap(), 1);
    assert_eq!(runtime.next_deadline_milliseconds(), Some(50));
    runtime.advance_to(49, &mut host).unwrap();
    assert!(host.commands.is_empty());
    runtime.advance_to(50, &mut host).unwrap();
    assert_eq!(host.commands, ["FUTURE"]);
    assert_eq!(runtime.start_at(1, 49), Err(ExecutionError::ClockReversed));
    assert_eq!(
        runtime.wake_waiters_at(49),
        Err(ExecutionError::ClockReversed)
    );
    // Feedback at a later instant must not postpone the already scheduled100.
    assert_eq!(runtime.wake_waiters_at(150).unwrap(), 0);
    host.variables.insert(KEY, Value::Boolean(true));
    runtime.advance_to(99, &mut host).unwrap();
    assert_eq!(host.commands, ["FUTURE"]);
    runtime.advance_to(100, &mut host).unwrap();
    assert_eq!(host.commands, ["FUTURE", "FEEDBACK"]);
    assert_eq!(runtime.next_deadline_milliseconds(), Some(400));
    runtime.advance_to(400, &mut host).unwrap();
    assert_eq!(host.commands, ["FUTURE", "FEEDBACK", "DELAY"]);
}

#[test]
fn real_time_deferral_keeps_due_order_and_starts_delays_at_execution_time() {
    let mut runtime = scheduler(vec![
        (
            1,
            vec![Step::Delay { milliseconds: 100 }, command("AFTER_DELAY")],
        ),
        (2, vec![command("EARLIER")]),
        (3, vec![command("LATER")]),
    ]);
    runtime.start(1).unwrap();
    runtime.start_at(2, 50).unwrap();
    runtime.start_at(3, 100).unwrap();
    runtime.defer_due_work_to(1000).unwrap();
    let mut host = Host::default();
    runtime.advance_to(1000, &mut host).unwrap();
    assert_eq!(host.commands, ["EARLIER", "LATER"]);
    assert_eq!(runtime.next_deadline_milliseconds(), Some(1100));
    runtime.advance_to(1099, &mut host).unwrap();
    assert_eq!(host.commands, ["EARLIER", "LATER"]);
    runtime.advance_to(1100, &mut host).unwrap();
    assert_eq!(host.commands, ["EARLIER", "LATER", "AFTER_DELAY"]);
    assert_eq!(
        runtime.defer_due_work_to(1099),
        Err(ExecutionError::ClockReversed)
    );
}

#[test]
fn waits_timeout_exactly_and_check_satisfaction_before_deadline_failure() {
    let steps = vec![
        Step::Wait {
            condition: Expression::Variable(KEY),
            poll_milliseconds: 100,
            timeout_milliseconds: Some(25),
        },
        command("RESUMED"),
    ];
    let mut runtime = scheduler(vec![(1, steps.clone())]);
    let mut host = Host::default();
    host.variables.insert(KEY, Value::Boolean(false));
    runtime.start(1).unwrap();
    let report = runtime.advance_to(100, &mut host).unwrap();
    assert_eq!(report.outcomes[0].at_milliseconds, 25);
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::WaitTimeout)
    );
    assert!(host.commands.is_empty());

    let mut runtime = scheduler(vec![(1, steps)]);
    runtime.start(1).unwrap();
    runtime.advance_to(24, &mut host).unwrap();
    host.variables.insert(KEY, Value::Boolean(true));
    let report = runtime.advance_to(25, &mut host).unwrap();
    assert_eq!(report.outcomes[0].completion, Completion::Completed);
    assert_eq!(host.commands, ["RESUMED"]);
}

#[test]
fn cancellation_prevents_future_effects_and_never_reuses_identity() {
    let mut runtime = scheduler(vec![(
        1,
        vec![
            command("BEFORE"),
            Step::Delay { milliseconds: 10 },
            command("AFTER"),
        ],
    )]);
    let mut host = Host::default();
    let id = runtime.start(1).unwrap();
    runtime.advance_to(0, &mut host).unwrap();
    let canceled = runtime.cancel(id).unwrap();
    assert_eq!(canceled.completion, Completion::Canceled);
    assert!(runtime.cancel(id).is_none());
    assert_eq!(runtime.next_deadline_milliseconds(), None);
    runtime.advance_to(100, &mut host).unwrap();
    assert_eq!(host.commands, ["BEFORE"]);
    assert!(runtime.start(1).unwrap() > id);
}

#[test]
fn whole_library_admission_rejects_unknown_operations_and_call_cycles() {
    let unsupported = library(
        vec![(
            1,
            vec![
                command("WOULD_RUN"),
                Step::Branch {
                    condition: constant(false),
                    when_true: vec![Step::Unsupported {
                        description: "native type 6".into(),
                    }]
                    .into(),
                    when_false: Block::default(),
                },
            ],
        )],
        ExecutionLimits::default(),
    );
    assert!(matches!(unsupported, Err(ExecutionError::Unsupported(_))));
    assert!(matches!(
        library(
            vec![(1, vec![Step::Call { program_id: 2 }])],
            ExecutionLimits::default()
        ),
        Err(ExecutionError::MissingProgram(2))
    ));
    assert!(matches!(
        library(
            vec![
                (1, vec![Step::Call { program_id: 2 }]),
                (2, vec![Step::Call { program_id: 1 }])
            ],
            ExecutionLimits::default()
        ),
        Err(ExecutionError::CallCycle(1))
    ));
}

#[test]
fn independent_tasks_survive_host_failure_and_prior_writes_remain() {
    let mut runtime = scheduler(vec![
        (
            1,
            vec![
                Step::Assign {
                    key: KEY,
                    value: Expression::Constant(Value::Text("committed".into())),
                },
                command("FAIL"),
                command("NEVER"),
            ],
        ),
        (2, vec![command("HEALTHY")]),
    ]);
    let mut host = Host::default();
    runtime.start(1).unwrap();
    runtime.start(2).unwrap();
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(host.variables[&KEY], Value::Text("committed".into()));
    assert_eq!(host.commands, ["HEALTHY"]);
    assert_eq!(report.outcomes.len(), 2);
    assert!(report.outcomes.iter().any(|outcome| {
        outcome.completion
            == Completion::Failed(ExecutionError::Host("simulated delivery error".into()))
    }));
    assert!(
        report
            .outcomes
            .iter()
            .any(|outcome| outcome.completion == Completion::Completed)
    );
}

#[test]
fn expression_coercion_is_never_guessed_and_host_values_are_bounded() {
    let make_steps = || {
        vec![Step::Branch {
            condition: Expression::Equal(
                Box::new(Expression::Variable(KEY)),
                Box::new(Expression::Constant(Value::Integer(1))),
            ),
            when_true: vec![command("NEVER")].into(),
            when_false: Block::default(),
        }]
    };
    let mut runtime = scheduler(vec![(1, make_steps())]);
    let mut host = Host::default();
    host.variables.insert(KEY, Value::Text("1".into()));
    runtime.start(1).unwrap();
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::TypeMismatch)
    );
    let mut runtime = library(
        vec![(1, make_steps())],
        ExecutionLimits {
            max_host_value_bytes: 2,
            ..ExecutionLimits::default()
        },
    )
    .unwrap()
    .scheduler();
    host.variables.insert(KEY, Value::Bytes(vec![0; 3]));
    runtime.start(1).unwrap();
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::Limit("host variable bytes"))
    );
}

#[test]
fn cooperative_yield_preserves_time_and_pending_work() {
    let mut runtime = library(
        vec![(
            1,
            vec![
                command("ONE"),
                Step::Delay { milliseconds: 5 },
                command("TWO"),
            ],
        )],
        ExecutionLimits {
            max_steps_per_advance: 1,
            ..ExecutionLimits::default()
        },
    )
    .unwrap()
    .scheduler();
    runtime.start(1).unwrap();
    let mut host = Host::default();
    let report = runtime.advance_to(100, &mut host).unwrap();
    assert!(report.yielded);
    assert_eq!(runtime.now_milliseconds(), 0);
    assert_eq!(host.commands, ["ONE"]);
    for _ in 0..10 {
        if !runtime.advance_to(100, &mut host).unwrap().yielded {
            break;
        }
    }
    assert_eq!(runtime.now_milliseconds(), 100);
    assert_eq!(host.commands, ["ONE", "TWO"]);
    assert_eq!(runtime.active_tasks(), 0);
    assert_eq!(
        runtime.advance_to(99, &mut host),
        Err(ExecutionError::ClockReversed)
    );
}

#[test]
fn admission_active_task_and_fuel_limits_are_enforced() {
    assert!(matches!(
        library(
            vec![(1, vec![command("LARGE")])],
            ExecutionLimits {
                max_payload_bytes: 2,
                ..ExecutionLimits::default()
            }
        ),
        Err(ExecutionError::Limit("AST payload bytes"))
    ));
    assert!(matches!(
        library(
            vec![(
                1,
                vec![Step::Wait {
                    condition: constant(false),
                    poll_milliseconds: 0,
                    timeout_milliseconds: None
                }]
            )],
            ExecutionLimits::default()
        ),
        Err(ExecutionError::ZeroPollInterval)
    ));
    let mut runtime = library(
        vec![(
            1,
            vec![Step::Wait {
                condition: constant(false),
                poll_milliseconds: 1,
                timeout_milliseconds: None,
            }],
        )],
        ExecutionLimits {
            max_tasks: 1,
            max_steps_per_task: 3,
            ..ExecutionLimits::default()
        },
    )
    .unwrap()
    .scheduler();
    runtime.start(1).unwrap();
    assert_eq!(runtime.start(1), Err(ExecutionError::Limit("active tasks")));
    let report = runtime.advance_to(10, &mut Host::default()).unwrap();
    assert_eq!(report.outcomes[0].steps, 3);
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::Limit("task steps"))
    );
}

#[test]
fn deadline_overflow_fails_before_the_later_command() {
    let mut runtime = scheduler(vec![(
        1,
        vec![Step::Delay { milliseconds: 2 }, command("NEVER")],
    )]);
    let mut host = Host::default();
    runtime.advance_to(u64::MAX - 1, &mut host).unwrap();
    runtime.start(1).unwrap();
    let report = runtime.advance_to(u64::MAX, &mut host).unwrap();
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::DeadlineOverflow)
    );
    assert!(host.commands.is_empty());
}

#[test]
fn working_project_adapter_commits_before_notification_and_preserves_failures() {
    use c4_project::execution::WorkingProjectHost;
    use c4_project::{ControllerStore, Database};

    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("working.db");
    common::fixture(&path);
    let mut store = ControllerStore::open_existing(&path).unwrap();
    let mut runtime = scheduler(vec![(
        1,
        vec![
            Step::Assign {
                key: KEY,
                value: Expression::Constant(Value::Text("after".into())),
            },
            command("NEVER"),
        ],
    )]);
    runtime.start(1).unwrap();
    let mut notified = false;
    let mut host = WorkingProjectHost::new(
        &mut store,
        |_: &Command| panic!("notification failure must stop later commands"),
        |change| {
            assert_eq!(change.after.unwrap().value, "after");
            // An independent reader observes the commit during notification.
            let snapshot = Database::open_read_only(&path)
                .unwrap()
                .snapshot(c4_project::Limits::default())
                .unwrap();
            assert!(
                snapshot.tables["variables"].rows[0]
                    .contains(&c4_project::SqlValue::Text(b"after".to_vec()))
            );
            notified = true;
            Err("worker callback failed after commit".into())
        },
    );
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert!(notified);
    assert_eq!(store.variable(KEY).unwrap().unwrap().value, "after");
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::Host(
            "worker callback failed after commit".into()
        ))
    );
}

#[test]
fn completing_at_exact_task_fuel_limit_succeeds_and_wait_poll_clamps_to_deadline() {
    let mut runtime = library(
        vec![(1, vec![command("ONLY")])],
        ExecutionLimits {
            max_steps_per_task: 1,
            ..ExecutionLimits::default()
        },
    )
    .unwrap()
    .scheduler();
    let mut host = Host::default();
    runtime.start(1).unwrap();
    let report = runtime.advance_to(0, &mut host).unwrap();
    assert_eq!(report.outcomes[0].steps, 1);
    assert_eq!(report.outcomes[0].completion, Completion::Completed);

    let mut runtime = scheduler(vec![(
        1,
        vec![Step::Wait {
            condition: constant(false),
            poll_milliseconds: u64::MAX,
            timeout_milliseconds: Some(1),
        }],
    )]);
    runtime.advance_to(u64::MAX - 1, &mut host).unwrap();
    runtime.start(1).unwrap();
    let report = runtime.advance_to(u64::MAX, &mut host).unwrap();
    assert_eq!(report.outcomes[0].at_milliseconds, u64::MAX);
    assert_eq!(
        report.outcomes[0].completion,
        Completion::Failed(ExecutionError::WaitTimeout)
    );
}
