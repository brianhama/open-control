//! Operator-facing access to codecs and registry persistence.
use crate::{Result, print_json, read_bounded};
use c4_project::registry::Registry;
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    net::SocketAddr,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Subcommand)]
pub enum RegistryCommand {
    /// Create a new registry at an explicit path; an existing file is refused.
    Init { path: PathBuf },
    /// Read a key without creating or modifying the database.
    Get { path: PathBuf, key: String },
    /// List entries in deterministic ID order using a read-only connection.
    List { path: PathBuf },
    /// Set a value in an existing, explicitly selected writable registry.
    Set {
        path: PathBuf,
        key: String,
        value: String,
    },
    /// Remove a key from an existing writable registry.
    Remove { path: PathBuf, key: String },
    /// Merge native-shaped XML, retaining existing keys and skipping empty pairs.
    Import { path: PathBuf, source: PathBuf },
}

pub fn registry(command: RegistryCommand) -> Result<()> {
    match command {
        RegistryCommand::Init { path } => {
            Registry::create(&path)?;
            print_json(&serde_json::json!({"created":path}))
        }
        RegistryCommand::Get { path, key } => {
            print_json(&Registry::open_read_only(path)?.entry(&key)?)
        }
        RegistryCommand::List { path } => print_json(&Registry::open_read_only(path)?.list()?),
        RegistryCommand::Set { path, key, value } => {
            print_json(&Registry::open_existing(path)?.set(&key, &value)?)
        }
        RegistryCommand::Remove { path, key } => {
            print_json(&serde_json::json!({"removed":Registry::open_existing(path)?.remove(&key)?}))
        }
        RegistryCommand::Import { path, source } => {
            let source = read_bounded(&source, 16 << 20)?;
            let xml = std::str::from_utf8(&source)?;
            print_json(&Registry::open_existing(path)?.import_xml(xml)?)
        }
    }
}

#[derive(Args)]
pub struct CompressionArgs {
    /// Input file, or - for standard input.
    pub input: PathBuf,
    /// New output file, or - for raw standard output. Existing files are refused.
    pub output: PathBuf,
    #[arg(long,default_value_t=16*1024*1024)]
    pub max_input_bytes: usize,
    #[arg(long,default_value_t=64*1024*1024)]
    pub max_output_bytes: usize,
}

pub fn compression(args: CompressionArgs, encode: bool) -> Result<()> {
    if args.max_input_bytes > 256 << 20 || args.max_output_bytes > 256 << 20 {
        return Err("compression CLI limits must not exceed 256 MiB".into());
    }
    let input = read_bounded(&args.input, args.max_input_bytes)?;
    let output = if encode {
        c4_protocol::compression::deflate_raw(&input, args.max_input_bytes, args.max_output_bytes)?
    } else {
        c4_protocol::compression::inflate_raw(&input, args.max_input_bytes, args.max_output_bytes)?
    };
    if args.output.as_os_str() == "-" {
        io::stdout().lock().write_all(&output)?;
    } else {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&args.output)?;
        file.write_all(&output)?;
        file.sync_all()?;
        print_json(
            &serde_json::json!({"output":args.output,"input_bytes":input.len(),"output_bytes":output.len(),"format":"raw_deflate"}),
        )?;
    }
    Ok(())
}

#[derive(Args)]
pub struct MibArgs {
    #[arg(long, default_value = "127.0.0.1:15116")]
    pub listen: SocketAddr,
    #[arg(long, default_value_t = 16)]
    pub max_clients: usize,
    #[arg(long, default_value_t = 65536)]
    pub max_message_bytes: usize,
    /// Advertise the legacy build instead of OpenControl's version.
    #[arg(long)]
    pub reference_version: bool,
    /// New private file for the final logical-effect report after shutdown.
    #[arg(long)]
    pub effects_report: Option<PathBuf>,
}

pub fn serve_mib(args: MibArgs) -> Result<()> {
    let mut report_file = args
        .effects_report
        .as_ref()
        .map(|path| {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
        })
        .transpose()?;
    let version = if args.reference_version {
        "3.3.3.660628-res"
    } else {
        env!("CARGO_PKG_VERSION")
    };
    let config = c4_system::ServerConfig {
        listen: args.listen,
        max_clients: args.max_clients,
        max_frame_bytes: args.max_message_bytes,
        ..Default::default()
    };
    let service = c4_system::SystemService::with_limit(version, args.max_message_bytes)?;
    let server =
        c4_system::SystemServer::bind(config, service, c4_system::RecordingAdapter::default())?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let signal = shutdown.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::SeqCst))?;
    eprintln!("MIB listening on {}", server.local_addr()?);
    let report = server.run(shutdown)?;
    let effects = server.with_adapter(|adapter| serde_json::to_value(adapter))??;
    let value =
        serde_json::json!({"server":report,"adapter":effects,"physical_device_delivery":false});
    if let Some(file) = report_file.as_mut() {
        serde_json::to_writer_pretty(&mut *file, &value)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    } else {
        print_json(&value)?;
    }
    Ok(())
}

/// JSON view for editing a variable-change event while retaining
/// opaque unknown wire fields, including unknown enum values.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariableEventDocument {
    pub event_type: i32,
    pub id_device: u32,
    pub id_variable: u32,
    pub r#type: i32,
    pub value: String,
    #[serde(default)]
    pub unknown_fields: Vec<c4_protocol::protobuf::Field>,
}
pub fn decode_variable_event(bytes: &[u8]) -> Result<VariableEventDocument> {
    let event = c4_protobuf::events::VariableChangeEvent::decode(bytes, 2 << 20)?;
    Ok(VariableEventDocument {
        event_type: event.message.event_type,
        id_device: event.message.id_device,
        id_variable: event.message.id_variable,
        r#type: event.message.r#type,
        value: event.message.value,
        unknown_fields: event.unknown_fields,
    })
}
pub fn encode_variable_event(input: PathBuf, output: PathBuf) -> Result<()> {
    let document: VariableEventDocument = serde_json::from_slice(&read_bounded(&input, 2 << 20)?)?;
    let event = c4_protobuf::events::VariableChangeEvent {
        message: c4_protobuf::pb::OnVariableChangedDataPBuf {
            event_type: document.event_type,
            id_device: document.id_device,
            id_variable: document.id_variable,
            r#type: document.r#type,
            value: document.value,
        },
        unknown_fields: document.unknown_fields,
    };
    let bytes = event.encode(2 << 20)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&output)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    print_json(&serde_json::json!({"output":output,"bytes":bytes.len()}))
}
