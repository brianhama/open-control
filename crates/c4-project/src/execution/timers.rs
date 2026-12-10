use super::*;

pub type TimerId = u64;
pub const MAX_TIMERS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerAction {
    Start,
    Stop,
    Restart,
    Reset,
    Pause,
    Resume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerDefinition {
    pub id: TimerId,
    pub name: String,
    pub milliseconds: u64,
    pub repeating: bool,
    pub on_started: Vec<ProgramId>,
    pub on_stopped: Vec<ProgramId>,
    pub on_expired: Vec<ProgramId>,
    pub on_reset: Vec<ProgramId>,
    pub on_paused: Vec<ProgramId>,
    pub on_resumed: Vec<ProgramId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerStatus {
    pub id: TimerId,
    pub name: String,
    pub running: bool,
    pub paused: bool,
    pub expired: bool,
    pub remaining_milliseconds: u64,
    pub deadline_milliseconds: Option<u64>,
    pub repeating: bool,
}

pub(super) struct TimerState {
    pub task_id: Option<TaskId>,
    pub remaining_ms: u64,
    pub expired: bool,
}

pub(super) fn validate_definitions(
    definitions: Vec<TimerDefinition>,
    programs: &BTreeMap<ProgramId, Block>,
    limits: ExecutionLimits,
) -> Result<BTreeMap<TimerId, TimerDefinition>> {
    if definitions.len() > MAX_TIMERS {
        return Err(ExecutionError::Limit("named timers"));
    }
    let mut timers = BTreeMap::new();
    let mut bytes = 0usize;
    for definition in definitions {
        if definition.id == 0 || timers.contains_key(&definition.id) {
            return Err(ExecutionError::InvalidTimer(
                "IDs must be nonzero and unique",
            ));
        }
        if definition.name.is_empty() || definition.name.len() > 1024 {
            return Err(ExecutionError::InvalidTimer(
                "name must contain 1..1024 bytes",
            ));
        }
        if definition.milliseconds == 0 {
            return Err(ExecutionError::InvalidTimer("duration must be positive"));
        }
        bytes = bytes
            .checked_add(definition.name.len())
            .ok_or(ExecutionError::Limit("timer definition bytes"))?;
        for events in [
            &definition.on_started,
            &definition.on_stopped,
            &definition.on_expired,
            &definition.on_reset,
            &definition.on_paused,
            &definition.on_resumed,
        ] {
            if events.len() > limits.max_tasks {
                return Err(ExecutionError::Limit("timer event programs"));
            }
            let mut seen = BTreeSet::new();
            for id in events {
                if !programs.contains_key(id) {
                    return Err(ExecutionError::MissingProgram(*id));
                }
                if !seen.insert(id) {
                    return Err(ExecutionError::InvalidTimer("duplicate event program"));
                }
            }
            bytes = bytes
                .checked_add(events.len() * 8)
                .ok_or(ExecutionError::Limit("timer definition bytes"))?;
        }
        if bytes > limits.max_payload_bytes {
            return Err(ExecutionError::Limit("timer definition bytes"));
        }
        timers.insert(definition.id, definition);
    }
    Ok(timers)
}

impl Scheduler {
    pub fn timer_status(&self, id: TimerId) -> Result<TimerStatus> {
        let definition = self
            .library
            .timers
            .get(&id)
            .ok_or(ExecutionError::MissingTimer(id))?;
        let state = &self.timers[&id];
        let deadline = state
            .task_id
            .and_then(|id| self.tasks.get(&id))
            .map(|task| task.queue_key.0);
        Ok(TimerStatus {
            id,
            name: definition.name.clone(),
            running: state.task_id.is_some(),
            paused: state.remaining_ms != 0,
            expired: state.expired,
            remaining_milliseconds: deadline
                .map_or(state.remaining_ms, |due| due.saturating_sub(self.now_ms)),
            deadline_milliseconds: deadline,
            repeating: definition.repeating,
        })
    }

    pub fn timer_statuses(&self) -> Vec<TimerStatus> {
        self.timers
            .keys()
            .map(|id| self.timer_status(*id).expect("defined timer"))
            .collect()
    }

    /// Apply an externally supplied operation at the current logical instant.
    /// The caller saves a checkpoint after successful external mutations.
    pub fn control_timer(&mut self, id: TimerId, action: TimerAction) -> Result<()> {
        self.control_timer_reserved(id, action, 0)
    }

    pub(super) fn control_timer_reserved(
        &mut self,
        id: TimerId,
        action: TimerAction,
        reserved: usize,
    ) -> Result<()> {
        let definition = self
            .library
            .timers
            .get(&id)
            .ok_or(ExecutionError::MissingTimer(id))?
            .clone();
        let status = self.timer_status(id)?;
        let running = status.running;
        let paused = status.paused;
        let mut events = Vec::new();
        let mut remaining = 0;
        let mut clear_expired = false;
        let duration = match action {
            TimerAction::Start => {
                if running || paused {
                    events.extend(&definition.on_reset);
                }
                if !running {
                    events.extend(&definition.on_started);
                }
                clear_expired = true;
                Some(definition.milliseconds)
            }
            TimerAction::Stop => {
                if !running && !paused {
                    return Ok(());
                }
                events.extend(&definition.on_stopped);
                None
            }
            TimerAction::Restart => {
                if running || paused {
                    events.extend(&definition.on_stopped);
                    events.extend(&definition.on_reset);
                }
                events.extend(&definition.on_started);
                clear_expired = true;
                Some(definition.milliseconds)
            }
            TimerAction::Reset => {
                if !running && !paused {
                    return Ok(());
                }
                events.extend(&definition.on_reset);
                if paused {
                    remaining = definition.milliseconds;
                }
                running.then_some(definition.milliseconds)
            }
            TimerAction::Pause => {
                if !running {
                    return Ok(());
                }
                // An already due timer has no remaining duration to resume.
                remaining = status.remaining_milliseconds;
                events.extend(&definition.on_paused);
                None
            }
            TimerAction::Resume => {
                if running || !paused {
                    return Ok(());
                }
                events.extend(&definition.on_resumed);
                Some(status.remaining_milliseconds)
            }
        };
        let deadline = duration
            .map(|duration| {
                self.now_ms
                    .checked_add(duration)
                    .ok_or(ExecutionError::DeadlineOverflow)
            })
            .transpose()?;
        self.reserve_timer_transition(
            events.len(),
            deadline.is_some(),
            usize::from(running),
            reserved,
        )?;
        if let Some(task_id) = self.timers[&id].task_id {
            self.cancel(task_id);
        }
        let state = self.timers.get_mut(&id).unwrap();
        state.remaining_ms = remaining;
        if clear_expired {
            state.expired = false;
        }
        if let Some(deadline) = deadline {
            self.arm_timer(id, deadline)?;
        }
        for program in events {
            self.start(program)?;
        }
        self.wake_waiters()?;
        Ok(())
    }

    fn reserve_timer_transition(
        &self,
        events: usize,
        arm: bool,
        removed: usize,
        reserved: usize,
    ) -> Result<()> {
        let added = events + usize::from(arm);
        if self.tasks.len() - removed + added + reserved > self.library.limits.max_tasks {
            return Err(ExecutionError::Limit("timer event tasks"));
        }
        self.next_task
            .checked_add(added as u64)
            .ok_or(ExecutionError::IdentityExhausted)?;
        // Reserve queue identities for event admissions, waiter wakeups and
        // the currently executing program's continuation before any mutation.
        self.next_turn
            .checked_add((added + self.tasks.len() + reserved) as u128)
            .ok_or(ExecutionError::IdentityExhausted)?;
        Ok(())
    }

    fn arm_timer(&mut self, id: TimerId, deadline: u64) -> Result<()> {
        let task_id = self.next_task;
        self.next_task = task_id
            .checked_add(1)
            .ok_or(ExecutionError::IdentityExhausted)?;
        let queue_key = self.queue_key(deadline)?;
        self.tasks.insert(
            task_id,
            Task {
                program_id: 0,
                stack: Vec::new(),
                waiting: None,
                steps: 0,
                queue_key,
                timer_id: Some(id),
            },
        );
        self.ready.insert(queue_key, task_id);
        self.timers.get_mut(&id).unwrap().task_id = Some(task_id);
        Ok(())
    }

    pub(super) fn expire_timer(&mut self, id: TimerId) -> Result<()> {
        let definition = self.library.timers[&id].clone();
        // This expiration task has already been removed. Admission failure
        // leaves a stopped timer and a failed outcome, never a dangling handle.
        let state = self.timers.get_mut(&id).unwrap();
        state.task_id = None;
        state.remaining_ms = 0;
        state.expired = !definition.repeating;
        let mut events = definition.on_expired;
        if definition.repeating {
            events.extend(definition.on_reset);
        }
        let deadline = if definition.repeating {
            Some(
                self.now_ms
                    .checked_add(definition.milliseconds)
                    .ok_or(ExecutionError::DeadlineOverflow)?,
            )
        } else {
            None
        };
        self.reserve_timer_transition(events.len(), definition.repeating, 0, 0)?;
        if let Some(deadline) = deadline {
            self.arm_timer(id, deadline)?;
        }
        for program in events {
            self.start(program)?;
        }
        self.wake_waiters()?;
        Ok(())
    }
}
