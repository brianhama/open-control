#![forbid(unsafe_code)]

mod authorization;
mod catalog_tools;
mod composer_commands;
mod composer_connectivity;
mod controller;
mod discoveries;
mod discovery_tools;
mod driver_feedback;
mod driver_manager;
mod event_session;
mod item_commands;
mod logging;
mod native_host;
mod native_registry;
mod native_runtime;
mod native_variables;
mod program_config;
mod program_manager;
mod project_tools;
mod server;
mod service_config;
mod startup_project;

use c4_drivers::{
    DriverPackage, PackageLimits, RuntimeConfig, Script, SupervisedDriver, WorkerLimits,
};
use c4_project::{Database, Limits, Project};
use c4_protocol::{
    Message,
    protobuf::{C4MessagePBuf, ResponsePBuf, WireMessage},
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::{
    error::Error,
    fs::File,
    io::{self, Read},
    net::SocketAddr,
    path::PathBuf,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(
    version,
    about = "Control4 Director compatibility implementation and artifact tools"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Offline database management and explicit live Director diagnostics.
    Dman(c4_dman::Args),
    /// Resolve project driver descriptors and report issues without executing code or exporting values.
    InspectDriverPlan(catalog_tools::InspectDriverPlan),
    /// Send one explicitly addressed bounded SDDP/SSDP query.
    Discover(discovery_tools::DiscoveryArgs),
    /// Export or restore a hash-verified offline working-database bundle.
    Project {
        #[command(subcommand)]
        command: project_tools::ProjectCommand,
    },
    /// Validate a versioned service configuration without opening listeners or running drivers.
    CheckConfig { path: PathBuf },
    /// Run the service from a validated versioned JSON configuration.
    ServeConfig { path: PathBuf },
    /// Provision a new private password-verifier database without a plaintext password argument.
    CreatePasswordDb(authorization::CreatePasswordDatabase),
    /// Migrate explicitly selected legacy encrypted users into private password verifiers.
    MigratePasswordDb(authorization::MigratePasswordDatabase),
    /// Read or mutate an explicitly selected SQLite key/value registry.
    Registry {
        #[command(subcommand)]
        command: discoveries::RegistryCommand,
    },
    /// Encode a bounded raw-DEFLATE stream with no gzip/zlib wrapper.
    DeflateRaw(discoveries::CompressionArgs),
    /// Decode one bounded complete raw-DEFLATE stream.
    InflateRaw(discoveries::CompressionArgs),
    /// Serve the raw c4server MIB subset with observable logical effects.
    ServeMib(discoveries::MibArgs),
    /// Encode a JSON variable-change event, preserving its unknown wire fields.
    EncodeVariableEvent { input: PathBuf, output: PathBuf },
    /// Show schema and row counts; never prints stored credentials or project values.
    InspectDb { path: PathBuf },
    /// Validate the observed v4 schema and report project structure counts.
    InspectProject { path: PathBuf },
    /// Preserve a consistent database copy at a new path. Existing files are refused.
    CopyDb {
        source: PathBuf,
        destination: PathBuf,
    },
    /// Print all schema/rows as lossless JSON. This includes private project values.
    SnapshotDb {
        path: PathBuf,
        #[arg(long, default_value_t = 1_000_000)]
        max_rows: usize,
        #[arg(long, default_value_t = 268_435_456)]
        max_bytes: usize,
    },
    /// Inspect driver package metadata without executing Lua or printing source.
    InspectDriver { path: PathBuf },
    /// Load a native C4L in an explicit isolated worker and report actual readiness.
    InspectNative { config: PathBuf, module: String },
    /// Invoke the real native Initialize ABI with an explicit descriptor.
    /// A returned value does not establish complete native lifecycle readiness.
    ProbeNativeInitialize {
        config: PathBuf,
        module: String,
        device_id: u32,
        descriptor: PathBuf,
    },
    /// Initialize an isolated native driver and submit one explicit typed command.
    /// Prints hashes/lengths; complete receipts go only to a new private file.
    #[command(name = "probe-native-command")]
    ProbeNativeExecute {
        config: PathBuf,
        module: String,
        device_id: u32,
        descriptor: PathBuf,
        input: PathBuf,
        #[arg(long)]
        events: PathBuf,
    },
    /// Exercise the native persistence ABI and report only presence and byte count.
    ProbeNativeState {
        config: PathBuf,
        device_id: u32,
        key: String,
        #[arg(long)]
        encrypted: bool,
    },
    /// Write an explicit working state value through the native Persistence ABI.
    /// Reports metadata and verifies the read-back without printing value bytes.
    ProbeNativeWrite {
        config: PathBuf,
        device_id: u32,
        key: String,
        input: PathBuf,
        #[arg(long)]
        encrypted: bool,
    },
    /// Delete one state identity through the real native Persistence ABI.
    ProbeNativeDelete {
        config: PathBuf,
        device_id: u32,
        key: String,
    },
    /// Clear nondefault state through the real native Persistence ABI.
    ProbeNativeClear { config: PathBuf, device_id: u32 },
    /// Execute a driver in a supervised Lua 5.1 process; output captured effects.
    RunDriver {
        path: PathBuf,
        #[arg(long, default_value_t = 1)]
        device_id: u32,
        #[arg(long)]
        command: Option<String>,
        #[arg(long = "param", value_parser = parse_param)]
        params: Vec<(String, String)>,
        /// Defaults to c4-driver-worker beside this executable.
        #[arg(long)]
        worker: Option<PathBuf>,
        #[arg(long, default_value_t = 5000)]
        deadline_ms: u64,
        #[arg(long)]
        legacy_aes_key: Option<PathBuf>,
        #[arg(long = "driver-lua-library")]
        driver_lua_libraries: Vec<PathBuf>,
        #[arg(long)]
        driver_pkcs12: Option<PathBuf>,
        #[arg(long)]
        driver_pkcs12_password: Option<PathBuf>,

        #[arg(long)]
        driver_state: Option<PathBuf>,
        #[arg(long)]
        reference_version: bool,
    },
    /// Parse a bounded Control4 XML message file (or - for stdin) into JSON.
    DecodeXml { path: PathBuf },
    /// Decode protobuf wrappers or raw wire fields; no network behavior implied.
    DecodeProtobuf {
        path: PathBuf,
        #[arg(value_enum)]
        kind: ProtoKind,
    },

    Schemas,
    /// Report the finite implemented surface and tracked incompatibilities.
    Capabilities,
    /// Run NUL-delimited XML/JSON commands, creating an empty project if missing.
    Serve {
        #[command(flatten)]
        auth: authorization::AuthOptions,
        #[arg(long, default_value = "127.0.0.1:15020")]
        listen: SocketAddr,
        #[arg(long, default_value_t = 32)]
        max_clients: usize,
        #[arg(long, default_value_t = 2_097_152)]
        max_message_bytes: usize,
        /// Compress eligible per-request gzip replies at or above this byte count.
        #[arg(long, default_value_t = 51_200)]
        compression_threshold: usize,
        /// Private local socket. Local clients may mutate the working project.
        #[arg(long)]
        unix_socket: Option<PathBuf>,
        /// Writable project, created if missing. Defaults to ./project.db.
        /// Never pass an immutable backup here.
        #[arg(long)]
        working_project: Option<PathBuf>,
        /// Advertise legacy build metadata for compatibility testing.
        #[arg(long)]
        reference_version: bool,
        /// Explicit Composer controller identity and optional SSDP discovery.
        #[arg(long)]
        composer_config: Option<PathBuf>,
        #[arg(long, requires_all=["tls_cert","tls_key","tls_client_ca"])]
        tls_listen: Option<SocketAddr>,
        #[arg(long, requires = "tls_listen")]
        tls_cert: Option<PathBuf>,
        #[arg(long, requires = "tls_listen")]
        tls_key: Option<PathBuf>,
        #[arg(long, requires = "tls_listen")]
        tls_client_ca: Option<PathBuf>,
        /// JSON list of explicit device IDs, packages and runtime profiles.
        #[arg(long)]
        driver_config: Option<PathBuf>,
        /// Supervised worker binary, default beside this executable.
        #[arg(long)]
        driver_worker: Option<PathBuf>,
        /// New private JSON-lines journal of observed effects (no device delivery).
        #[arg(long)]
        driver_effects: Option<PathBuf>,
        /// Explicit typed programming/triggers; native code_items are not inferred.
        #[arg(long)]
        program_config: Option<PathBuf>,
    },
}

#[derive(Clone, ValueEnum)]
enum ProtoKind {
    Message,
    Response,
    Wire,
    VariableChange,
}

fn parse_param(value: &str) -> std::result::Result<(String, String), String> {
    let (key, value) = value
        .split_once('=')
        .ok_or("parameter must be NAME=VALUE")?;
    if key.is_empty() {
        return Err("parameter name must not be empty".into());
    }
    Ok((key.into(), value.into()))
}

fn print_json(value: &impl Serialize) -> Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value)?;
    use io::Write;
    writeln!(stdout)?;
    Ok(())
}

fn read_bounded(path: &PathBuf, limit: usize) -> Result<Vec<u8>> {
    let reader: Box<dyn Read> = if path.as_os_str() == "-" {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(path)?)
    };
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(format!("input exceeds {limit} bytes").into());
    }
    Ok(bytes)
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Dman(args) => c4_dman::run(args)?,
        Command::InspectDriverPlan(args) => catalog_tools::inspect(args)?,
        Command::Discover(args) => discovery_tools::run(args)?,
        Command::Project { command } => project_tools::run(command)?,
        Command::CheckConfig { path } => {
            let config = service_config::ServiceConfig::load(&path)?;
            config.validate_files()?;
            print_json(&serde_json::json!({"valid": true, "schema_version": 1,
                "listeners_opened": false, "drivers_executed": false}))?;
        }
        Command::ServeConfig { path } => {
            let config = service_config::ServiceConfig::load(&path)?;
            config.validate_files()?;
            return run(Cli {
                command: config.into_command(),
            });
        }
        Command::CreatePasswordDb(args) => authorization::create_password_database(args)?,
        Command::MigratePasswordDb(args) => authorization::migrate_password_database(args)?,
        Command::Registry { command } => discoveries::registry(command)?,
        Command::DeflateRaw(args) => discoveries::compression(args, true)?,
        Command::InflateRaw(args) => discoveries::compression(args, false)?,
        Command::ServeMib(args) => discoveries::serve_mib(args)?,
        Command::EncodeVariableEvent { input, output } => {
            discoveries::encode_variable_event(input, output)?
        }
        Command::InspectDb { path } => print_json(&Database::open_read_only(path)?.inspect()?)?,
        Command::InspectProject { path } => {
            let p = Project::load(path)?;
            print_json(
                &serde_json::json!({"schema_version": p.snapshot.user_version, "items": p.items.len(),
                "bindings": p.bindings.len(), "events": p.events.len(), "code_items": p.code_items.len(),
                "tables_preserved": p.snapshot.tables.len(), "programming_audit": p.audit_programming()?,
                "execution_semantics_verified": false}),
            )?;
        }
        Command::CopyDb {
            source,
            destination,
        } => {
            Database::open_read_only(source)?.export_copy(&destination)?;
            print_json(&serde_json::json!({"copied_to": destination}))?;
        }
        Command::SnapshotDb {
            path,
            max_rows,
            max_bytes,
        } => {
            print_json(&Database::open_read_only(path)?.snapshot(Limits {
                max_rows,
                max_bytes,
            })?)?;
        }
        Command::InspectDriver { path } => {
            let p = DriverPackage::load(path, PackageLimits::default())?;
            let kind = match p.script {
                Script::None => "none",
                Script::Embedded(_) => "embedded_lua",
                Script::File { .. } => "lua_file",
                Script::Encrypted { .. } => "encrypted",
            };
            print_json(
                &serde_json::json!({"metadata": p.metadata, "script_kind": kind,
                "resources": p.resources.len(), "manifest_bytes": p.manifest_xml.len(),
                "script_executed": false}),
            )?;
        }
        Command::ProbeNativeState {
            config,
            device_id,
            key,
            encrypted,
        } => {
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let mut native = host.spawn()?;
            let value = native.probe_persistence_read_encrypted_bytes(
                device_id,
                key.as_bytes(),
                encrypted,
            )?;
            native.shutdown()?;
            print_json(
                &serde_json::json!({"present":value.is_some(),"bytes":value.as_ref().map_or(0,Vec::len),"native_abi_exercised":true,"driver_initialized":false}),
            )?;
        }
        Command::ProbeNativeDelete {
            config,
            device_id,
            key,
        } => {
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let mut native = host.spawn()?;
            let deleted = native.probe_persistence_delete(device_id, key.as_bytes())?;
            native.shutdown()?;
            print_json(
                &serde_json::json!({"deleted":deleted,"native_abi_exercised":true,"driver_initialized":false}),
            )?;
        }
        Command::ProbeNativeClear { config, device_id } => {
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let mut native = host.spawn()?;
            let cleared = native.probe_persistence_clear(device_id)?;
            native.shutdown()?;
            print_json(
                &serde_json::json!({"cleared":cleared,"native_abi_exercised":true,"driver_initialized":false}),
            )?;
        }
        Command::ProbeNativeWrite {
            config,
            device_id,
            key,
            input,
            encrypted,
        } => {
            let value = read_bounded(&input, 256 * 1024)?;
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let mut native = host.spawn()?;
            let written =
                native.probe_persistence_write(device_id, key.as_bytes(), &value, encrypted)?;
            let roundtrip = if written {
                let expected = if encrypted {
                    value.as_slice()
                } else {
                    &value[..value
                        .iter()
                        .position(|byte| *byte == 0)
                        .unwrap_or(value.len())]
                };
                Some(
                    native
                        .probe_persistence_read_encrypted_bytes(
                            device_id,
                            key.as_bytes(),
                            encrypted,
                        )?
                        .as_deref()
                        == Some(expected),
                )
            } else {
                None
            };
            native.shutdown()?;
            print_json(
                &serde_json::json!({"written":written,"input_bytes":value.len(),"roundtrip_match":roundtrip,"encrypted":encrypted,"native_abi_exercised":true,"driver_initialized":false}),
            )?;
            if roundtrip == Some(false) {
                return Err("Native Persistence write/read round trip mismatch".into());
            }
        }
        Command::ProbeNativeExecute {
            config,
            module,
            device_id,
            descriptor,
            input,
            events,
        } => {
            use std::io::Write;
            let digest = |bytes: &[u8]| -> Result<String> {
                let hash = c4_crypto::compute_hash(
                    c4_crypto::DigestAlgorithm::Sha256,
                    bytes,
                    c4_crypto::CryptoEncoding::Hex,
                    c4_crypto::CryptoLimits::default(),
                )?;
                Ok(std::str::from_utf8(&hash)?.to_owned())
            };
            let command_file = File::open(&input)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if command_file.metadata()?.permissions().mode() & 0o077 != 0 {
                    return Err(
                        "Native command input must be private (mode0600 or stricter)".into(),
                    );
                }
            }
            let mut input_bytes = Vec::new();
            command_file
                .take((4 << 20) + 1)
                .read_to_end(&mut input_bytes)?;
            if input_bytes.len() > 4 << 20 {
                return Err("Native command JSON input limit".into());
            }
            let command: c4_native::NativeCommand = serde_json::from_slice(&input_bytes)
                .map_err(|_| "Invalid explicit native command JSON input")?;
            let encoded_bytes = command.encoded_len()?;
            let xml = read_bounded(&descriptor, (1 << 20) - 4)?;
            let input_hash = digest(&input_bytes)?;
            let descriptor_hash = digest(&xml)?;
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            if !host.variable_manager {
                return Err("Native command profile requires variable_manager".into());
            }
            let mut output_options = std::fs::OpenOptions::new();
            output_options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                output_options.mode(0o600);
            }
            let mut private_output = output_options.open(&events)?;
            let registry = native_registry::registry();
            native_registry::set_project_items(&registry, [device_id])?;
            if module == "roomdevice.c4l" && host.project_database.is_none() {
                native_registry::set_protocol_fixture(&registry, Vec::new())?;
            }
            native_registry::set_project_loading(&registry, true)?;
            let (mut native, context) = host.spawn_in_registry(registry.clone())?;
            let mut factory = None;
            let mut initialized = None;
            let mut registration = None;
            let initialization = (|| -> Result<()> {
                factory = Some(native.load(&module)?);
                // Release after failed initialization still needs this guard.
                registration = Some(context.register(device_id)?);
                let attempt = native.probe_initialize_with_xml(device_id, &xml)?;
                let result = attempt.native_result;
                initialized = Some(attempt);
                if result != 0 {
                    return Err("Native Initialize returned a nonzero result".into());
                }
                native_registry::set_project_loading(&registry, false)?;
                Ok(())
            })();
            let initial_events = native.take_events();
            let mut native_result = None;
            let mut command_return = None;
            let mut private_error = None;
            let mut runtime_observations = Vec::new();
            let mut terminal_status = None;
            let mut release_events = Vec::new();
            let mut release_report = None;
            let mut release_error = None;
            let mut clean_release = false;
            match initialization {
                Ok(()) => {
                    match native_runtime::NativeRuntime::spawn(
                        native,
                        registration
                            .take()
                            .expect("native owner after successful initialization"),
                        native_runtime::DEFAULT_POLL_INTERVAL,
                    ) {
                        Ok(mut runtime) => {
                            let wait =
                                std::time::Duration::from_millis(host.operation_timeout_ms + 1000);
                            let result = runtime
                                .submit_command(command)
                                .and_then(|ticket| ticket.wait(wait));
                            match result {
                                Ok(report) => {
                                    native_result = Some(report.native_result);
                                    command_return = Some(report.return_bytes);
                                }
                                Err(error) => private_error = Some(error),
                            }
                            // A ticket wait deadline does not cancel or retry accepted
                            // work. The actor still owns the worker and Release.
                            if let Err(error) = runtime.shutdown(wait)
                                && private_error.is_none()
                            {
                                private_error = Some(error);
                            }
                            runtime_observations = runtime.take_events();
                            let status = runtime.status();
                            clean_release = status.cleanup_complete
                                && status.shutdown_error.is_none()
                                && status
                                    .shutdown_report
                                    .as_ref()
                                    .is_some_and(|r| r.release_remaining == Some(0));
                            if !clean_release && private_error.is_none() {
                                private_error =
                                    Some(status.shutdown_error.clone().unwrap_or_else(|| {
                                        "Native owner did not complete a zero-reference Release"
                                            .into()
                                    }));
                            }
                            terminal_status = Some(status);
                        }
                        Err(error) => private_error = Some(error),
                    }
                }
                Err(error) => {
                    private_error = Some(error.to_string());
                    let released = native.shutdown();
                    clean_release = released.is_ok()
                        && native
                            .shutdown_report()
                            .is_some_and(|report| report.release_remaining == Some(0));
                    release_error = released.err().map(|error| error.to_string());
                    release_events = native.take_events();
                    release_report = native.shutdown_report().cloned();
                }
            }
            let failed = private_error.is_some();
            let return_metadata = command_return
                .as_ref()
                .map(|bytes| -> Result<_> {
                    Ok(serde_json::json!({"bytes":bytes.len(),"sha256":digest(bytes)?}))
                })
                .transpose()?;
            let capture = serde_json::json!({"schema":1,"initial_events":initial_events,
                "runtime_observations":runtime_observations,"terminal_status":terminal_status,
                "release_events":release_events,"release_report":release_report,"release_error":release_error,
                "native_result":native_result,"return_bytes":command_return,"error":private_error});
            let capture_bytes = serde_json::to_vec(&capture)?;
            if capture_bytes.len() > 32 << 20 {
                return Err("Native command private receipt limit".into());
            }
            private_output.write_all(&capture_bytes)?;
            private_output.sync_all()?;
            let error_metadata = private_error
                .as_ref()
                .map(|error| -> Result<_> {
                    Ok(serde_json::json!({"bytes":error.len(),"sha256":digest(error.as_bytes())?}))
                })
                .transpose()?;
            print_json(
                &serde_json::json!({"schema":1,"factory":factory,"initialize":initialized,
                "input":{"bytes":input_bytes.len(),"sha256":input_hash,"encoded_bytes":encoded_bytes},
                "descriptor":{"bytes":xml.len(),"sha256":descriptor_hash},
                "native_result":native_result,"return_metadata":return_metadata,
                "error_metadata":error_metadata,"clean_release":clean_release,
                "private_receipts":{"path":events,"bytes":capture_bytes.len(),"sha256":digest(&capture_bytes)?},
                "lifecycle_ready":false,"command_recognized":null,"physical_device_delivery":false}),
            )?;
            if failed {
                return Err(
                    "Native command probe failed; see private receipts and reported hashes".into(),
                );
            }
        }
        Command::ProbeNativeInitialize {
            config,
            module,
            device_id,
            descriptor,
        } => {
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let registry = native_registry::registry();
            native_registry::set_project_items(&registry, [device_id])?;
            if module == "roomdevice.c4l" {
                native_registry::set_protocol_fixture(&registry, Vec::new())?;
            }
            let (mut native, context) = host.spawn_in_registry(registry)?;
            let factory = native.load(&module)?;
            let _registration = context.register(device_id)?;
            let attempt = native
                .probe_initialize_with_xml(device_id, &read_bounded(&descriptor, (1 << 20) - 4)?);
            // A failed diagnostic may have already terminated the worker. Do
            // not report a clean Release after such a failure.
            let released = native.shutdown().is_ok();
            match attempt {
                Ok(attempt) => print_json(
                    &serde_json::json!({"factory":factory,"initialize":attempt,"clean_release":released,"physical_device_delivery":false}),
                )?,
                Err(error) => {
                    print_json(
                        &serde_json::json!({"factory":factory,"initialize_error":error.to_string(),"lifecycle_ready":false,"clean_release":released,"physical_device_delivery":false}),
                    )?;
                    return Err("Native Initialize diagnostic did not complete; see reported service failure".into());
                }
            }
        }
        Command::InspectNative { config, module } => {
            let mut host: native_host::NativeHostConfig =
                serde_json::from_slice(&read_bounded(&config, 2 << 20)?)?;
            host.resolve(config.parent().unwrap_or_else(|| std::path::Path::new(".")));
            let mut native = host.spawn()?;
            let report = native.load(&module)?;
            let driver_type = native.get_driver_type();
            let released = native.shutdown();
            print_json(
                &serde_json::json!({"initialization":report,"driver_type":driver_type.as_ref().ok(),"driver_type_error":driver_type.as_ref().err().map(ToString::to_string),"clean_release":released.is_ok(),"release_error":released.as_ref().err().map(ToString::to_string),"physical_device_delivery":false}),
            )?;
            driver_type?;
            released?;
        }
        Command::RunDriver {
            path,
            device_id,
            command,
            params,
            worker,
            deadline_ms,
            legacy_aes_key,
            driver_lua_libraries,
            driver_pkcs12,
            driver_pkcs12_password,
            driver_state,
            reference_version,
        } => {
            let metadata = DriverPackage::load(&path, PackageLimits::default())?.metadata;
            let worker = worker.unwrap_or(std::env::current_exe()?.with_file_name(
                if metadata.script_jit {
                    "c4-driver-worker-jit"
                } else {
                    "c4-driver-worker"
                },
            ));
            let (mut runtime, initialization) = SupervisedDriver::spawn(
                worker,
                &path,
                RuntimeConfig {
                    device_id,
                    persistence_database: driver_state,
                    builtin_module_directories: driver_lua_libraries,
                    version_info: if reference_version {
                        c4_drivers::DriverVersionInfo::reference_profile()
                    } else {
                        c4_drivers::DriverVersionInfo::default()
                    },
                    encryption: if legacy_aes_key.is_some()
                        || driver_pkcs12.is_some()
                        || driver_pkcs12_password.is_some()
                    {
                        Some(c4_drivers::EncryptedDriverCredentials {
                            legacy_aes_key_path: legacy_aes_key,
                            pkcs12_path: driver_pkcs12,
                            pkcs12_password_path: driver_pkcs12_password,
                        })
                    } else {
                        None
                    },
                    ..Default::default()
                },
                WorkerLimits {
                    deadline: std::time::Duration::from_millis(deadline_ms),
                    ..Default::default()
                },
            )?;
            let mut responses = vec![("initialize".to_owned(), initialization)];
            for callback in ["OnDriverInit", "OnDriverLateInit"] {
                if !responses.last().expect("initial response").1.ok {
                    break;
                }
                responses.push((callback.into(), runtime.lifecycle(callback)?));
            }
            if responses.last().expect("response").1.ok
                && let Some(command) = command
            {
                responses.push((
                    "command".into(),
                    runtime.execute_command(&command, params.into_iter().collect())?,
                ));
            }
            let ok = responses.iter().all(|(_, r)| r.ok);
            print_json(
                &serde_json::json!({"responses":responses,"effects_delivered_to_devices":false}),
            )?;
            if !ok {
                return Err("driver execution failed; see captured response".into());
            }
        }
        Command::DecodeXml { path } => {
            print_json(&Message::parse_xml(
                &read_bounded(&path, 2 << 20)?,
                2 << 20,
            )?)?;
        }
        Command::DecodeProtobuf { path, kind } => {
            let bytes = read_bounded(&path, 2 << 20)?;
            match kind {
                ProtoKind::Message => print_json(&C4MessagePBuf::decode(&bytes, 2 << 20)?)?,
                ProtoKind::Response => print_json(&ResponsePBuf::decode(&bytes, 2 << 20)?)?,
                ProtoKind::Wire => print_json(&WireMessage::decode(&bytes, 2 << 20)?)?,
                ProtoKind::VariableChange => {
                    print_json(&discoveries::decode_variable_event(&bytes)?)?
                }
            }
        }
        Command::Schemas => {
            print_json(&c4_protobuf::manifest::schema_manifest()?)?;
        }
        Command::Capabilities => {
            print_json(
                &serde_json::json!({"reference_version": "3.3.3.660628-res", "full_compatibility": false,
                "commands": c4_protocol::commands::SUPPORTED_COMMANDS, "driver_host_apis": c4_drivers::SUPPORTED_APIS,
                "project_commands": controller::PROJECT_COMMANDS,
                "driver_commands": driver_manager::DRIVER_COMMANDS,
                "script_profiles": {"puc": "supervised Lua 5.1", "jit": "separate supervised LuaJIT worker", "encrypted": "schemes1/2 with explicitly provisioned private credentials"},
                "native_driver_host": {"architecture":"isolated i386/old GNU C++ ABI", "actual_factory_getter_release":true,"lifecycle_ready":false,"services":{"Director":[34,48,50,54,55,143],"Persistence":[3,6,7,8],"BindingManager":[4,5],"MIBManager":[7],"VariableManager":"bounded declaration registration","SystemEvents":"typed registration and queued ProjectLoaded","IGetItems":[5],"DriverManagerV2":[29],"Timers":"opt-in real native timers"},"descriptor_initialize":"explicit descriptor; original Room Initialize and Release verified; steady-state lifecycle incomplete","runtime_owner":"initialized instances with Director context poll independently of the controller lock; factory-only sessions never poll","late_initialize":"explicit opt-in actual callback26; required Project service remains incomplete","project_traversal":"retained native SQL-scan insertion order synchronized after committed hierarchy changes","state":"explicit read-only database; state_writes required for mutation; AES credentials explicit; NULL preserves existing native output","limits":["unrecovered slots fail explicitly","newly recovered settings/item/interface facets still require i386 runtime verification","nonempty automatic-binding match keys remain unsupported","cross-worker native object pointers remain unsupported","present protocol items require verified control tags"]},
                "native_explicit_commands":{"sdk_message":"genuine CCmdMessage and typed parameter writers","callback":17,"bounded_actor_queue":true,"private_cli_probe":"probe-native-command","native_result_is_command_recognition":false,"new_i386_runtime_verification":false,"network_send_to_device":"pending full UIRequest/legacy XML response/fallback integration"},
                "native_project_service":{"Director":[8],"Project":[58],"ISystemItem":[3,8],"runtime_verified":false,"state":"real retained type/parent indices and names; actual loaded control tags required; shared-item lifecycle must reload after committed snapshot changes"},
                "local_lua_routing":"synchronous same-instance/cross-worker SendToDevice and watched-variable callbacks, preserving active VM state and shared operation deadlines",
                "session_commands": c4_auth::SESSION_COMMANDS,
                "event_commands": event_session::EVENT_COMMANDS,
                "project_storage": "schema-v4 snapshots/copies, transactional variables/bindings, native empty initialization and bounded native XML projection import/export; full C4P/resources remain partial",
                "protobuf": "recovered 5 files/115 messages/7 enums; wrapper codecs implemented",
                "transport": "NUL-delimited TCP/Unix XML and JSON; optional TLS1.2/1.3 with verified optional client certificates and measured session gates",
                "runtime_conformance_against_original_director": {"complete": false,
                    "cases": ["112 stateless request/recovery exchanges", "70 variable exchanges and 2 committed-state checks", "77 generic item exchanges and 77 committed-state checks", "96 original library codec cases", "native Lua XML/JSON helper conversion"], "profile": "isolated Docker with rebuilt dependencies; incomplete driver/service initialization"},
                "positive_remote_authentication": true,
                "application_authentication": {"password": "explicit PBKDF2 database; authenticated with project lock", "certificate": "explicit product CA and RSA PKCS1 SHA256 signed challenge; optional full-chain PEM CRLs and opt-in live trust reload closing prior certificate sessions", "legacy_identity_store_migration": "explicit selected encrypted-user export migration only; original identity.db schema and activation policy remain unresolved"}, "event_delivery": "local variable lifecycle events35-38 with wildcard/runtime-admitted item filters and captured registration replacement/order; remote event allowlists and other families remain unsupported", "physical_device_delivery": false,
                "driver_variable_callbacks": "committed changes reach owning and watched Lua callbacks; foreign watched values are delivered synchronously; callback failure preserves committed state",
                "variable_event_codec": "typed OnVariableChangedDataPBuf retaining supported unknown fields plus captured XML/JSON event38 notifications",
                "raw_deflate": "bounded raw-stream helpers and CLI; Director replies separately use native per-request gzip header and sized binary body",
                "registry": "explicit SQLite path, ID-preserving updates and nonoverwriting XML merge",
                "system_mibs": c4_system::SUPPORTED_MIBS,
                "system_mib_effects": "bounded TCP service; default recording adapter plus opt-in UDP identification and Unix button-input adapter library",
                "discovery": "explicit addressed SDDP/SSDP UDP search, responder and expiring cache; no implicit device installation",
                "driver_io": "explicit per-device SQLite/files; allowlisted TCP/UDP/TLS and HTTP/HTTPS; opt-in TCP listeners and bounded TCP client objects; complete native network parity remains partial",
                "programming": "explicit service program JSON with startup/committed-variable triggers, named timers, real variable/driver effects, monotonic delays/waits/macros and durable checkpoints; native code_items mapping remains pending",
                "named_timers": {"actions":["start","stop","restart","reset","pause","resume"],"events":["started","stopped","expired","reset","paused","resumed"],"state_conditions":true,"checkpoint_recovery":"frozen monotonic downtime","native_agent_import":false},
                "service_packaging": "versioned JSON config validation, systemd unit, hash-checked release activation/rollback; Linux host qualification pending",
                "transport_configuration": "explicit primary/backup INI store with caller defaults",
                "two_phase_authentication": "standalone common-name codec/state machines and recovered SHA-256/Base64 name-proof provider; certificate trust and Director authorization remain separate",
                "offline_project_clear": "library orchestration with explicit paths, running/confirmation guards and caller initializer",
                "coverage_ledger": "docs/COMPATIBILITY.md"}),
            )?;
        }
        Command::Serve {
            auth,
            listen,
            max_clients,
            max_message_bytes,
            compression_threshold,
            unix_socket,
            working_project,
            reference_version,
            composer_config,
            tls_listen,
            tls_cert,
            tls_key,
            tls_client_ca,
            driver_config,
            driver_worker,
            driver_effects,
            program_config,
        } => {
            let limits = server::ServerLimits {
                max_clients,
                max_message_bytes,
                compression_threshold,
            };
            limits.validate()?;
            let _logging = logging::initialize()?;
            // Validate application trust and transport identities before any
            // driver can execute source or produce configured network effects.
            let composer = composer_config
                .as_deref()
                .map(composer_connectivity::ComposerConfig::load)
                .transpose()?;
            if let Some(composer) = &composer {
                composer.validate_listeners(listen, tls_listen)?;
            }
            let loaded_auth = auth.load_runtime()?;
            let tls = if let Some(address) = tls_listen {
                let cert = read_bounded(&tls_cert.expect("required cert"), 4 << 20)?;
                let key = zeroize::Zeroizing::new(read_bounded(
                    &tls_key.expect("required key"),
                    4 << 20,
                )?);
                let ca = read_bounded(&tls_client_ca.expect("required client CA"), 4 << 20)?;
                Some((
                    address,
                    c4_tls::TlsAcceptor::from_pem(&cert, &key, &ca, c4_tls::TlsLimits::default())?,
                ))
            } else {
                None
            };
            let mut state = c4_protocol::readonly::ReadOnlyState::default();
            if reference_version || composer.is_some() {
                state.versions = vec![c4_protocol::readonly::VersionInfo::reference_profile()];
            }
            if let Some(composer) = &composer {
                composer.apply_identity(&mut state);
            }
            let project_database = startup_project::prepare(working_project.as_deref())?;
            if let Some(composer) = &composer {
                composer.prepare_project(&project_database)?;
            }
            let mut controller =
                controller::Controller::with_working_project(&project_database, state)?;
            controller.composer_public_version = composer.is_some();
            if let Some(config) = &composer {
                controller.composer_certificate_pins = config.tls_client_certificate_sha256.iter()
                    .map(|pin| pin.to_ascii_lowercase()).collect();
            }
            if let Some(path) = program_config {
                controller.load_programs(&path)?;
            }
            if let Some(path) = driver_config {
                let specs = driver_manager::read_specs(&path)?;
                let worker = driver_worker
                    .unwrap_or(std::env::current_exe()?.with_file_name("c4-driver-worker"));
                let version = controller
                    .readonly
                    .versions
                    .first()
                    .map(|v| c4_drivers::DriverVersionInfo {
                        version: v.version.clone(),
                        buildtype: v.build_type.clone(),
                        builddate: v.build_date.clone(),
                        buildtime: v.build_time.clone(),
                    })
                    .unwrap_or_default();
                controller.drivers = driver_manager::DriverManager::load(
                    specs,
                    &worker,
                    driver_effects.as_deref(),
                    version,
                    &controller.project_item_ids()?,
                    Some(&project_database),
                    &controller.project_variable_values()?,
                )?;
                controller.flush_driver_feedback()?;
                logging::info(
                    "director.drivers",
                    &format!(
                        "loaded {} driver instances ({} supervised Lua, {} native factories)",
                        controller.drivers.lua_count() + controller.drivers.native_count(),
                        controller.drivers.lua_count(),
                        controller.drivers.native_count()
                    ),
                );
            } else if driver_effects.is_some() || driver_worker.is_some() {
                return Err("driver-worker/effects require driver-config".into());
            }
            server::serve(
                listen,
                unix_socket,
                limits,
                controller,
                tls,
                loaded_auth,
                composer.and_then(|config| config.discovery),
            )?;
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("director: {error}");
        std::process::exit(1);
    }
}
