//! Read-only validation, including an optional offline filesystem root.
use c4_logger::Configuration;
use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = env::args_os().skip(1);
    let path = PathBuf::from(
        arguments
            .next()
            .ok_or("usage: validate CONFIG [INCLUDE_ROOT]")?,
    );
    let root = arguments.next().map(PathBuf::from);
    if arguments.next().is_some() {
        return Err("usage: validate CONFIG [INCLUDE_ROOT]".into());
    }
    let config = match root {
        Some(root) => Configuration::load_with_include_root(&path, &root)?,
        None => Configuration::load(&path)?,
    };
    println!(
        "valid logging configuration: {} appenders and {} named loggers",
        config.appenders.len(),
        config.loggers.len()
    );
    Ok(())
}
