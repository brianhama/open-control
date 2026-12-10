//! Bounded execution of explicitly supplied programs on a virtual monotonic clock.
//!
//! This is an execution substrate, not a decoder for native `code_items`.
//! Native type tags, equal-position ordering, timer units and expression ranks
//! remain unverified. A caller must supply the operation order, typed values,
//! millisecond durations and host adapter deliberately. No project programming
//! runs merely because a database was inspected or loaded.
//!
//! Commands and writes are synchronous host calls; adapters must bound their
//! own I/O. Completed effects survive a later failure, delay or cancellation.
//! Tasks at a common deadline execute one operation per turn in insertion
//! order. Wait predicates use strict Boolean values and are rechecked before
//! timeout, including at the exact deadline. These are explicit local policies.

use crate::{ControllerStore, VariableChange, VariableKey, VariableMutation};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use thiserror::Error;

pub mod checkpoint;
pub mod timers;
pub use timers::{TimerAction, TimerDefinition, TimerId, TimerStatus};

pub type ProgramId = u64;
pub type TaskId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Boolean(bool),
    Integer(i64),
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expression {
    Constant(Value),
    Variable(VariableKey),
    TimerRunning(TimerId),
    TimerPaused(TimerId),
    TimerExpired(TimerId),
    Equal(Box<Expression>, Box<Expression>),
    LessThan(Box<Expression>, Box<Expression>),
    Not(Box<Expression>),
    /// Left-to-right short circuit. An empty conjunction is true.
    All(Vec<Expression>),
    /// Left-to-right short circuit. An empty disjunction is false.
    Any(Vec<Expression>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub device_id: i64,
    pub name: String,
    pub parameters: BTreeMap<String, Value>,
}

/// Blocks are shared by tasks. Starting another task does not clone its AST.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block(Arc<[Step]>);

impl Block {
    pub fn new(steps: Vec<Step>) -> Self {
        Self(steps.into())
    }

    pub fn steps(&self) -> &[Step] {
        &self.0
    }
}

impl From<Vec<Step>> for Block {
    fn from(steps: Vec<Step>) -> Self {
        Self::new(steps)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Command(Command),
    Timer {
        timer_id: TimerId,
        action: TimerAction,
    },
    Assign {
        key: VariableKey,
        value: Expression,
    },
    Branch {
        condition: Expression,
        when_true: Block,
        when_false: Block,
    },
    Delay {
        milliseconds: u64,
    },
    Wait {
        condition: Expression,
        poll_milliseconds: u64,
        timeout_milliseconds: Option<u64>,
    },
    Call {
        program_id: ProgramId,
    },
    /// Retains a deliberate disabled subtree without executing its operations.
    Disabled(Block),
    /// Lets an adapter fail admission before any earlier command takes effect.
    Unsupported {
        description: String,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct ExecutionLimits {
    pub max_programs: usize,
    pub max_nodes: usize,
    pub max_payload_bytes: usize,
    pub max_depth: usize,
    pub max_tasks: usize,
    pub max_steps_per_task: u64,
    pub max_steps_per_advance: usize,
    pub max_host_value_bytes: usize,
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            max_programs: 4096,
            max_nodes: 100_000,
            max_payload_bytes: 16 * 1024 * 1024,
            max_depth: 64,
            max_tasks: 1024,
            max_steps_per_task: 1_000_000,
            max_steps_per_advance: 10_000,
            max_host_value_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ExecutionError {
    #[error("execution limit exceeded: {0}")]
    Limit(&'static str),
    #[error("invalid execution limits")]
    InvalidLimits,
    #[error("program {0} is missing")]
    MissingProgram(ProgramId),
    #[error("timer {0} is missing")]
    MissingTimer(TimerId),
    #[error("invalid timer definition: {0}")]
    InvalidTimer(&'static str),
    #[error("program call cycle includes {0}")]
    CallCycle(ProgramId),
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    #[error("command and parameter names must be nonempty")]
    EmptyName,
    #[error("wait poll interval must be greater than zero")]
    ZeroPollInterval,
    #[error("expression type mismatch")]
    TypeMismatch,
    #[error("host operation failed: {0}")]
    Host(String),
    #[error("wait timed out")]
    WaitTimeout,
    #[error("monotonic time cannot move backwards")]
    ClockReversed,
    #[error("deadline overflow")]
    DeadlineOverflow,
    #[error("task identity space exhausted")]
    IdentityExhausted,
    #[error("task interrupted during a durable turn; its last host effect is uncertain")]
    Interrupted,
}

type Result<T> = std::result::Result<T, ExecutionError>;

/// An adapter chooses commit, authorization, routing and delivery semantics.
/// Returning success must describe a real adapter operation, not merely an
/// invented receipt for an unsupported device or native command.
pub trait ExecutionHost {
    fn read_variable(&mut self, key: VariableKey) -> std::result::Result<Value, String>;
    fn write_variable(&mut self, key: VariableKey, value: Value)
    -> std::result::Result<(), String>;
    fn command(&mut self, command: &Command) -> std::result::Result<(), String>;
}

/// Adapter for an explicitly opened working project. Reads and writes retain
/// exact lexical database text, including for unfamiliar native type tags.
/// It deliberately does not infer numeric/Boolean coercion from those tags.
/// The caller authorizes execution and supplies real command dispatch plus a
/// post-commit change handler (for worker callbacks or event publication).
pub struct WorkingProjectHost<'a, Dispatch, Notify> {
    store: &'a mut ControllerStore,
    dispatch: Dispatch,
    notify: Notify,
}

impl<'a, Dispatch, Notify> WorkingProjectHost<'a, Dispatch, Notify>
where
    Dispatch: FnMut(&Command) -> std::result::Result<(), String>,
    Notify: FnMut(VariableChange) -> std::result::Result<(), String>,
{
    pub fn new(store: &'a mut ControllerStore, dispatch: Dispatch, notify: Notify) -> Self {
        Self {
            store,
            dispatch,
            notify,
        }
    }
}

impl<Dispatch, Notify> ExecutionHost for WorkingProjectHost<'_, Dispatch, Notify>
where
    Dispatch: FnMut(&Command) -> std::result::Result<(), String>,
    Notify: FnMut(VariableChange) -> std::result::Result<(), String>,
{
    fn read_variable(&mut self, key: VariableKey) -> std::result::Result<Value, String> {
        self.store
            .variable(key)
            .map_err(|error| error.to_string())?
            .map(|variable| Value::Text(variable.value))
            .ok_or_else(|| "variable does not exist".into())
    }

    fn write_variable(
        &mut self,
        key: VariableKey,
        value: Value,
    ) -> std::result::Result<(), String> {
        let Value::Text(value) = value else {
            return Err("working-project writes require exact lexical text".into());
        };
        let changes = self
            .store
            .mutate_variables(&[VariableMutation::SetValue {
                key,
                value,
                expected: None,
            }])
            .map_err(|error| error.to_string())?;
        for change in changes {
            if change.event.is_some() {
                (self.notify)(change)?;
            }
        }
        Ok(())
    }

    fn command(&mut self, command: &Command) -> std::result::Result<(), String> {
        (self.dispatch)(command)
    }
}

/// Validates the entire library before any operation can be dispatched.
/// Unsupported operations, absent calls and recursive calls fail admission,
/// including when located after a command, in a false branch or disabled block.
#[derive(Clone, Debug)]
pub struct ProgramLibrary {
    programs: BTreeMap<ProgramId, Block>,
    timers: BTreeMap<TimerId, TimerDefinition>,
    limits: ExecutionLimits,
    identity: [u8; 32],
}

impl ProgramLibrary {
    pub fn new(programs: BTreeMap<ProgramId, Block>, limits: ExecutionLimits) -> Result<Self> {
        Self::with_timers(programs, Vec::new(), limits)
    }

    pub fn with_timers(
        programs: BTreeMap<ProgramId, Block>,
        timers: Vec<TimerDefinition>,
        limits: ExecutionLimits,
    ) -> Result<Self> {
        if limits.max_depth == 0
            || limits.max_depth > 128
            || limits.max_nodes == 0
            || limits.max_tasks == 0
            || limits.max_steps_per_task == 0
            || limits.max_steps_per_advance == 0
        {
            return Err(ExecutionError::InvalidLimits);
        }
        if programs.len() > limits.max_programs {
            return Err(ExecutionError::Limit("programs"));
        }
        let timers = timers::validate_definitions(timers, &programs, limits)?;
        let mut budget = AdmissionBudget {
            limits,
            nodes: 0,
            bytes: 0,
            timers: &timers,
        };
        for block in programs.values() {
            budget.block(block, 1, &programs)?;
        }
        // Check the call graph without expanding macro bodies. Even a small
        // acyclic graph may produce exponential work; per-task fuel bounds it.
        let mut finished = BTreeSet::new();
        for id in programs.keys() {
            validate_calls(*id, &programs, &mut BTreeSet::new(), &mut finished)?;
        }
        let mut library = Self {
            programs,
            timers,
            limits,
            identity: [0; 32],
        };
        library.identity = checkpoint::definition_fingerprint(&library);
        Ok(library)
    }

    pub fn scheduler(self) -> Scheduler {
        let timers = self
            .timers
            .keys()
            .map(|id| {
                (
                    *id,
                    timers::TimerState {
                        task_id: None,
                        remaining_ms: 0,
                        expired: false,
                    },
                )
            })
            .collect();
        Scheduler {
            library: self,
            now_ms: 0,
            next_task: 1,
            next_turn: 0,
            tasks: BTreeMap::new(),
            ready: BTreeMap::new(),
            timers,
        }
    }
}

struct AdmissionBudget<'a> {
    limits: ExecutionLimits,
    nodes: usize,
    bytes: usize,
    timers: &'a BTreeMap<TimerId, TimerDefinition>,
}

impl AdmissionBudget<'_> {
    fn node(&mut self, depth: usize) -> Result<()> {
        if depth > self.limits.max_depth {
            return Err(ExecutionError::Limit("AST depth"));
        }
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or(ExecutionError::Limit("AST nodes"))?;
        if self.nodes > self.limits.max_nodes {
            return Err(ExecutionError::Limit("AST nodes"));
        }
        Ok(())
    }

    fn bytes(&mut self, count: usize) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_add(count)
            .ok_or(ExecutionError::Limit("AST payload bytes"))?;
        if self.bytes > self.limits.max_payload_bytes {
            return Err(ExecutionError::Limit("AST payload bytes"));
        }
        Ok(())
    }

    fn value(&mut self, value: &Value) -> Result<()> {
        self.bytes(value_size(value))
    }

    fn expression(&mut self, expression: &Expression, depth: usize) -> Result<()> {
        self.node(depth)?;
        match expression {
            Expression::Constant(value) => self.value(value),
            Expression::Variable(_) => Ok(()),
            Expression::TimerRunning(id)
            | Expression::TimerPaused(id)
            | Expression::TimerExpired(id) => self.timer(*id),
            Expression::Equal(left, right) | Expression::LessThan(left, right) => {
                self.expression(left, depth + 1)?;
                self.expression(right, depth + 1)
            }
            Expression::Not(value) => self.expression(value, depth + 1),
            Expression::All(values) | Expression::Any(values) => {
                for value in values {
                    self.expression(value, depth + 1)?;
                }
                Ok(())
            }
        }
    }

    fn block(
        &mut self,
        block: &Block,
        depth: usize,
        programs: &BTreeMap<ProgramId, Block>,
    ) -> Result<()> {
        self.node(depth)?;
        for step in block.steps() {
            self.node(depth)?;
            match step {
                Step::Timer { timer_id, .. } => self.timer(*timer_id)?,
                Step::Command(command) => {
                    if command.name.is_empty() || command.parameters.keys().any(String::is_empty) {
                        return Err(ExecutionError::EmptyName);
                    }
                    self.bytes(command.name.len())?;
                    for (key, value) in &command.parameters {
                        self.node(depth + 1)?;
                        self.bytes(key.len())?;
                        self.value(value)?;
                    }
                }
                Step::Assign { value, .. } => self.expression(value, depth + 1)?,
                Step::Branch {
                    condition,
                    when_true,
                    when_false,
                } => {
                    self.expression(condition, depth + 1)?;
                    self.block(when_true, depth + 1, programs)?;
                    self.block(when_false, depth + 1, programs)?;
                }
                Step::Delay { .. } => {}
                Step::Wait {
                    condition,
                    poll_milliseconds,
                    ..
                } => {
                    if *poll_milliseconds == 0 {
                        return Err(ExecutionError::ZeroPollInterval);
                    }
                    self.expression(condition, depth + 1)?;
                }
                Step::Call { program_id } => {
                    if !programs.contains_key(program_id) {
                        return Err(ExecutionError::MissingProgram(*program_id));
                    }
                }
                Step::Disabled(block) => self.block(block, depth + 1, programs)?,
                Step::Unsupported { description } => {
                    return Err(ExecutionError::Unsupported(description.clone()));
                }
            }
        }
        Ok(())
    }

    fn timer(&self, id: TimerId) -> Result<()> {
        if self.timers.contains_key(&id) {
            Ok(())
        } else {
            Err(ExecutionError::MissingTimer(id))
        }
    }
}

fn called_programs(block: &Block, output: &mut BTreeSet<ProgramId>) {
    for step in block.steps() {
        match step {
            Step::Call { program_id } => {
                output.insert(*program_id);
            }
            Step::Branch {
                when_true,
                when_false,
                ..
            } => {
                called_programs(when_true, output);
                called_programs(when_false, output);
            }
            Step::Disabled(block) => called_programs(block, output),
            _ => {}
        }
    }
}

fn validate_calls(
    id: ProgramId,
    programs: &BTreeMap<ProgramId, Block>,
    visiting: &mut BTreeSet<ProgramId>,
    finished: &mut BTreeSet<ProgramId>,
) -> Result<()> {
    if finished.contains(&id) {
        return Ok(());
    }
    if !visiting.insert(id) {
        return Err(ExecutionError::CallCycle(id));
    }
    // The call graph itself may be deeper than any individual AST. Bound
    // this recursion before following another edge, independently of runtime.
    if visiting.len() > 128 {
        return Err(ExecutionError::Limit("program call graph depth"));
    }
    let mut children = BTreeSet::new();
    called_programs(&programs[&id], &mut children);
    for child in children {
        validate_calls(child, programs, visiting, finished)?;
    }
    visiting.remove(&id);
    finished.insert(id);
    Ok(())
}

fn value_size(value: &Value) -> usize {
    match value {
        Value::Boolean(_) => 1,
        Value::Integer(_) => 8,
        Value::Text(value) => value.len(),
        Value::Bytes(value) => value.len(),
    }
}

fn boolean(value: Value) -> Result<bool> {
    match value {
        Value::Boolean(value) => Ok(value),
        _ => Err(ExecutionError::TypeMismatch),
    }
}

fn evaluate(
    expression: &Expression,
    host: &mut impl ExecutionHost,
    max_host_value_bytes: usize,
    scheduler: &Scheduler,
) -> Result<Value> {
    Ok(match expression {
        Expression::Constant(value) => value.clone(),
        Expression::Variable(key) => {
            let value = host.read_variable(*key).map_err(ExecutionError::Host)?;
            if value_size(&value) > max_host_value_bytes {
                return Err(ExecutionError::Limit("host variable bytes"));
            }
            value
        }
        Expression::TimerRunning(id) => Value::Boolean(scheduler.timer_status(*id)?.running),
        Expression::TimerPaused(id) => Value::Boolean(scheduler.timer_status(*id)?.paused),
        Expression::TimerExpired(id) => Value::Boolean(scheduler.timer_status(*id)?.expired),
        Expression::Equal(left, right) => {
            let left = evaluate(left, host, max_host_value_bytes, scheduler)?;
            let right = evaluate(right, host, max_host_value_bytes, scheduler)?;
            if std::mem::discriminant(&left) != std::mem::discriminant(&right) {
                return Err(ExecutionError::TypeMismatch);
            }
            Value::Boolean(left == right)
        }
        Expression::LessThan(left, right) => {
            let Value::Integer(left) = evaluate(left, host, max_host_value_bytes, scheduler)?
            else {
                return Err(ExecutionError::TypeMismatch);
            };
            let Value::Integer(right) = evaluate(right, host, max_host_value_bytes, scheduler)?
            else {
                return Err(ExecutionError::TypeMismatch);
            };
            Value::Boolean(left < right)
        }
        Expression::Not(value) => Value::Boolean(!boolean(evaluate(
            value,
            host,
            max_host_value_bytes,
            scheduler,
        )?)?),
        Expression::All(values) => {
            let mut result = true;
            for value in values {
                if !boolean(evaluate(value, host, max_host_value_bytes, scheduler)?)? {
                    result = false;
                    break;
                }
            }
            Value::Boolean(result)
        }
        Expression::Any(values) => {
            let mut result = false;
            for value in values {
                if boolean(evaluate(value, host, max_host_value_bytes, scheduler)?)? {
                    result = true;
                    break;
                }
            }
            Value::Boolean(result)
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    Completed,
    Canceled,
    Failed(ExecutionError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskOutcome {
    pub task_id: TaskId,
    pub program_id: ProgramId,
    pub at_milliseconds: u64,
    pub steps: u64,
    pub completion: Completion,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdvanceReport {
    pub steps: usize,
    pub at_milliseconds: u64,
    pub outcomes: Vec<TaskOutcome>,
    /// Caller should advance again to the same target before advancing external
    /// simulated state. No queued task is discarded on a cooperative yield.
    pub yielded: bool,
}

struct Frame {
    block: Block,
    address: BlockAddress,
    next: usize,
}

#[derive(Clone)]
struct BlockAddress {
    program_id: ProgramId,
    /// Index of a Branch step and whether its true branch was selected.
    branches: Vec<(usize, bool)>,
}

struct Waiting {
    block: Block,
    address: BlockAddress,
    step_index: usize,
    poll_ms: u64,
    deadline: Option<u64>,
}

struct Task {
    program_id: ProgramId,
    stack: Vec<Frame>,
    waiting: Option<Waiting>,
    steps: u64,
    queue_key: (u64, u128),
    /// A scheduler-owned expiration turn, never an executable native program.
    timer_id: Option<TimerId>,
}

/// No background thread, wall clock, network connection or database is opened.
/// Callers drive both host feedback and time explicitly.
pub struct Scheduler {
    library: ProgramLibrary,
    now_ms: u64,
    next_task: TaskId,
    next_turn: u128,
    tasks: BTreeMap<TaskId, Task>,
    ready: BTreeMap<(u64, u128), TaskId>,
    timers: BTreeMap<TimerId, timers::TimerState>,
}

impl Scheduler {
    pub fn now_milliseconds(&self) -> u64 {
        self.now_ms
    }

    pub fn active_tasks(&self) -> usize {
        self.tasks.len()
    }

    pub fn next_deadline_milliseconds(&self) -> Option<u64> {
        self.ready.first_key_value().map(|(key, _)| key.0)
    }

    /// Optional real-time host policy: coalesce overdue ready work at the
    /// caller's present instant, retaining its prior due/turn order. Future
    /// deadlines remain intact. Unlike advance_to, this invokes no host calls.
    /// Delays executed afterward therefore begin at this instant, rather than
    /// an old due time. Expired wait deadlines stay expired for the next turn.
    pub fn defer_due_work_to(&mut self, at_ms: u64) -> Result<()> {
        if at_ms < self.now_ms {
            return Err(ExecutionError::ClockReversed);
        }
        let due: Vec<_> = self
            .ready
            .iter()
            .take_while(|(key, _)| key.0 <= at_ms)
            .map(|(key, id)| (*key, *id))
            .collect();
        self.next_turn
            .checked_add(due.len() as u128)
            .ok_or(ExecutionError::IdentityExhausted)?;
        for (previous, id) in due {
            self.ready.remove(&previous);
            let key = self.queue_key(at_ms)?;
            self.tasks
                .get_mut(&id)
                .expect("queued task exists")
                .queue_key = key;
            self.ready.insert(key, id);
        }
        self.now_ms = at_ms;
        Ok(())
    }

    fn queue_key(&mut self, at: u64) -> Result<(u64, u128)> {
        let turn = self.next_turn;
        self.next_turn = turn
            .checked_add(1)
            .ok_or(ExecutionError::IdentityExhausted)?;
        Ok((at, turn))
    }

    pub fn start(&mut self, program_id: ProgramId) -> Result<TaskId> {
        self.start_at(program_id, self.now_ms)
    }

    /// Admit an external trigger at a caller-supplied monotonic instant without
    /// moving earlier queued work or pretending it has already executed.
    pub fn start_at(&mut self, program_id: ProgramId, at_ms: u64) -> Result<TaskId> {
        if at_ms < self.now_ms {
            return Err(ExecutionError::ClockReversed);
        }
        if self.tasks.len() >= self.library.limits.max_tasks {
            return Err(ExecutionError::Limit("active tasks"));
        }
        let block = self
            .library
            .programs
            .get(&program_id)
            .ok_or(ExecutionError::MissingProgram(program_id))?
            .clone();
        let id = self.next_task;
        let next = id.checked_add(1).ok_or(ExecutionError::IdentityExhausted)?;
        let key = self.queue_key(at_ms)?;
        self.next_task = next;
        self.ready.insert(key, id);
        self.tasks.insert(
            id,
            Task {
                program_id,
                stack: vec![Frame {
                    block,
                    address: BlockAddress {
                        program_id,
                        branches: Vec::new(),
                    },
                    next: 0,
                }],
                waiting: None,
                steps: 0,
                queue_key: key,
                timer_id: None,
            },
        );
        Ok(id)
    }

    pub fn cancel(&mut self, id: TaskId) -> Option<TaskOutcome> {
        let task = self.tasks.remove(&id)?;
        self.ready.remove(&task.queue_key);
        if let Some(timer_id) = task.timer_id {
            let timer = self.timers.get_mut(&timer_id).expect("defined timer");
            timer.task_id = None;
            timer.remaining_ms = 0;
        }
        Some(task.outcome(id, self.now_ms, Completion::Canceled))
    }

    /// Recheck waits after committed host feedback, without advancing time.
    /// Delay continuations retain their existing deadlines.
    pub fn wake_waiters(&mut self) -> Result<usize> {
        self.wake_waiters_at(self.now_ms)
    }

    /// Wake future waits at the time of host feedback. Already-due work keeps
    /// its queue position; feedback cannot postpone an overdue wait.
    pub fn wake_waiters_at(&mut self, at_ms: u64) -> Result<usize> {
        if at_ms < self.now_ms {
            return Err(ExecutionError::ClockReversed);
        }
        let ids: Vec<_> = self
            .tasks
            .iter()
            .filter_map(|(id, task)| {
                (task.waiting.is_some() && task.queue_key.0 > at_ms).then_some(*id)
            })
            .collect();
        // Reserve all queue identities before changing any task.
        self.next_turn
            .checked_add(ids.len() as u128)
            .ok_or(ExecutionError::IdentityExhausted)?;
        for id in &ids {
            let key = self.queue_key(at_ms)?;
            let task = self.tasks.get_mut(id).expect("existing waiting task");
            self.ready.remove(&task.queue_key);
            task.queue_key = key;
            self.ready.insert(key, *id);
        }
        Ok(ids.len())
    }

    /// Process due operations in chronological order up to `target_ms`.
    /// A host error terminates its task while independent tasks continue.
    pub fn advance_to(
        &mut self,
        target_ms: u64,
        host: &mut impl ExecutionHost,
    ) -> Result<AdvanceReport> {
        if target_ms < self.now_ms {
            return Err(ExecutionError::ClockReversed);
        }
        let mut report = AdvanceReport::default();
        while let Some((&key, &id)) = self.ready.first_key_value() {
            if key.0 > target_ms {
                break;
            }
            if report.steps >= self.library.limits.max_steps_per_advance {
                report.yielded = true;
                break;
            }
            self.ready.remove(&key);
            self.now_ms = key.0;
            let mut task = self.tasks.remove(&id).expect("queued task exists");
            report.steps += 1;
            let result = task.turn(self, host);
            match result {
                Ok(Some(due_ms)) => match self.queue_key(due_ms) {
                    Ok(key) => {
                        task.queue_key = key;
                        self.tasks.insert(id, task);
                        self.ready.insert(key, id);
                    }
                    Err(error) => report.outcomes.push(task.outcome(
                        id,
                        self.now_ms,
                        Completion::Failed(error),
                    )),
                },
                Ok(None) => {
                    report
                        .outcomes
                        .push(task.outcome(id, self.now_ms, Completion::Completed))
                }
                Err(error) => {
                    report
                        .outcomes
                        .push(task.outcome(id, self.now_ms, Completion::Failed(error)))
                }
            }
        }
        if !report.yielded {
            self.now_ms = target_ms;
        }
        report.at_milliseconds = self.now_ms;
        Ok(report)
    }
}

impl Task {
    fn outcome(self, task_id: TaskId, at_milliseconds: u64, completion: Completion) -> TaskOutcome {
        TaskOutcome {
            task_id,
            program_id: self.program_id,
            at_milliseconds,
            steps: self.steps,
            completion,
        }
    }

    fn turn(
        &mut self,
        scheduler: &mut Scheduler,
        host: &mut impl ExecutionHost,
    ) -> Result<Option<u64>> {
        let now = scheduler.now_ms;
        if let Some(timer_id) = self.timer_id {
            scheduler.expire_timer(timer_id)?;
            return Ok(None);
        }
        while self
            .stack
            .last()
            .is_some_and(|frame| frame.next == frame.block.steps().len())
        {
            self.stack.pop();
        }
        if self.stack.is_empty() && self.waiting.is_none() {
            return Ok(None);
        }
        if self.steps >= scheduler.library.limits.max_steps_per_task {
            return Err(ExecutionError::Limit("task steps"));
        }
        self.steps += 1;
        let maximum = scheduler.library.limits.max_host_value_bytes;
        if let Some(waiting) = self.waiting.take() {
            return self
                .check_wait(waiting, now, host, maximum, scheduler)
                .map(Some);
        }
        let Some(frame) = self.stack.last_mut() else {
            return Ok(None);
        };
        let block = frame.block.clone();
        let address = frame.address.clone();
        let step_index = frame.next;
        let step = &block.steps()[step_index];
        frame.next += 1;
        match step {
            Step::Timer { timer_id, action } => {
                scheduler.control_timer_reserved(*timer_id, *action, 1)?
            }
            Step::Command(command) => host.command(command).map_err(ExecutionError::Host)?,
            Step::Assign { key, value } => {
                let value = evaluate(value, host, maximum, scheduler)?;
                host.write_variable(*key, value)
                    .map_err(ExecutionError::Host)?;
            }
            Step::Branch {
                condition,
                when_true,
                when_false,
            } => {
                let result = boolean(evaluate(condition, host, maximum, scheduler)?)?;
                let block = if result { when_true } else { when_false }.clone();
                let mut address = address;
                address.branches.push((step_index, result));
                self.push(block, address, scheduler.library.limits.max_depth)?;
            }
            Step::Delay { milliseconds } => {
                return now
                    .checked_add(*milliseconds)
                    .ok_or(ExecutionError::DeadlineOverflow)
                    .map(Some);
            }
            Step::Wait {
                poll_milliseconds,
                timeout_milliseconds,
                ..
            } => {
                let deadline = timeout_milliseconds
                    .map(|timeout| {
                        now.checked_add(timeout)
                            .ok_or(ExecutionError::DeadlineOverflow)
                    })
                    .transpose()?;
                let waiting = Waiting {
                    block: block.clone(),
                    address,
                    step_index,
                    poll_ms: *poll_milliseconds,
                    deadline,
                };
                return self
                    .check_wait(waiting, now, host, maximum, scheduler)
                    .map(Some);
            }
            Step::Call { program_id } => {
                let block = scheduler.library.programs[program_id].clone();
                self.push(
                    block,
                    BlockAddress {
                        program_id: *program_id,
                        branches: Vec::new(),
                    },
                    scheduler.library.limits.max_depth,
                )?;
            }
            Step::Disabled(_) => {}
            Step::Unsupported { description } => {
                return Err(ExecutionError::Unsupported(description.clone()));
            }
        }
        Ok(Some(now))
    }

    fn push(&mut self, block: Block, address: BlockAddress, max_depth: usize) -> Result<()> {
        if self.stack.len() >= max_depth {
            return Err(ExecutionError::Limit("execution stack depth"));
        }
        self.stack.push(Frame {
            block,
            address,
            next: 0,
        });
        Ok(())
    }

    fn check_wait(
        &mut self,
        waiting: Waiting,
        now: u64,
        host: &mut impl ExecutionHost,
        maximum: usize,
        scheduler: &Scheduler,
    ) -> Result<u64> {
        let Step::Wait { condition, .. } = &waiting.block.steps()[waiting.step_index] else {
            unreachable!("waiting continuations retain their immutable source step")
        };
        if boolean(evaluate(condition, host, maximum, scheduler)?)? {
            return Ok(now);
        }
        if waiting.deadline.is_some_and(|deadline| now >= deadline) {
            return Err(ExecutionError::WaitTimeout);
        }
        let next = match (now.checked_add(waiting.poll_ms), waiting.deadline) {
            (Some(next), Some(deadline)) => next.min(deadline),
            (Some(next), None) => next,
            (None, Some(deadline)) => deadline,
            (None, None) => return Err(ExecutionError::DeadlineOverflow),
        };
        self.waiting = Some(waiting);
        Ok(next)
    }
}
