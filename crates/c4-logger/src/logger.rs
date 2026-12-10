use crate::{
    AppenderConfig, ConfigError, Configuration, Discovery, LayoutError, LogLevel,
    MAX_CATEGORY_BYTES, MAX_DELIVERY_BYTES, MAX_RECORD_BYTES, Output, PatternLayout, Record,
    RecordContext, SelectedConfig,
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

#[derive(Debug, thiserror::Error)]
pub enum LoggerError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("logger state lock is poisoned")]
    Poisoned,
    #[error("log record exceeds {MAX_RECORD_BYTES} bytes or has an invalid category")]
    InvalidRecord,
    #[error("combined appender output exceeds {MAX_DELIVERY_BYTES} bytes")]
    DeliveryTooLarge,
}

/// Output failures are reported per appender; subsequent destinations are tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppenderFailure {
    pub appender: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    pub written: usize,
    pub failures: Vec<AppenderFailure>,
}

/// Cloned handles share configuration, open files and one ordered write lock.
#[derive(Clone)]
pub struct Logger {
    inner: Arc<Inner>,
}

struct Inner {
    discovery: Discovery,
    state: Mutex<Option<Active>>,
    reload: Arc<AtomicBool>,
}

struct Active {
    configuration: Configuration,
    selected: Option<SelectedConfig>,
    stdout: Option<AppenderConfig>,
    files: BTreeMap<PathBuf, File>,
}

impl Logger {
    /// Snapshot the environment without changing it. Configuration is read lazily.
    pub fn from_env() -> io::Result<Self> {
        Ok(Self::new(Discovery::from_env()?))
    }

    pub fn new(discovery: Discovery) -> Self {
        Self {
            inner: Arc::new(Inner {
                discovery,
                state: Mutex::new(None),
                reload: Arc::new(AtomicBool::new(false)),
            }),
        }
    }

    /// Repeated initialization is a no-op until reload or shutdown is requested.
    pub fn initialize(&self) -> Result<(), LoggerError> {
        drop(self.active()?);
        Ok(())
    }

    /// The native SIGHUP handler only invalidates initialization. Safe to call
    /// from ordinary application code; signal handlers use install_sighup's flag.
    pub fn request_reload(&self) {
        self.inner.reload.store(true, Ordering::SeqCst);
    }

    /// Read and validate a replacement now. A failed load retains active state;
    /// the error is returned and a later explicit request can retry.
    pub fn reload(&self) -> Result<(), LoggerError> {
        self.request_reload();
        self.initialize()
    }

    /// Closes files and discards configuration/manual stdout. The next operation
    /// initializes again, as the native shutdown helper does.
    pub fn shutdown(&self) -> Result<(), LoggerError> {
        let mut state = self.inner.state.lock().map_err(|_| LoggerError::Poisoned)?;
        *state = None;
        self.inner.reload.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub fn selected_config(&self) -> Result<Option<SelectedConfig>, LoggerError> {
        Ok(self
            .active()?
            .as_ref()
            .expect("initialized")
            .selected
            .clone())
    }

    pub fn configuration(&self) -> Result<Configuration, LoggerError> {
        Ok(self
            .active()?
            .as_ref()
            .expect("initialized")
            .configuration
            .clone())
    }

    pub fn get_level(&self) -> Result<LogLevel, LoggerError> {
        Ok(self
            .active()?
            .as_ref()
            .expect("initialized")
            .configuration
            .root_level)
    }

    pub fn set_level(&self, level: LogLevel) -> Result<(), LoggerError> {
        self.active()?
            .as_mut()
            .expect("initialized")
            .configuration
            .root_level = level;
        Ok(())
    }

    /// Initialize even when false. A root console of either stream suppresses
    /// creation, preserving its existing layout. False never removes a console.
    /// Returns true only when a new stdout appender was added.
    pub fn use_stdout(&self, enabled: bool, pattern: &str) -> Result<bool, LoggerError> {
        let mut state = self.active()?;
        let state = state.as_mut().expect("initialized");
        if !enabled
            || state.stdout.is_some()
            || state.configuration.root_appenders.iter().any(|name| {
                state
                    .configuration
                    .appenders
                    .get(name)
                    .is_some_and(|a| matches!(a.output, Output::Stdout | Output::Stderr))
            })
        {
            return Ok(false);
        }
        state.stdout = Some(AppenderConfig {
            output: Output::Stdout,
            layout: PatternLayout::parse(pattern)?,
            threshold: LogLevel::ALL,
        });
        Ok(true)
    }

    pub fn enabled(&self, category: &str, level: LogLevel) -> Result<bool, LoggerError> {
        validate_record(category, "", "")?;
        let state = self.active()?;
        let config = &state.as_ref().expect("initialized").configuration;
        Ok(config.threshold.permits(level) && effective_level(config, category).permits(level))
    }

    pub fn log(
        &self,
        level: LogLevel,
        category: &str,
        message: &str,
    ) -> Result<Delivery, LoggerError> {
        let thread = std::thread::current();
        #[cfg(unix)]
        let hostname = nix::unistd::gethostname()
            .ok()
            .and_then(|name| name.into_string().ok());
        #[cfg(not(unix))]
        let hostname: Option<String> = None;
        let thread_id = format!("{:?}", thread.id());
        self.log_record_with_context(
            &Record {
                level,
                logger: category,
                message,
                timestamp: SystemTime::now(),
                thread: thread.name().unwrap_or("unnamed"),
            },
            &RecordContext {
                hostname: hostname.as_deref(),
                process_id: Some(std::process::id()),
                thread_id: Some(&thread_id),
                ..RecordContext::default()
            },
        )
    }

    pub fn log_record(&self, record: &Record<'_>) -> Result<Delivery, LoggerError> {
        self.log_record_with_context(record, &RecordContext::default())
    }

    pub fn log_record_with_context(
        &self,
        record: &Record<'_>,
        context: &RecordContext<'_>,
    ) -> Result<Delivery, LoggerError> {
        validate_record(record.logger, record.message, record.thread)?;
        let mut state = self.active()?;
        let state = state.as_mut().expect("initialized");
        let config = &state.configuration;
        if !config.threshold.permits(record.level)
            || !effective_level(config, record.logger).permits(record.level)
        {
            return Ok(Delivery::default());
        }
        let (names, include_root) = destinations(config, record.logger);
        let appenders = names
            .into_iter()
            .filter_map(|name| config.appenders.get(name).map(|a| (name, a)))
            .chain(
                state
                    .stdout
                    .as_ref()
                    .filter(|_| include_root)
                    .map(|a| ("<useStdout>", a)),
            );
        // Validate and bound the combined expansion before writing any output.
        // Keep references to parsed layouts rather than cloning one per attach.
        let mut rendered = Vec::new();
        let mut total = 0_usize;
        for (name, appender) in appenders.filter(|(_, a)| a.threshold.permits(record.level)) {
            let text = appender.layout.format_with_context(record, context)?;
            total = total
                .checked_add(text.len())
                .ok_or(LoggerError::DeliveryTooLarge)?;
            if total > MAX_DELIVERY_BYTES {
                return Err(LoggerError::DeliveryTooLarge);
            }
            rendered.push((name.to_owned(), appender.output.clone(), text));
        }
        let mut delivery = Delivery::default();
        for (name, output, text) in rendered {
            match write_output(state, &output, &text, record, context) {
                Ok(()) => delivery.written += 1,
                Err(error) => delivery.failures.push(AppenderFailure {
                    appender: name,
                    error: error.to_string(),
                }),
            }
        }
        Ok(delivery)
    }

    /// Explicit opt-in. signal-hook chains existing custom handlers; native skips
    /// installation when another custom handler exists. Only an atomic flag is
    /// touched by this handler; configuration/file work runs on the next access.
    #[cfg(unix)]
    pub fn install_sighup(&self) -> io::Result<SighupReload> {
        let id =
            signal_hook::flag::register(signal_hook::consts::SIGHUP, self.inner.reload.clone())?;
        Ok(SighupReload { id })
    }

    fn active(&self) -> Result<MutexGuard<'_, Option<Active>>, LoggerError> {
        let mut state = self.inner.state.lock().map_err(|_| LoggerError::Poisoned)?;
        let reload = self.inner.reload.swap(false, Ordering::SeqCst);
        if state.is_none() || reload {
            let selected = self.inner.discovery.discover()?;
            let configuration = match &selected {
                Some(selected) => Configuration::load(&selected.path)?,
                None => Configuration::default(),
            };
            // Commit only after discovery, parsing and reference validation pass.
            *state = Some(Active {
                configuration,
                selected,
                stdout: None,
                files: BTreeMap::new(),
            });
        }
        Ok(state)
    }
}

/// Owns just this flag registration. Drop unregisters it; signal-hook's process
/// dispatcher can remain installed, as documented by that dependency.
#[cfg(unix)]
pub struct SighupReload {
    id: signal_hook::SigId,
}

#[cfg(unix)]
impl Drop for SighupReload {
    fn drop(&mut self) {
        signal_hook::low_level::unregister(self.id);
    }
}

fn effective_level(config: &Configuration, category: &str) -> LogLevel {
    let mut current = Some(category);
    while let Some(name) = current {
        if let Some(level) = config.loggers.get(name).and_then(|logger| logger.level) {
            return level;
        }
        current = name.rsplit_once('.').map(|(parent, _)| parent);
    }
    config.root_level
}

fn destinations<'a>(config: &'a Configuration, category: &str) -> (Vec<&'a str>, bool) {
    let mut result = Vec::new();
    let mut current = Some(category);
    while let Some(name) = current {
        if let Some(logger) = config.loggers.get(name) {
            for appender in &logger.appenders {
                result.push(appender.as_str());
            }
            if !logger.additive {
                return (result, false);
            }
        }
        current = name.rsplit_once('.').map(|(parent, _)| parent);
    }
    for appender in &config.root_appenders {
        result.push(appender.as_str());
    }
    (result, true)
}

fn validate_record(category: &str, message: &str, thread: &str) -> Result<(), LoggerError> {
    if category.len() > MAX_CATEGORY_BYTES
        || category
            .len()
            .saturating_add(message.len())
            .saturating_add(thread.len())
            > MAX_RECORD_BYTES
        || category.chars().any(char::is_control)
    {
        return Err(LoggerError::InvalidRecord);
    }
    Ok(())
}

fn write_output(
    state: &mut Active,
    output: &Output,
    text: &str,
    record: &Record<'_>,
    context: &RecordContext<'_>,
) -> io::Result<()> {
    let bytes = text.as_bytes();
    match output {
        Output::Syslog(config) => config.send(&config.encode(record, context, text)?),
        Output::Stdout => {
            let mut out = io::stdout().lock();
            out.write_all(bytes)?;
            out.flush()
        }
        Output::Stderr => {
            let mut out = io::stderr().lock();
            out.write_all(bytes)?;
            out.flush()
        }
        Output::File(path) => {
            if !state.files.contains_key(path) {
                state
                    .files
                    .insert(path.clone(), crate::rotation::open_file(path, false)?);
            }
            let file = state.files.get_mut(path).expect("opened");
            file.write_all(bytes)?;
            file.flush()
        }
        Output::RollingFile { path, rotation } => {
            if !state.files.contains_key(path) {
                state
                    .files
                    .insert(path.clone(), crate::rotation::open_file(path, true)?);
            }
            let size = state.files.get(path).expect("opened").metadata()?.len();
            // Never split a record or continuously rotate an oversized record
            // from an empty file. The next eligible write rolls it over.
            if size != 0 && size.saturating_add(bytes.len() as u64) > rotation.max_file_size() {
                // A failed rollover must not leave a cached descriptor pointing
                // at an archived inode. Reopen the active path on the next call.
                state.files.remove(path);
                crate::rotation::rotate(path, *rotation)?;
                state
                    .files
                    .insert(path.clone(), crate::rotation::open_file(path, true)?);
            }
            let file = state.files.get_mut(path).expect("opened");
            file.write_all(bytes)?;
            file.flush()
        }
    }
}
