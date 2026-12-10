//! Service diagnostics use the logger. Human CLI output stays on its
//! existing streams, so logging never corrupts JSON/stdout command results.
use c4_logger::{LogLevel, Logger, SighupReload};
use std::sync::OnceLock;

static LOGGER: OnceLock<Logger> = OnceLock::new();

pub struct LoggingGuard {
    logger: Logger,
    _reload: SighupReload,
}

pub fn initialize() -> crate::Result<LoggingGuard> {
    let logger = Logger::from_env()?;
    logger.initialize()?;
    let reload = logger.install_sighup()?;
    // The service starts once in this process. Keeping a shared handle lets
    // network/worker diagnostics share category filtering and reload state.
    LOGGER
        .set(logger.clone())
        .map_err(|_| "service logger already initialized")?;
    Ok(LoggingGuard {
        logger,
        _reload: reload,
    })
}

fn record(level: LogLevel, category: &str, message: &str) {
    if let Some(logger) = LOGGER.get() {
        if matches!(logger.enabled(category, level), Ok(false)) {
            return;
        }
        match logger.log(level, category, message) {
            Ok(delivery) if delivery.failures.is_empty() => {
                // No configured destination retains existing visible diagnostics.
                if delivery.written == 0 && logger.selected_config().ok().flatten().is_none() {
                    eprintln!("{message}");
                }
            }
            Ok(delivery) => eprintln!(
                "{message} (logging failed at {} destinations)",
                delivery.failures.len()
            ),
            Err(_) => eprintln!("{message} (logging unavailable)"),
        }
    } else {
        eprintln!("{message}");
    }
}

pub fn info(category: &str, message: &str) {
    record(LogLevel::INFO, category, message);
}
pub fn warn(category: &str, message: &str) {
    record(LogLevel::WARN, category, message);
}
pub fn debug(category: &str, message: &str) {
    record(LogLevel::DEBUG, category, message);
}
pub fn error(category: &str, message: &str) {
    record(LogLevel::ERROR, category, message);
}

impl Drop for LoggingGuard {
    fn drop(&mut self) {
        let _ = self.logger.shutdown();
    }
}
