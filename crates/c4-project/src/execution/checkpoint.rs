//! Transactional checkpoints for the explicit execution substrate.
//!
//! This is an OpenControl SQLite format, not native Director state. Time freezes at
//! the checkpoint; process downtime does not advance a virtual clock. The
//! durable runner records an in-flight turn before touching its host. Recovery
//! fails that task rather than replaying a potentially delivered external
//! effect. It cannot roll back a device command or provide exactly-once I/O.

use super::*;
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};
use std::path::Path;

const APPLICATION_ID: i64 = 0x43344558;
const VERSION: i64 = 1;
const MAX_CHECKPOINT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum CheckpointError {
    #[error("checkpoint database operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("checkpoint file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("checkpoint execution failed: {0}")]
    Execution(#[from] ExecutionError),
    #[error("invalid execution checkpoint: {0}")]
    Invalid(&'static str),
    #[error("checkpoint belongs to a different program library or execution limits")]
    LibraryMismatch,
    #[error("checkpoint was changed by another writer; reopen before continuing")]
    Conflict,
    #[error("checkpoint has no saved scheduler")]
    Empty,
    #[error("checkpoint payload exceeds the 64 MiB limit")]
    TooLarge,
}

type CheckpointResult<T> = std::result::Result<T, CheckpointError>;

pub struct Recovery {
    pub scheduler: Scheduler,
    /// An interrupted task is removed before the scheduler is saved.
    /// Earlier external effects remain possible; no automatic retry occurs.
    pub interrupted: Option<TaskOutcome>,
}

/// Explicitly selected SQLite file, with compare-and-set revision checks.
/// It is independent from project/state/system databases. Schema mismatches
/// fail without migrations or writes to an unfamiliar database.
pub struct CheckpointStore {
    connection: Connection,
    revision: i64,
}

impl CheckpointStore {
    pub fn create(path: impl AsRef<Path>) -> CheckpointResult<Self> {
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temporary = tempfile::NamedTempFile::new_in(parent)?;
        let connection = Connection::open(temporary.path())?;
        configure(&connection)?;
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             PRAGMA application_id=1127499096;
             PRAGMA user_version=1;
             CREATE TABLE scheduler_checkpoint(
               id INTEGER PRIMARY KEY CHECK(id=1),
               revision INTEGER NOT NULL,
               library BLOB,
               payload BLOB,
               digest BLOB
             );
             INSERT INTO scheduler_checkpoint(id,revision) VALUES(1,0);
             COMMIT;",
        )?;
        drop(connection);
        temporary.as_file().sync_all()?;
        temporary
            .persist_noclobber(path)
            .map_err(|error| error.error)?;
        if let Ok(directory) = std::fs::File::open(parent) {
            directory.sync_all()?;
        }
        Self::open_existing(path)
    }

    pub fn open_existing(path: impl AsRef<Path>) -> CheckpointResult<Self> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure(&connection)?;
        validate_schema(&connection)?;
        let revision = connection.query_row(
            "SELECT revision FROM scheduler_checkpoint WHERE id=1",
            [],
            |row| row.get(0),
        )?;
        if revision < 0 {
            return Err(CheckpointError::Invalid("negative revision"));
        }
        Ok(Self {
            connection,
            revision,
        })
    }

    /// Saves a coherent scheduler snapshot atomically. The caller must choose
    /// safe boundaries around effects when using this method alone. Use
    /// `advance_to` for write-ahead protection of host-operation turns.
    pub fn save(&mut self, scheduler: &Scheduler) -> CheckpointResult<()> {
        self.save_record(scheduler, None)
    }

    fn save_record(
        &mut self,
        scheduler: &Scheduler,
        in_flight: Option<TaskId>,
    ) -> CheckpointResult<()> {
        let payload = encode_scheduler(scheduler, in_flight)?;
        let fingerprint = fingerprint(&scheduler.library);
        let digest = Sha256::digest(&payload);
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or(CheckpointError::Invalid("revision space exhausted"))?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let previous_library: Option<Vec<u8>> = transaction.query_row(
            "SELECT library FROM scheduler_checkpoint WHERE id=1",
            [],
            |row| row.get(0),
        )?;
        if previous_library.is_some_and(|previous| previous != fingerprint) {
            return Err(CheckpointError::LibraryMismatch);
        }
        let changed = transaction.execute(
            "UPDATE scheduler_checkpoint SET revision=?1,library=?2,payload=?3,digest=?4
             WHERE id=1 AND revision=?5",
            params![
                next_revision,
                fingerprint.as_slice(),
                payload,
                digest.as_slice(),
                self.revision
            ],
        )?;
        if changed != 1 {
            return Err(CheckpointError::Conflict);
        }
        transaction.commit()?;
        self.revision = next_revision;
        Ok(())
    }

    pub fn restore(&mut self, library: ProgramLibrary) -> CheckpointResult<Recovery> {
        let transaction = self.connection.unchecked_transaction()?;
        let (revision, size, library_size, digest_size): (
            i64,
            Option<i64>,
            Option<i64>,
            Option<i64>,
        ) = transaction.query_row(
            "SELECT revision,length(payload),length(library),length(digest)
             FROM scheduler_checkpoint WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        if revision != self.revision {
            return Err(CheckpointError::Conflict);
        }
        let size = size.ok_or(CheckpointError::Empty)?;
        if size < 0 || size as u64 > MAX_CHECKPOINT_BYTES as u64 {
            return Err(CheckpointError::TooLarge);
        }
        if library_size != Some(32) || digest_size != Some(32) {
            return Err(CheckpointError::Invalid("invalid checksum sizes"));
        }
        let (library_hash, payload, digest): (Vec<u8>, Vec<u8>, Vec<u8>) = transaction.query_row(
            "SELECT library,payload,digest FROM scheduler_checkpoint WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if library_hash != fingerprint(&library) {
            return Err(CheckpointError::LibraryMismatch);
        }
        if digest.as_slice() != Sha256::digest(&payload).as_slice() {
            return Err(CheckpointError::Invalid("payload checksum mismatch"));
        }
        let (mut scheduler, in_flight) = decode_scheduler(&payload, library)?;
        transaction.commit()?;
        let interrupted = if let Some(id) = in_flight {
            let mut outcome = scheduler
                .cancel(id)
                .ok_or(CheckpointError::Invalid("in-flight task is missing"))?;
            outcome.completion = Completion::Failed(ExecutionError::Interrupted);
            // Commit quarantine before releasing a runnable scheduler.
            self.save(&scheduler)?;
            Some(outcome)
        } else {
            None
        };
        Ok(Recovery {
            scheduler,
            interrupted,
        })
    }

    /// Persist a write-ahead marker before each operation turn, run it, then
    /// atomically save its continuation. If this returns a persistence error,
    /// stop using the in-memory scheduler and recover from the store: the last
    /// host effect may have occurred. Host errors themselves are task outcomes.
    pub fn advance_to(
        &mut self,
        scheduler: &mut Scheduler,
        target_ms: u64,
        host: &mut impl ExecutionHost,
    ) -> CheckpointResult<AdvanceReport> {
        self.advance_to_with_feedback(scheduler, target_ms, host, |_, _| Ok(()))
    }

    /// Admit host feedback into this scheduler before committing each turn's
    /// continuation. A successful checkpoint contains both the source turn and
    /// its new tasks. If admission fails, the pre-turn in-flight marker remains;
    /// stop using this in-memory scheduler and recover its uncertain task.
    pub fn advance_to_with_feedback<H: ExecutionHost>(
        &mut self,
        scheduler: &mut Scheduler,
        target_ms: u64,
        host: &mut H,
        after_turn: impl FnMut(&mut Scheduler, &mut H) -> Result<()>,
    ) -> CheckpointResult<AdvanceReport> {
        self.advance_to_with_hooks(scheduler, target_ms, host, |_, _| Ok(()), after_turn)
    }

    /// Service-clock hooks run after the pre-turn marker commit and before the
    /// post-turn continuation commit. A pre-turn hook may advance/coalesce time
    /// after slow checkpoint I/O; it must retain the selected task. Hook errors
    /// leave its in-flight marker for explicit recovery/quarantine.
    pub fn advance_to_with_hooks<H: ExecutionHost>(
        &mut self,
        scheduler: &mut Scheduler,
        target_ms: u64,
        host: &mut H,
        mut before_turn: impl FnMut(&mut Scheduler, &mut H) -> Result<()>,
        mut after_turn: impl FnMut(&mut Scheduler, &mut H) -> Result<()>,
    ) -> CheckpointResult<AdvanceReport> {
        if target_ms < scheduler.now_ms {
            return Err(ExecutionError::ClockReversed.into());
        }
        let mut report = AdvanceReport::default();
        while let Some((&key, &id)) = scheduler.ready.first_key_value() {
            if key.0 > target_ms {
                break;
            }
            if report.steps >= scheduler.library.limits.max_steps_per_advance {
                report.yielded = true;
                break;
            }
            scheduler.now_ms = key.0;
            self.save_record(scheduler, Some(id))?;
            before_turn(scheduler, host)?;
            let key = scheduler
                .tasks
                .get(&id)
                .ok_or(CheckpointError::Invalid(
                    "pre-turn hook removed selected task",
                ))?
                .queue_key;
            scheduler.ready.remove(&key);
            let mut task = scheduler
                .tasks
                .remove(&id)
                .expect("validated selected task");
            report.steps += 1;
            let result = task.turn(scheduler, host);
            match result {
                Ok(Some(due_ms)) => match scheduler.queue_key(due_ms) {
                    Ok(key) => {
                        task.queue_key = key;
                        scheduler.tasks.insert(id, task);
                        scheduler.ready.insert(key, id);
                    }
                    Err(error) => report.outcomes.push(task.outcome(
                        id,
                        scheduler.now_ms,
                        Completion::Failed(error),
                    )),
                },
                Ok(None) => {
                    report
                        .outcomes
                        .push(task.outcome(id, scheduler.now_ms, Completion::Completed))
                }
                Err(error) => report.outcomes.push(task.outcome(
                    id,
                    scheduler.now_ms,
                    Completion::Failed(error),
                )),
            }
            after_turn(scheduler, host)?;
            self.save(scheduler)?;
        }
        if !report.yielded {
            // A real-time feedback hook may have advanced the logical clock
            // during a blocking host operation; never rewind that admission.
            scheduler.now_ms = target_ms.max(scheduler.now_ms);
        }
        self.save(scheduler)?;
        report.at_milliseconds = scheduler.now_ms;
        Ok(report)
    }
}

fn configure(connection: &Connection) -> CheckpointResult<()> {
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")?;
    Ok(())
}

fn validate_schema(connection: &Connection) -> CheckpointResult<()> {
    let application: i64 = connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if application != APPLICATION_ID || version != VERSION {
        return Err(CheckpointError::Invalid("unrecognized schema profile"));
    }
    let kind: String = connection.query_row(
        "SELECT type FROM pragma_table_list WHERE schema='main' AND name='scheduler_checkpoint'",
        [],
        |row| row.get(0),
    )?;
    if kind != "table" {
        return Err(CheckpointError::Invalid("invalid checkpoint table kind"));
    }
    let count: i64 =
        connection.query_row("SELECT count(*) FROM scheduler_checkpoint", [], |r| {
            r.get(0)
        })?;
    if count != 1 {
        return Err(CheckpointError::Invalid("invalid checkpoint table"));
    }
    let extra_objects: i64 = connection.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE name NOT IN ('scheduler_checkpoint') AND name NOT LIKE 'sqlite_%'",
        [],
        |row| row.get(0),
    )?;
    if extra_objects != 0 {
        return Err(CheckpointError::Invalid("unexpected schema objects"));
    }
    Ok(())
}

struct Encoder(Vec<u8>);

impl Encoder {
    fn bytes(&mut self, bytes: &[u8]) -> CheckpointResult<()> {
        if bytes.len() > MAX_CHECKPOINT_BYTES.saturating_sub(self.0.len()) {
            return Err(CheckpointError::TooLarge);
        }
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn number(&mut self, value: u64) -> CheckpointResult<()> {
        self.bytes(&value.to_le_bytes())
    }

    fn optional(&mut self, value: Option<u64>) -> CheckpointResult<()> {
        self.bytes(&[u8::from(value.is_some())])?;
        if let Some(value) = value {
            self.number(value)?;
        }
        Ok(())
    }

    fn address(&mut self, address: &BlockAddress) -> CheckpointResult<()> {
        self.number(address.program_id)?;
        self.number(address.branches.len() as u64)?;
        for (index, selected) in &address.branches {
            self.number(*index as u64)?;
            self.bytes(&[u8::from(*selected)])?;
        }
        Ok(())
    }
}

fn encode_scheduler(scheduler: &Scheduler, in_flight: Option<TaskId>) -> CheckpointResult<Vec<u8>> {
    let mut output = Encoder(Vec::new());
    output.bytes(if scheduler.library.timers.is_empty() {
        b"C4EXEC01"
    } else {
        b"C4EXEC02"
    })?;
    output.optional(in_flight)?;
    output.number(scheduler.now_ms)?;
    output.number(scheduler.next_task)?;
    output.bytes(&scheduler.next_turn.to_le_bytes())?;
    output.number(scheduler.tasks.len() as u64)?;
    for (id, task) in &scheduler.tasks {
        output.number(*id)?;
        output.number(task.program_id)?;
        if !scheduler.library.timers.is_empty() {
            output.optional(task.timer_id)?;
        }
        output.number(task.steps)?;
        output.number(task.queue_key.0)?;
        output.bytes(&task.queue_key.1.to_le_bytes())?;
        output.number(task.stack.len() as u64)?;
        for frame in &task.stack {
            output.address(&frame.address)?;
            output.number(frame.next as u64)?;
        }
        output.bytes(&[u8::from(task.waiting.is_some())])?;
        if let Some(waiting) = &task.waiting {
            output.address(&waiting.address)?;
            output.number(waiting.step_index as u64)?;
            output.number(waiting.poll_ms)?;
            output.optional(waiting.deadline)?;
        }
    }
    if !scheduler.library.timers.is_empty() {
        output.number(scheduler.timers.len() as u64)?;
        for (id, timer) in &scheduler.timers {
            output.number(*id)?;
            output.optional(timer.task_id)?;
            output.number(timer.remaining_ms)?;
            output.bytes(&[u8::from(timer.expired)])?;
        }
    }
    Ok(output.0)
}

struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    fn bytes(&mut self, count: usize) -> CheckpointResult<&'a [u8]> {
        let (result, rest) = self
            .bytes
            .split_at_checked(count)
            .ok_or(CheckpointError::Invalid("truncated payload"))?;
        self.bytes = rest;
        Ok(result)
    }

    fn number(&mut self) -> CheckpointResult<u64> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    fn wide(&mut self) -> CheckpointResult<u128> {
        Ok(u128::from_le_bytes(self.bytes(16)?.try_into().unwrap()))
    }

    fn boolean(&mut self) -> CheckpointResult<bool> {
        match self.bytes(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CheckpointError::Invalid("noncanonical Boolean")),
        }
    }

    fn optional(&mut self) -> CheckpointResult<Option<u64>> {
        if self.boolean()? {
            self.number().map(Some)
        } else {
            Ok(None)
        }
    }

    fn count(&mut self, maximum: usize) -> CheckpointResult<usize> {
        let value = self.number()?;
        if value > maximum as u64 {
            return Err(CheckpointError::Invalid("count exceeds execution limit"));
        }
        Ok(value as usize)
    }

    fn address(&mut self, library: &ProgramLibrary) -> CheckpointResult<(BlockAddress, Block)> {
        let program_id = self.number()?;
        let mut block = library
            .programs
            .get(&program_id)
            .ok_or(CheckpointError::Invalid("unknown frame program"))?
            .clone();
        let count = self.count(library.limits.max_depth)?;
        let mut branches = Vec::with_capacity(count);
        for _ in 0..count {
            let index = self.count(block.steps().len().saturating_sub(1))?;
            let selected = self.boolean()?;
            let Some(Step::Branch {
                when_true,
                when_false,
                ..
            }) = block.steps().get(index)
            else {
                return Err(CheckpointError::Invalid("frame path is not a branch"));
            };
            block = if selected { when_true } else { when_false }.clone();
            branches.push((index, selected));
        }
        Ok((
            BlockAddress {
                program_id,
                branches,
            },
            block,
        ))
    }
}

fn decode_scheduler(
    payload: &[u8],
    library: ProgramLibrary,
) -> CheckpointResult<(Scheduler, Option<TaskId>)> {
    let mut input = Decoder { bytes: payload };
    let profile = input.bytes(8)?;
    let has_timers = profile == b"C4EXEC02";
    if profile != b"C4EXEC01" && !has_timers {
        return Err(CheckpointError::Invalid("unrecognized payload profile"));
    }
    if has_timers == library.timers.is_empty() {
        return Err(CheckpointError::Invalid("timer payload profile mismatch"));
    }
    let in_flight = input.optional()?;
    let mut scheduler = library.scheduler();
    scheduler.now_ms = input.number()?;
    scheduler.next_task = input.number()?;
    scheduler.next_turn = input.wide()?;
    if scheduler.next_task == 0 {
        return Err(CheckpointError::Invalid("zero next task identity"));
    }
    let count = input.count(scheduler.library.limits.max_tasks)?;
    for _ in 0..count {
        let id = input.number()?;
        let program_id = input.number()?;
        let timer_id = if has_timers { input.optional()? } else { None };
        let steps = input.number()?;
        let queue_key = (input.number()?, input.wide()?);
        if id == 0
            || id >= scheduler.next_task
            || match timer_id {
                Some(id) => program_id != 0 || !scheduler.library.timers.contains_key(&id),
                None => !scheduler.library.programs.contains_key(&program_id),
            }
            || steps > scheduler.library.limits.max_steps_per_task
            || queue_key.0 < scheduler.now_ms
            || queue_key.1 >= scheduler.next_turn
        {
            return Err(CheckpointError::Invalid("invalid task metadata"));
        }
        let frame_count = input.count(scheduler.library.limits.max_depth)?;
        let mut stack = Vec::with_capacity(frame_count);
        for _ in 0..frame_count {
            let (address, block) = input.address(&scheduler.library)?;
            let next = input.count(block.steps().len())?;
            stack.push(Frame {
                block,
                address,
                next,
            });
        }
        let waiting = if input.boolean()? {
            let (address, block) = input.address(&scheduler.library)?;
            let step_index = input.count(block.steps().len().saturating_sub(1))?;
            let poll_ms = input.number()?;
            let deadline = input.optional()?;
            let Some(Step::Wait {
                poll_milliseconds,
                timeout_milliseconds,
                ..
            }) = block.steps().get(step_index)
            else {
                return Err(CheckpointError::Invalid("wait continuation is not a wait"));
            };
            if poll_ms != *poll_milliseconds
                || timeout_milliseconds.is_some() != deadline.is_some()
                // A real-time caller may defer an expired wait until its next
                // service turn. Retain the original deadline so that turn
                // checks satisfaction, then reports timeout without extension.
                || deadline
                    .zip(*timeout_milliseconds)
                    .is_some_and(|(deadline, timeout)| {
                        deadline > scheduler.now_ms.saturating_add(timeout)
                    })
            {
                return Err(CheckpointError::Invalid("invalid wait continuation"));
            }
            Some(Waiting {
                block,
                address,
                step_index,
                poll_ms,
                deadline,
            })
        } else {
            None
        };
        if timer_id.is_some() && (!stack.is_empty() || waiting.is_some() || steps != 0) {
            return Err(CheckpointError::Invalid("invalid timer expiration turn"));
        }
        let task = Task {
            timer_id,
            program_id,
            stack,
            waiting,
            steps,
            queue_key,
        };
        if scheduler.tasks.insert(id, task).is_some()
            || scheduler.ready.insert(queue_key, id).is_some()
        {
            return Err(CheckpointError::Invalid("duplicate task or queue identity"));
        }
    }
    if has_timers {
        let count = input.count(scheduler.library.timers.len())?;
        if count != scheduler.library.timers.len() {
            return Err(CheckpointError::Invalid("missing timer state"));
        }
        let mut seen = BTreeSet::new();
        for _ in 0..count {
            let id = input.number()?;
            let task_id = input.optional()?;
            let remaining_ms = input.number()?;
            let expired = input.boolean()?;
            let definition = scheduler
                .library
                .timers
                .get(&id)
                .ok_or(CheckpointError::Invalid("unknown timer state"))?;
            if !seen.insert(id)
                || remaining_ms > definition.milliseconds
                || (task_id.is_some() && (remaining_ms != 0 || expired))
                || (remaining_ms != 0 && expired)
                || (definition.repeating && expired)
            {
                return Err(CheckpointError::Invalid("invalid timer state"));
            }
            if let Some(task_id) = task_id {
                let task = scheduler
                    .tasks
                    .get(&task_id)
                    .ok_or(CheckpointError::Invalid("missing timer expiration"))?;
                if task.timer_id != Some(id)
                    || task.queue_key.0.saturating_sub(scheduler.now_ms) > definition.milliseconds
                {
                    return Err(CheckpointError::Invalid("invalid timer expiration"));
                }
            }
            scheduler.timers.insert(
                id,
                timers::TimerState {
                    task_id,
                    remaining_ms,
                    expired,
                },
            );
        }
        for (id, task) in &scheduler.tasks {
            if let Some(timer_id) = task.timer_id
                && scheduler.timers[&timer_id].task_id != Some(*id)
            {
                return Err(CheckpointError::Invalid("unowned timer expiration"));
            }
        }
    }
    if !input.bytes.is_empty() || in_flight.is_some_and(|id| !scheduler.tasks.contains_key(&id)) {
        return Err(CheckpointError::Invalid(
            "trailing payload or missing in-flight task",
        ));
    }
    Ok((scheduler, in_flight))
}

/// Stable canonical identity of the admitted IR and its limits. The checkpoint
/// retains references into this library rather than copying executable code.
pub fn fingerprint(library: &ProgramLibrary) -> [u8; 32] {
    library.identity
}

pub(super) fn definition_fingerprint(library: &ProgramLibrary) -> [u8; 32] {
    let mut hash = LibraryHash(Sha256::new());
    // Keep the original domain separator so existing checkpoints remain valid.
    hash.0.update(b"c4-v2-explicit-program-library-v1\0");
    let limits = library.limits;
    for value in [
        limits.max_programs as u64,
        limits.max_nodes as u64,
        limits.max_payload_bytes as u64,
        limits.max_depth as u64,
        limits.max_tasks as u64,
        limits.max_steps_per_task,
        limits.max_steps_per_advance as u64,
        limits.max_host_value_bytes as u64,
        library.programs.len() as u64,
    ] {
        hash.number(value);
    }
    for (id, block) in &library.programs {
        hash.number(*id);
        hash.block(block);
    }
    // Preserve existing fingerprints for libraries without named timers.
    if !library.timers.is_empty() {
        hash.0.update(b"named-timers-v1\0");
        hash.number(library.timers.len() as u64);
        for (id, timer) in &library.timers {
            hash.number(*id);
            hash.bytes(timer.name.as_bytes());
            hash.number(timer.milliseconds);
            hash.tag(u8::from(timer.repeating));
            for events in [
                &timer.on_started,
                &timer.on_stopped,
                &timer.on_expired,
                &timer.on_reset,
                &timer.on_paused,
                &timer.on_resumed,
            ] {
                hash.number(events.len() as u64);
                for program in events {
                    hash.number(*program);
                }
            }
        }
    }
    hash.0.finalize().into()
}

struct LibraryHash(Sha256);

impl LibraryHash {
    fn tag(&mut self, tag: u8) {
        self.0.update([tag]);
    }

    fn number(&mut self, value: u64) {
        self.0.update(value.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.0.update(bytes);
    }

    fn key(&mut self, key: VariableKey) {
        self.number(key.device_id as u64);
        self.number(key.variable_id as u64);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Boolean(value) => {
                self.tag(0);
                self.tag(u8::from(*value));
            }
            Value::Integer(value) => {
                self.tag(1);
                self.number(*value as u64);
            }
            Value::Text(value) => {
                self.tag(2);
                self.bytes(value.as_bytes());
            }
            Value::Bytes(value) => {
                self.tag(3);
                self.bytes(value);
            }
        }
    }

    fn expression(&mut self, expression: &Expression) {
        match expression {
            Expression::Constant(value) => {
                self.tag(0);
                self.value(value);
            }
            Expression::Variable(key) => {
                self.tag(1);
                self.key(*key);
            }
            Expression::TimerRunning(id)
            | Expression::TimerPaused(id)
            | Expression::TimerExpired(id) => {
                self.tag(match expression {
                    Expression::TimerRunning(_) => 7,
                    Expression::TimerPaused(_) => 8,
                    _ => 9,
                });
                self.number(*id);
            }
            Expression::Equal(left, right) | Expression::LessThan(left, right) => {
                self.tag(if matches!(expression, Expression::Equal(..)) {
                    2
                } else {
                    3
                });
                self.expression(left);
                self.expression(right);
            }
            Expression::Not(value) => {
                self.tag(4);
                self.expression(value);
            }
            Expression::All(values) | Expression::Any(values) => {
                self.tag(if matches!(expression, Expression::All(..)) {
                    5
                } else {
                    6
                });
                self.number(values.len() as u64);
                for value in values {
                    self.expression(value);
                }
            }
        }
    }

    fn block(&mut self, block: &Block) {
        self.number(block.steps().len() as u64);
        for step in block.steps() {
            match step {
                Step::Timer { timer_id, action } => {
                    self.tag(8);
                    self.number(*timer_id);
                    self.tag(match action {
                        TimerAction::Start => 0,
                        TimerAction::Stop => 1,
                        TimerAction::Restart => 2,
                        TimerAction::Reset => 3,
                        TimerAction::Pause => 4,
                        TimerAction::Resume => 5,
                    });
                }
                Step::Command(command) => {
                    self.tag(0);
                    self.number(command.device_id as u64);
                    self.bytes(command.name.as_bytes());
                    self.number(command.parameters.len() as u64);
                    for (key, value) in &command.parameters {
                        self.bytes(key.as_bytes());
                        self.value(value);
                    }
                }
                Step::Assign { key, value } => {
                    self.tag(1);
                    self.key(*key);
                    self.expression(value);
                }
                Step::Branch {
                    condition,
                    when_true,
                    when_false,
                } => {
                    self.tag(2);
                    self.expression(condition);
                    self.block(when_true);
                    self.block(when_false);
                }
                Step::Delay { milliseconds } => {
                    self.tag(3);
                    self.number(*milliseconds);
                }
                Step::Wait {
                    condition,
                    poll_milliseconds,
                    timeout_milliseconds,
                } => {
                    self.tag(4);
                    self.expression(condition);
                    self.number(*poll_milliseconds);
                    self.tag(u8::from(timeout_milliseconds.is_some()));
                    if let Some(timeout) = timeout_milliseconds {
                        self.number(*timeout);
                    }
                }
                Step::Call { program_id } => {
                    self.tag(5);
                    self.number(*program_id);
                }
                Step::Disabled(block) => {
                    self.tag(6);
                    self.block(block);
                }
                Step::Unsupported { description } => {
                    self.tag(7);
                    self.bytes(description.as_bytes());
                }
            }
        }
    }
}
