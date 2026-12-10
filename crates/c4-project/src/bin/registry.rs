//! Rust counterpart of the Control4 registry utility. See ../../REGISTRY.md.
use c4_project::{
    DEFAULT_REGISTRY_IMPORT_PATH, DEFAULT_REGISTRY_PATH, Registry, registry::RegistryImportEvent,
};
use clap::{CommandFactory, Parser, Subcommand};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Parser)]
#[command(
    name = "registry",
    about = "Read and update the Control4 SQLite registry"
)]
struct Cli {
    /// The registry file to use. A missing file is initialized on first use.
    #[arg(short, long, global = true, default_value = DEFAULT_REGISTRY_PATH)]
    file: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Retrieves and displays a key and its value.
    Get {
        #[arg(short, long, allow_hyphen_values = true)]
        key: String,
    },
    /// Import values from an XML file, retaining existing keys.
    Import {
        #[arg(short, long, default_value = DEFAULT_REGISTRY_IMPORT_PATH)]
        source: PathBuf,
        #[arg(short, long)]
        verbose: bool,
    },
    /// Lists all keys and values stored in the registry.
    List,
    /// Removes a key and its value.
    Remove {
        #[arg(short, long, allow_hyphen_values = true)]
        key: String,
    },
    /// Sets the value of a key.
    Set {
        #[arg(short, long, allow_hyphen_values = true, value_parser = nonempty_key)]
        key: String,
        #[arg(short, long, allow_hyphen_values = true)]
        value: String,
    },
}

fn nonempty_key(key: &str) -> std::result::Result<String, String> {
    if key.is_empty() {
        Err("registry key must not be empty".into())
    } else {
        Ok(key.into())
    }
}

fn main() -> ExitCode {

    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            return ExitCode::FAILURE;
        }
    };
    let Some(command) = cli.command else {
        let _ = Cli::command().print_long_help();
        println!();
        return ExitCode::FAILURE;
    };
    let stdout = io::stdout();
    let mut output = stdout.lock();
    match execute(&cli.file, command, &mut output).and_then(|()| Ok(output.flush()?)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}

fn open_registry(path: &Path) -> c4_project::Result<Registry> {
    match fs::symlink_metadata(path) {
        Ok(_) => Registry::open_existing(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match Registry::create(path) {
                // Another process may have published the database first.
                Err(c4_project::Error::Io(error))
                    if error.kind() == io::ErrorKind::AlreadyExists =>
                {
                    Registry::open_existing(path)
                }
                result => result,
            }
        }
        Err(error) => Err(error.into()),
    }
}

fn execute(path: &Path, command: Command, output: &mut impl Write) -> Result<()> {
    match command {
        Command::Get { key } => {
            let registry = open_registry(path)?;
            // Native get returns an empty string for a missing key.
            let value = registry.get(&key)?.unwrap_or_default();
            print_table(output, &[(key, value)])?;
        }
        Command::List => {
            let registry = open_registry(path)?;
            let rows = registry
                .list()?
                .into_iter()
                .map(|entry| (entry.key, entry.value.unwrap_or_default()))
                .collect::<Vec<_>>();
            print_table(output, &rows)?;
        }
        Command::Set { key, value } => {
            open_registry(path)?.set(&key, &value)?;
        }
        Command::Remove { key } => {
            open_registry(path)?.remove(&key)?;
        }
        Command::Import { source, verbose } => {
            // Parse before opening/creating the destination, as in native import.
            let xml = read_xml(&source)?;
            roxmltree::Document::parse(&xml)
                .map_err(|_| format!("could not parse source file: {}", source.display()))?;
            let mut registry = open_registry(path)?;
            if verbose {
                for event in registry.import_xml_report(&xml)?.events {
                    match event {
                        RegistryImportEvent::Imported { key, value } => {
                            writeln!(output, "importing \"{key}\" as \"{value}\"")?
                        }
                        RegistryImportEvent::SkippedExisting { key } => {
                            writeln!(output, "\"{key}\" already exists -- skipping")?
                        }
                    }
                }
            } else {
                registry.import_xml(&xml)?;
            }
        }
    }
    Ok(())
}

fn read_xml(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_IMPORT_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| format!("could not parse source file: {}", path.display()))?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err("registry import exceeds the 16 MiB limit".into());
    }
    String::from_utf8(bytes)
        .map_err(|_| format!("could not parse source file: {}", path.display()).into())
}

/// Native formatter uses byte lengths, centered headers, left-aligned data,
/// dash separators and a tab after *each* column (including the last).
fn print_table(output: &mut impl Write, rows: &[(String, String)]) -> io::Result<()> {
    let widths = rows.iter().fold([3, 5], |widths, (key, value)| {
        [widths[0].max(key.len()), widths[1].max(value.len())]
    });
    for (header, width) in ["key", "value"].into_iter().zip(widths) {
        let extra = width - header.len();
        if extra == 0 {
            write!(output, "{header}\t")?;
        } else {
            // std::setw(n) << " " still emits one space when n == 0.
            let left = (extra / 2).max(1);
            let right = (extra - extra / 2).max(1);
            write!(
                output,
                "{}{header}{}\t",
                " ".repeat(left),
                " ".repeat(right)
            )?;
        }
    }
    writeln!(output)?;
    writeln!(
        output,
        "{}\t{}\t",
        "-".repeat(widths[0]),
        "-".repeat(widths[1])
    )?;
    for (key, value) in rows {
        writeln!(
            output,
            "{}{}\t{}{}\t",
            key,
            " ".repeat(widths[0] - key.len()),
            value,
            " ".repeat(widths[1] - value.len())
        )?;
    }
    Ok(())
}
