//! Database management shared by `dman` and `director dman`.
#![forbid(unsafe_code)]

mod config;
pub mod listing;
mod live;
mod mutation;
mod project;

use clap::{Args as ClapArgs, Subcommand};
use config::Config;
use listing::{Filters, Table};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, ClapArgs)]
pub struct Args {
    /// Read state-dir/socket-path from native DirectorConfig.xml.
    #[arg(short = 'c', long)]
    pub config_file: Option<PathBuf>,
    /// Working database directory (default: current directory).
    #[arg(long, global = true)]
    pub state_dir: Option<PathBuf>,
    /// Explicit Director Unix socket (default: STATE_DIR/director.socket).
    #[arg(long, global = true)]
    pub socket_path: Option<PathBuf>,
    /// Assert all local and remote writers of the selected databases are stopped.
    #[arg(long, global = true)]
    pub offline_confirmed: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inspect agent entries; native library discovery remains unsupported.
    Agents {
        #[command(subcommand)]
        command: AgentCommand,
    },
    /// List persisted bound connections.
    Bindings {
        #[command(subcommand)]
        command: ListCommand,
    },
    /// List event code items using event row identities.
    Events {
        #[command(subcommand)]
        command: ListCommand,
    },
    /// List persisted network bindings.
    #[command(name = "nb", visible_alias = "networkbindings")]
    NetworkBindings {
        #[command(subcommand)]
        command: ListCommand,
    },
    /// Inspect persisted variables (runtime system values require --live).
    #[command(visible_alias = "vars")]
    Variables {
        #[command(subcommand)]
        command: VariableCommand,
    },
    /// Inspect, initialize, transfer and edit offline working projects.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Query diagnostics from an explicitly selected running Director.
    #[command(name = "diag", visible_alias = "diagnostics")]
    Diagnostics {
        #[command(subcommand)]
        command: DiagnosticCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ListCommand {
    List(Filters),
}

#[derive(Debug, Subcommand)]
pub enum AgentCommand {
    List(Box<Filters>),
    /// Native GetAgentName discovery is not available in this Rust build.
    #[command(visible_alias = "init")]
    Initialize {
        #[arg(short, long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum VariableCommand {
    List {
        #[command(flatten)]
        filters: Filters,
        /// Retrieve live variables over the configured Unix socket.
        #[arg(long)]
        live: bool,
    },
}

#[derive(Debug, ClapArgs)]
pub struct Selection {
    #[arg(
        short = 'i',
        long,
        required_unless_present = "file",
        conflicts_with = "file"
    )]
    pub item: Option<i64>,
    #[arg(short = 'f', long, required_unless_present = "item")]
    pub file: Option<String>,
    /// Skip the interactive confirmation prompt.
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    List(Filters),
    /// Initialize missing native databases; refuses unknown existing schemas.
    #[command(visible_alias = "init")]
    Initialize,
    /// Remove project/state/identity, then recreate project/state; preserve system.
    Clear {
        #[arg(short, long)]
        quiet: bool,
    },
    Enable(Selection),
    Disable(Selection),
    /// Remove a device/agent subtree and its persisted state while Director is stopped.
    Remove {
        #[arg(short = 'i', long)]
        item: i64,
        #[arg(short, long)]
        quiet: bool,
    },
    /// Export the supported native currentstate XML projection to a new file.
    Export {
        #[arg(short, long)]
        file: PathBuf,
    },
    /// Import supported XML/C4P into a new state directory.
    Import {
        #[arg(short, long)]
        file: PathBuf,
        /// Recognized for compatibility; in-place import is explicitly refused.
        #[arg(short, long)]
        coerce: bool,
    },
    /// Compare XML structure, ignoring attribute order and formatting whitespace.
    Diff {
        #[arg(required = true, num_args = 2)]
        files: Vec<PathBuf>,
    },
    /// Local SQLite integrity and foreign-key checks (not native ValidateDB RPC).
    Check,
}

#[derive(Debug, Subcommand)]
pub enum DiagnosticCommand {
    #[command(visible_alias = "connections")]
    Conn,
    Servers,
    Timers,
    Memory {
        #[arg(short, long)]
        director: bool,
    },
    #[command(name = "validatedb")]
    ValidateDb,
}

pub fn run(args: Args) -> Result<()> {
    let config = Config::load(
        args.config_file.as_deref(),
        args.state_dir.as_deref(),
        args.socket_path.as_deref(),
    )?;
    let value = match args.command {
        Command::Agents { command: AgentCommand::List(filters) } => listing::list(&config.system(), Table::Agents, &filters)?,
        Command::Agents { command: AgentCommand::Initialize { .. } } => return Err("agents initialize requires the native i386 GetAgentName library ABI; discovery is not implemented and the agents table was not changed".into()),
        Command::Bindings { command: ListCommand::List(filters) } => listing::list(&config.project(), Table::Bindings, &filters)?,
        Command::Events { command: ListCommand::List(filters) } => listing::list(&config.project(), Table::Events, &filters)?,
        Command::NetworkBindings { command: ListCommand::List(filters) } => listing::list(&config.project(), Table::NetworkBindings, &filters)?,
        Command::Variables { command: VariableCommand::List { filters, live: false } } => listing::list(&config.project(), Table::Variables, &filters)?,
        Command::Variables { command: VariableCommand::List { filters, live: true } } => live_variables(&config, &filters)?,
        Command::Diagnostics { command } => {
            let method = match command {
                DiagnosticCommand::Conn => "GetNetworkConnections",
                DiagnosticCommand::Servers => "GetNetworkServers",
                DiagnosticCommand::Timers => "GetTimers",
                DiagnosticCommand::Memory { director: true } => "GetDirectorMemoryUsage",
                DiagnosticCommand::Memory { director: false } => "GetDeviceMemoryUsage",
                DiagnosticCommand::ValidateDb => "ValidateDB",
            };
            live::request(&config.socket, method, &[])?
        },
        Command::Project { command } => run_project(&config, args.offline_confirmed, command)?,
    };
    let stdout = io::stdout();
    let mut out = stdout.lock();
    serde_json::to_writer_pretty(&mut out, &value)?;
    writeln!(out)?;
    Ok(())
}

fn run_project(config: &Config, offline: bool, command: ProjectCommand) -> Result<Value> {
    match command {
        ProjectCommand::List(filters) => {
            return listing::list(&config.project(), Table::Project, &filters);
        }
        ProjectCommand::Diff { files } => return project::diff(&files[0], &files[1]),
        ProjectCommand::Check => return project::check(config),
        _ => {}
    }
    config.require_offline(offline)?;
    match command {
        ProjectCommand::Initialize => project::initialize(config),
        ProjectCommand::Clear { quiet } => {
            if !confirm(
                quiet,
                &format!(
                    "Clear project/state/identity in {}?",
                    config.state_dir.display()
                ),
            )? {
                return Ok(json!({"changed":false,"reason":"confirmation declined"}));
            }
            config.require_offline(offline)?;
            project::clear(config)
        }
        ProjectCommand::Enable(selection) => change_enabled(config, offline, selection, true),
        ProjectCommand::Disable(selection) => change_enabled(config, offline, selection, false),
        ProjectCommand::Remove { item, quiet } => {
            if !confirm(
                quiet,
                &format!(
                    "Remove folder subtree {item} from {}?",
                    config.project().display()
                ),
            )? {
                return Ok(json!({"changed":false,"reason":"confirmation declined"}));
            }
            config.require_offline(offline)?;
            mutation::remove(&config.project(), &config.state(), item)
        }
        ProjectCommand::Export { file } => project::export(config, &file),
        ProjectCommand::Import { file, coerce } => project::import(config, &file, coerce),
        _ => unreachable!(),
    }
}

fn change_enabled(
    config: &Config,
    offline: bool,
    selection: Selection,
    enabled: bool,
) -> Result<Value> {
    if !confirm(
        selection.quiet,
        &format!(
            "Set enabled={enabled} for item {:?} / driver {:?} in {}?",
            selection.item,
            selection.file,
            config.project().display()
        ),
    )? {
        return Ok(json!({"changed":false,"reason":"confirmation declined"}));
    }
    config.require_offline(offline)?;
    mutation::set_enabled(
        &config.project(),
        selection.item,
        selection.file.as_deref(),
        enabled,
    )
}

fn confirm(quiet: bool, question: &str) -> Result<bool> {
    if quiet {
        return Ok(true);
    }
    eprint!("{question} [y/N] ");
    io::stderr().flush()?;
    let mut input = String::new();
    use std::io::BufRead;
    io::BufReader::new(io::stdin().lock().take(1024)).read_line(&mut input)?;
    Ok(matches!(
        input.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn live_variables(config: &Config, filters: &Filters) -> Result<Value> {
    // Persisted filters have different semantics from runtime XML. Reject
    // unsupported combinations rather than return silently unfiltered data.
    if filters.binding.is_some()
        || filters.device.is_some()
        || filters.event.is_some()
        || filters.name.is_some()
        || filters.file.is_some()
        || filters.parent.is_some()
        || filters.kind.is_some()
        || filters.disabled
        || filters.readonly
        || filters.description.is_some()
        || filters.value.is_some()
    {
        return Err(
            "live variable queries support --item, --variable and --all/--system/--user only"
                .into(),
        );
    }
    if filters.system {
        return Err("system-only live filtering is not recovered; use --all --live to retrieve the complete response".into());
    }
    if filters.variable.is_some() && filters.item.is_none() {
        return Err("--variable requires --item for a live query".into());
    }
    let item = filters.item.map(|v| v.to_string());
    let variable = filters.variable.map(|v| v.to_string());
    let mut parameters = Vec::new();
    let method = if let Some(item) = item.as_deref() {
        parameters.push(("iddevice", item));
        if let Some(variable) = variable.as_deref() {
            parameters.push(("idvariable", variable));
            "GetVariable"
        } else {
            "GetVariablesByDevice"
        }
    } else {
        parameters.push(("useronly", if filters.all { "0" } else { "1" }));
        "GetVariables"
    };
    live::request(&config.socket, method, &parameters)
}

pub(crate) fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(format!("{} exceeds {limit} bytes", path.display()).into());
    }
    Ok(bytes)
}
