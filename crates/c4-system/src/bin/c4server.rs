//! Foreground host for the c4server MIB service.
use c4_system::ServerConfig;
use c4_system::c4server::{C4ServerConfig, C4ServerRuntime};
use c4_system::input_devices::InputDeviceConfig;
use c4_system::server_discovery::ServerDiscoveryConfig;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::error::Error;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

const HELP: &str = "c4server — Rust Control4 system service

Usage: c4server [OPTIONS]

  --listen ADDRESS       TCP bind address [127.0.0.1:15116]
  --version-string TEXT  Version reported by c4.bs.ping/c4.bs.gv [OpenControl-VERSION]
  --max-clients N        Maximum simultaneous clients, 1..=4096 [16]
  --max-frame-bytes N    Maximum frame payload, 1..=16777216 [65536]
  --discovery-config P   Enable SSDP using a JSON configuration file (max 64 KiB)
  --input-config P       Read explicit button/rotary event paths from JSON (max 64 KiB)
  --run-for-ms N         Stop after 1..=86400000 milliseconds
  --nodaemon            Run in foreground (the default)
  --version             Print Rust implementation version
  --help                Print this help

Writes startup and shutdown JSON records to stdout; errors go to stderr.
SIGINT and SIGTERM request graceful shutdown. TCP traps are delivered to
connected clients. Discovery is enabled only with --discovery-config.
--input-config selects Linux evdev streams or saved event fixtures; decoding
defaults to the host native ABI. Devices are never detected automatically.
Hardware reboot/power-off requests are counted but not executed.
";

struct Options {
    server: ServerConfig,
    version: String,
    run_for: Option<Duration>,
    discovery_path: Option<PathBuf>,
    input_path: Option<PathBuf>,
}

fn options() -> Result<Option<Options>, Box<dyn Error>> {
    let mut options = Options {
        server: ServerConfig::default(),
        version: format!("OpenControl-{}", env!("CARGO_PKG_VERSION")),
        run_for: None,
        discovery_path: None,
        input_path: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                print!("{HELP}");
                return Ok(None);
            }
            "--version" | "-V" => {
                println!("c4server {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--nodaemon" => {}
            "--listen" | "--version-string" | "--max-clients" | "--max-frame-bytes"
            | "--run-for-ms" | "--discovery-config" | "--input-config" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("missing value for {arg}"))?;
                match arg.as_str() {
                    "--listen" => options.server.listen = value.parse()?,
                    "--version-string" => options.version = value,
                    "--max-clients" => options.server.max_clients = value.parse()?,
                    "--max-frame-bytes" => options.server.max_frame_bytes = value.parse()?,
                    "--discovery-config" => options.discovery_path = Some(value.into()),
                    "--input-config" => options.input_path = Some(value.into()),
                    "--run-for-ms" => {
                        let millis: u64 = value.parse()?;
                        if !(1..=86_400_000).contains(&millis) {
                            return Err("--run-for-ms must be in 1..=86400000".into());
                        }
                        options.run_for = Some(Duration::from_millis(millis));
                    }
                    _ => unreachable!(),
                }
            }
            _ => return Err(format!("unknown option {arg}; use --help").into()),
        }
    }
    Ok(Some(options))
}

fn read_config<T: DeserializeOwned>(path: PathBuf) -> Result<T, Box<dyn Error>> {
    const LIMIT: u64 = 64 * 1024;
    if !std::fs::metadata(&path)?.is_file() {
        return Err("configuration must be a regular file".into());
    }
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err("configuration must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("configuration exceeds 64 KiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn emit(value: serde_json::Value) -> io::Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    serde_json::to_writer(&mut output, &value)?;
    writeln!(output)?;
    output.flush()
}

fn run() -> Result<(), Box<dyn Error>> {
    let Some(options) = options()? else {
        return Ok(());
    };
    let discovery = options
        .discovery_path
        .map(read_config::<ServerDiscoveryConfig>)
        .transpose()?;
    let input = options
        .input_path
        .map(read_config::<InputDeviceConfig>)
        .transpose()?;
    let input_enabled = input.is_some();
    let server = C4ServerRuntime::bind(C4ServerConfig {
        server: options.server,
        version: options.version,
        discovery,
        input,
    })?;
    let stop = Arc::new(AtomicBool::new(false));
    let signal_stop = stop.clone();
    ctrlc::set_handler(move || signal_stop.store(true, Ordering::Release))?;
    emit(json!({
        "event": "listening",
        "listen": server.local_addr()?,
        "discovery_addr": server.discovery_addr()?,
        "input_enabled": input_enabled,
        "adapter": "c4server",
        "implementation_version": env!("CARGO_PKG_VERSION"),
    }))?;
    // Cancellation makes an early signal/server failure return promptly even
    // when --run-for-ms requests a long run. Always join our timer thread.
    let timer = if let Some(duration) = options.run_for {
        let timer_stop = stop.clone();
        let (cancel, cancelled) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("c4server-deadline".into())
            .spawn(move || {
                if matches!(
                    cancelled.recv_timeout(duration),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    timer_stop.store(true, Ordering::Release);
                }
            })?;
        Some((cancel, handle))
    } else {
        None
    };
    let result = server.run(stop);
    if let Some((cancel, handle)) = timer {
        let _ = cancel.send(());
        handle.join().map_err(|_| "shutdown timer panicked")?;
    }
    let report = result?;
    emit(json!({
        "event": "stopped",
        "report": report,
        "input_report": server.input_report()?,
    }))?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("c4server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
