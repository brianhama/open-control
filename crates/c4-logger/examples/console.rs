use c4_logger::{LogLevel, Logger};
use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let logger = Logger::from_env()?;
    #[cfg(unix)]
    let _reload = logger.install_sighup()?;
    for line in io::stdin().lock().lines() {
        // A reload discards manually added appenders, just like native shutdown
        // and initialization. Requesting stdout again is idempotent.
        logger.use_stdout(true, "%-5p %c - %m%n")?;
        let delivery = logger.log(LogLevel::INFO, "example.console", &line?)?;
        if !delivery.failures.is_empty() {
            return Err(format!("log output failed: {:?}", delivery.failures).into());
        }
    }
    logger.shutdown()?;
    Ok(())
}
