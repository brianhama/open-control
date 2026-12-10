//! Explicit OpenControl program configuration. This does not decode native code_items
//! or attach programs to inferred native event IDs. Loading validates the full
//! library and trigger references without opening a checkpoint or running code.
//! Checkpoint recovery freezes virtual time during downtime. The service runs
//! startup triggers only for a new checkpoint, or on each volatile service start.
use c4_project::{
    VariableKey,
    execution::{
        Block, Command, ExecutionLimits, Expression, ProgramLibrary, Step, TimerAction,
        TimerDefinition, Value,
    },
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;
const MAX_PROGRAMS: usize = 256;
const MAX_TRIGGERS: usize = 1024;
const MAX_TRIGGER_VALUE_BYTES: usize = 64 * 1024;
pub const SERVICE_MAX_TASKS: usize = 256;

#[derive(Debug)]
pub struct LoadedPrograms {
    pub library: ProgramLibrary,
    pub checkpoint: Option<PathBuf>,
    pub startup: Vec<u64>,
    pub variable_triggers: Vec<VariableTrigger>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableTrigger {
    pub key: VariableKey,
    pub equals: Option<String>,
    pub program_id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    schema_version: u32,
    checkpoint: Option<PathBuf>,
    programs: Vec<Program>,
    #[serde(default)]
    startup: Vec<u64>,
    #[serde(default)]
    on_variable_changed: Vec<Trigger>,
    #[serde(default)]
    timers: Vec<Timer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Timer {
    id: u64,
    name: String,
    milliseconds: u64,
    #[serde(default)]
    repeating: bool,
    #[serde(default)]
    on_started: Vec<u64>,
    #[serde(default)]
    on_stopped: Vec<u64>,
    #[serde(default)]
    on_expired: Vec<u64>,
    #[serde(default)]
    on_reset: Vec<u64>,
    #[serde(default)]
    on_paused: Vec<u64>,
    #[serde(default)]
    on_resumed: Vec<u64>,
}

impl From<Timer> for TimerDefinition {
    fn from(timer: Timer) -> Self {
        Self {
            id: timer.id,
            name: timer.name,
            milliseconds: timer.milliseconds,
            repeating: timer.repeating,
            on_started: timer.on_started,
            on_stopped: timer.on_stopped,
            on_expired: timer.on_expired,
            on_reset: timer.on_reset,
            on_paused: timer.on_paused,
            on_resumed: timer.on_resumed,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    id: u64,
    steps: Vec<Operation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trigger {
    device_id: u32,
    variable_id: u32,
    equals: Option<String>,
    program_id: u64,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum TypedValue {
    Boolean(bool),
    Integer(i64),
    Text(String),
    Bytes(Vec<u8>),
}

impl From<TypedValue> for Value {
    fn from(value: TypedValue) -> Self {
        match value {
            TypedValue::Boolean(value) => Self::Boolean(value),
            TypedValue::Integer(value) => Self::Integer(value),
            TypedValue::Text(value) => Self::Text(value),
            TypedValue::Bytes(value) => Self::Bytes(value),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Predicate {
    TimerRunning {
        timer_id: u64,
    },
    TimerStopped {
        timer_id: u64,
    },
    TimerPaused {
        timer_id: u64,
    },
    TimerExpired {
        timer_id: u64,
    },
    Constant {
        value: TypedValue,
    },
    Variable {
        device_id: u32,
        variable_id: u32,
    },
    Equal {
        left: Box<Predicate>,
        right: Box<Predicate>,
    },
    LessThan {
        left: Box<Predicate>,
        right: Box<Predicate>,
    },
    Not {
        value: Box<Predicate>,
    },
    All {
        values: Vec<Predicate>,
    },
    Any {
        values: Vec<Predicate>,
    },
}

impl Predicate {
    fn into_expression(self) -> Expression {
        match self {
            Self::TimerRunning { timer_id } => Expression::TimerRunning(timer_id),
            Self::TimerStopped { timer_id } => {
                Expression::Not(Box::new(Expression::TimerRunning(timer_id)))
            }
            Self::TimerPaused { timer_id } => Expression::TimerPaused(timer_id),
            Self::TimerExpired { timer_id } => Expression::TimerExpired(timer_id),
            Self::Constant { value } => Expression::Constant(value.into()),
            Self::Variable {
                device_id,
                variable_id,
            } => Expression::Variable(key(device_id, variable_id)),
            Self::Equal { left, right } => Expression::Equal(
                Box::new(left.into_expression()),
                Box::new(right.into_expression()),
            ),
            Self::LessThan { left, right } => Expression::LessThan(
                Box::new(left.into_expression()),
                Box::new(right.into_expression()),
            ),
            Self::Not { value } => Expression::Not(Box::new(value.into_expression())),
            Self::All { values } => {
                Expression::All(values.into_iter().map(Self::into_expression).collect())
            }
            Self::Any { values } => {
                Expression::Any(values.into_iter().map(Self::into_expression).collect())
            }
        }
    }

    fn is_lexical_text(&self) -> bool {
        matches!(
            self,
            Self::Constant {
                value: TypedValue::Text(_)
            } | Self::Variable { .. }
        )
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    StartTimer {
        timer_id: u64,
    },
    StopTimer {
        timer_id: u64,
    },
    RestartTimer {
        timer_id: u64,
    },
    ResetTimer {
        timer_id: u64,
    },
    PauseTimer {
        timer_id: u64,
    },
    ResumeTimer {
        timer_id: u64,
    },
    Command {
        device_id: u32,
        name: String,
        #[serde(default)]
        parameters: BTreeMap<String, TypedValue>,
    },
    Assign {
        device_id: u32,
        variable_id: u32,
        value: Predicate,
    },
    Branch {
        condition: Predicate,
        #[serde(default)]
        when_true: Vec<Operation>,
        #[serde(default)]
        when_false: Vec<Operation>,
    },
    Delay {
        milliseconds: u64,
    },
    Wait {
        condition: Predicate,
        poll_milliseconds: u64,
        timeout_milliseconds: Option<u64>,
    },
    Call {
        program_id: u64,
    },
    Disabled {
        steps: Vec<Operation>,
    },
}

fn key(device_id: u32, variable_id: u32) -> VariableKey {
    VariableKey {
        device_id: i64::from(device_id),
        variable_id: i64::from(variable_id),
    }
}

fn block(operations: Vec<Operation>) -> crate::Result<Block> {
    operations
        .into_iter()
        .map(Operation::into_step)
        .collect::<crate::Result<Vec<_>>>()
        .map(Block::new)
}

impl Operation {
    fn into_step(self) -> crate::Result<Step> {
        Ok(match self {
            Self::StartTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Start,
            },
            Self::StopTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Stop,
            },
            Self::RestartTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Restart,
            },
            Self::ResetTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Reset,
            },
            Self::PauseTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Pause,
            },
            Self::ResumeTimer { timer_id } => Step::Timer {
                timer_id,
                action: TimerAction::Resume,
            },
            Self::Command {
                device_id,
                name,
                parameters,
            } => {
                if device_id == 0 {
                    return Err("program command device_id must be nonzero".into());
                }
                if parameters
                    .values()
                    .any(|value| !matches!(value, TypedValue::Text(_)))
                {
                    return Err(
                        "driver program command parameters require exact lexical text".into(),
                    );
                }
                Step::Command(Command {
                    device_id: i64::from(device_id),
                    name,
                    parameters: parameters
                        .into_iter()
                        .map(|(name, value)| (name, value.into()))
                        .collect(),
                })
            }
            Self::Assign {
                device_id,
                variable_id,
                value,
            } => {
                if !value.is_lexical_text() {
                    return Err("working-project program assignments require text constants or variable reads".into());
                }
                Step::Assign {
                    key: key(device_id, variable_id),
                    value: value.into_expression(),
                }
            }
            Self::Branch {
                condition,
                when_true,
                when_false,
            } => Step::Branch {
                condition: condition.into_expression(),
                when_true: block(when_true)?,
                when_false: block(when_false)?,
            },
            Self::Delay { milliseconds } => Step::Delay { milliseconds },
            Self::Wait {
                condition,
                poll_milliseconds,
                timeout_milliseconds,
            } => Step::Wait {
                condition: condition.into_expression(),
                poll_milliseconds,
                timeout_milliseconds,
            },
            Self::Call { program_id } => Step::Call { program_id },
            Self::Disabled { steps } => Step::Disabled(block(steps)?),
        })
    }
}

pub fn load(path: &Path) -> crate::Result<LoadedPrograms> {
    let path = fs::canonicalize(path)?;
    if !fs::metadata(&path)?.is_file() {
        return Err("program configuration must be a regular file".into());
    }
    let configuration: Configuration =
        serde_json::from_slice(&crate::read_bounded(&path, MAX_CONFIG_BYTES)?)?;
    compile(configuration, path.parent().expect("canonical file parent"))
}

fn compile(config: Configuration, directory: &Path) -> crate::Result<LoadedPrograms> {
    if config.schema_version != 1 {
        return Err("unsupported program configuration schema_version (expected 1)".into());
    }
    if config.programs.is_empty() || config.programs.len() > MAX_PROGRAMS {
        return Err("program configuration needs 1..256 programs".into());
    }
    if config.startup.len() > MAX_PROGRAMS || config.on_variable_changed.len() > MAX_TRIGGERS {
        return Err("program trigger count exceeds configured bounds".into());
    }
    let mut programs = BTreeMap::new();
    for program in config.programs {
        if program.id == 0 || programs.contains_key(&program.id) {
            return Err("program IDs must be nonzero and unique".into());
        }
        programs.insert(program.id, block(program.steps)?);
    }
    let mut startup = BTreeSet::new();
    for id in &config.startup {
        if !programs.contains_key(id) {
            return Err("startup references a missing program".into());
        }
        if !startup.insert(*id) {
            return Err("startup program IDs must be unique".into());
        }
    }
    let mut triggers = Vec::with_capacity(config.on_variable_changed.len());
    let mut seen = BTreeSet::new();
    for trigger in config.on_variable_changed {
        if !programs.contains_key(&trigger.program_id) {
            return Err("variable trigger references a missing program".into());
        }
        if trigger
            .equals
            .as_ref()
            .is_some_and(|value| value.len() > MAX_TRIGGER_VALUE_BYTES)
        {
            return Err("program trigger comparison exceeds 65536 bytes".into());
        }
        if !seen.insert((
            trigger.device_id,
            trigger.variable_id,
            trigger.equals.clone(),
            trigger.program_id,
        )) {
            return Err("duplicate variable program trigger".into());
        }
        triggers.push(VariableTrigger {
            key: key(trigger.device_id, trigger.variable_id),
            equals: trigger.equals,
            program_id: trigger.program_id,
        });
    }
    let checkpoint = config
        .checkpoint
        .map(|checkpoint| -> crate::Result<PathBuf> {
            if checkpoint.as_os_str().is_empty() || checkpoint == Path::new(":memory:") {
                return Err("program checkpoint requires an explicit file path".into());
            }
            Ok(if checkpoint.is_absolute() {
                checkpoint
            } else {
                directory.join(checkpoint)
            })
        })
        .transpose()?;
    let library = ProgramLibrary::with_timers(
        programs,
        config.timers.into_iter().map(Into::into).collect(),
        ExecutionLimits {
            max_programs: MAX_PROGRAMS,
            max_nodes: 16_384,
            max_payload_bytes: MAX_CONFIG_BYTES,
            max_depth: 32,
            max_tasks: SERVICE_MAX_TASKS,
            max_steps_per_task: 16_384,
            max_steps_per_advance: 1,
            max_host_value_bytes: 64 * 1024,
        },
    )?;
    Ok(LoadedPrograms {
        library,
        checkpoint,
        startup: config.startup,
        variable_triggers: triggers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::execution::{Completion, ExecutionHost};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "c4-program-config-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
        fn load(&self, text: &str) -> crate::Result<LoadedPrograms> {
            let path = self.0.join("programs.json");
            fs::write(&path, text).unwrap();
            load(&path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct Host {
        values: BTreeMap<VariableKey, Value>,
        commands: Vec<Command>,
    }
    impl ExecutionHost for Host {
        fn read_variable(&mut self, key: VariableKey) -> Result<Value, String> {
            self.values
                .get(&key)
                .cloned()
                .ok_or_else(|| "missing".into())
        }
        fn write_variable(&mut self, key: VariableKey, value: Value) -> Result<(), String> {
            self.values.insert(key, value);
            Ok(())
        }
        fn command(&mut self, command: &Command) -> Result<(), String> {
            self.commands.push(command.clone());
            Ok(())
        }
    }

    fn advance(
        scheduler: &mut c4_project::execution::Scheduler,
        at: u64,
        host: &mut Host,
    ) -> c4_project::execution::AdvanceReport {
        for _ in 0..1000 {
            let report = scheduler.advance_to(at, host).unwrap();
            if !report.yielded {
                return report;
            }
        }
        panic!("test program exceeded cooperative scheduling bound");
    }

    #[test]
    fn named_timer_config_validates_events_operations_and_predicates() {
        let scratch = Scratch::new();
        let mut config = serde_json::json!({
            "schema_version":1,
            "timers":[{"id":1,"name":"Kitchen","milliseconds":10,"on_expired":[2]}],
            "programs":[{"id":1,"steps":[
                {"op":"start_timer","timer_id":1},
                {"op":"pause_timer","timer_id":1},
                {"op":"reset_timer","timer_id":1},
                {"op":"resume_timer","timer_id":1},
                {"op":"restart_timer","timer_id":1},
                {"op":"stop_timer","timer_id":1},
                {"op":"branch","condition":{"op":"all","values":[
                    {"op":"timer_stopped","timer_id":1},
                    {"op":"timer_paused","timer_id":1},
                    {"op":"timer_running","timer_id":1},
                    {"op":"timer_expired","timer_id":1}
                ]}}
            ]},{"id":2,"steps":[]}]
        });
        let loaded = scratch.load(&config.to_string()).unwrap();
        let mut scheduler = loaded.library.scheduler();
        scheduler.start(1).unwrap();
        assert_eq!(
            advance(&mut scheduler, 0, &mut Host::default()).outcomes[0].completion,
            Completion::Completed
        );
        assert!(!scheduler.timer_status(1).unwrap().running);
        config["timers"][0]["on_expired"] = serde_json::json!([999]);
        assert!(scratch.load(&config.to_string()).is_err());
        config["timers"][0]["on_expired"] = serde_json::json!([2]);
        config["programs"][0]["steps"][0]["timer_id"] = serde_json::json!(999);
        assert!(scratch.load(&config.to_string()).is_err());
        config["programs"][0]["steps"][0]["timer_id"] = serde_json::json!(1);
        config["timers"][0]["milliseconds"] = serde_json::json!(0);
        assert!(scratch.load(&config.to_string()).is_err());
    }

    #[test]
    fn loads_explicit_triggers_resolves_checkpoint_without_creating_it_and_runs_library() {
        let scratch = Scratch::new();
        let loaded = scratch.load(r#"{
            "schema_version":1,"checkpoint":"checkpoint.sqlite","startup":[1],
            "on_variable_changed":[{"device_id":100001,"variable_id":200,"equals":"go","program_id":2}],
            "programs":[{"id":1,"steps":[
                {"op":"assign","device_id":100001,"variable_id":200,"value":{"op":"constant","value":{"type":"text","value":"ready"}}},
                {"op":"delay","milliseconds":5},{"op":"call","program_id":2}
            ]},{"id":2,"steps":[{"op":"command","device_id":5,"name":"SetStatus","parameters":{"VALUE":{"type":"text","value":"Active"}}}]}]
        }"#).unwrap();
        assert_eq!(loaded.checkpoint, Some(scratch.0.join("checkpoint.sqlite")));
        assert!(!scratch.0.join("checkpoint.sqlite").exists());
        assert_eq!(
            loaded.variable_triggers,
            vec![VariableTrigger {
                key: key(100001, 200),
                equals: Some("go".into()),
                program_id: 2
            }]
        );
        let mut scheduler = loaded.library.scheduler();
        scheduler.start(loaded.startup[0]).unwrap();
        let mut host = Host::default();
        advance(&mut scheduler, 4, &mut host);
        assert_eq!(host.values[&key(100001, 200)], Value::Text("ready".into()));
        assert!(host.commands.is_empty());
        let report = advance(&mut scheduler, 5, &mut host);
        assert_eq!(host.commands[0].name, "SetStatus");
        assert_eq!(report.outcomes[0].completion, Completion::Completed);
    }

    #[test]
    fn rejects_unknown_fields_versions_duplicate_ids_and_dangling_references_before_files_open() {
        let scratch = Scratch::new();
        for text in [
            r#"{"schema_version":2,"programs":[{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"programs":[],"typo":true}"#,
            r#"{"schema_version":1,"programs":[{"id":0,"steps":[]}]}"#,
            r#"{"schema_version":1,"programs":[{"id":1,"steps":[]},{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"startup":[2],"programs":[{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"startup":[1,1],"programs":[{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"on_variable_changed":[{"device_id":1,"variable_id":2,"program_id":2}],"programs":[{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"programs":[{"id":1,"steps":[{"op":"call","program_id":2}]}]}"#,
            r#"{"schema_version":1,"programs":[{"id":1,"steps":[{"op":"call","program_id":1}]}]}"#,
            r#"{"schema_version":1,"programs":[{"id":1,"steps":[{"op":"delay","milliseconds":2,"ignored":true}]}]}"#,
            r#"{"schema_version":1,"checkpoint":"","programs":[{"id":1,"steps":[]}]}"#,
            r#"{"schema_version":1,"checkpoint":":memory:","programs":[{"id":1,"steps":[]}]}"#,
        ] {
            assert!(scratch.load(text).is_err(), "{text}");
            assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        }
    }

    #[test]
    fn validates_full_disabled_blocks_text_assignments_and_wait_semantics() {
        let scratch = Scratch::new();
        for operation in [
            r#"{"op":"command","device_id":0,"name":"X"}"#,
            r#"{"op":"command","device_id":1,"name":""}"#,
            r#"{"op":"command","device_id":1,"name":"X","parameters":{"VALUE":{"type":"integer","value":1}}}"#,
            r#"{"op":"assign","device_id":1,"variable_id":2,"value":{"op":"constant","value":{"type":"integer","value":1}}}"#,
            r#"{"op":"wait","condition":{"op":"constant","value":{"type":"boolean","value":true}},"poll_milliseconds":0}"#,
            r#"{"op":"disabled","steps":[{"op":"call","program_id":2}]}"#,
        ] {
            let text =
                format!(r#"{{"schema_version":1,"programs":[{{"id":1,"steps":[{operation}]}}]}}"#);
            assert!(scratch.load(&text).is_err(), "{text}");
        }
        let text = r#"{"schema_version":1,"programs":[{"id":1,"steps":[{"op":"branch","condition":{"op":"all","values":[{"op":"not","value":{"op":"constant","value":{"type":"boolean","value":false}}}]},"when_true":[{"op":"wait","condition":{"op":"constant","value":{"type":"boolean","value":true}},"poll_milliseconds":1,"timeout_milliseconds":10}]}]}]}"#;
        let loaded = scratch.load(text).unwrap();
        let mut scheduler = loaded.library.scheduler();
        scheduler.start(1).unwrap();
        assert_eq!(
            advance(&mut scheduler, 0, &mut Host::default()).outcomes[0].completion,
            Completion::Completed
        );
    }

    #[test]
    fn enforces_config_program_trigger_and_nesting_bounds() {
        let scratch = Scratch::new();
        assert!(scratch.load(&" ".repeat(MAX_CONFIG_BYTES + 1)).is_err());
        let programs = (1..=257)
            .map(|id| serde_json::json!({"id":id,"steps":[]}))
            .collect::<Vec<_>>();
        assert!(
            scratch
                .load(&serde_json::json!({"schema_version":1,"programs":programs}).to_string())
                .is_err()
        );
        let triggers = (0..1025)
            .map(|id| serde_json::json!({"device_id":1,"variable_id":id,"program_id":1}))
            .collect::<Vec<_>>();
        assert!(scratch.load(&serde_json::json!({"schema_version":1,"programs":[{"id":1,"steps":[]}],"on_variable_changed":triggers}).to_string()).is_err());
        let duplicate = r#"{"schema_version":1,"programs":[{"id":1,"steps":[]}],"on_variable_changed":[{"device_id":0,"variable_id":0,"program_id":1},{"device_id":0,"variable_id":0,"program_id":1}]}"#;
        assert!(scratch.load(duplicate).is_err());
        let mut operation = serde_json::json!({"op":"delay","milliseconds":0});
        for _ in 0..40 {
            operation = serde_json::json!({"op":"disabled","steps":[operation]});
        }
        assert!(scratch.load(&serde_json::json!({"schema_version":1,"programs":[{"id":1,"steps":[operation]}]}).to_string()).is_err());
    }
}
