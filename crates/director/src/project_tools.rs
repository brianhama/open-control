//! Offline, lossless multi-database transfers. The format is OpenControl's own
//! checked bundle, separate from native DirectorState XML and Composer C4P.
use c4_project::bundle::{BundleLimits, ProjectBundlePaths, export_bundle, restore_bundle};
use clap::Subcommand;
use std::{io, path::PathBuf};

#[derive(Subcommand)]
pub enum ProjectCommand {

    InitializeNative {
        destination: PathBuf,
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
    /// Import the supported native currentstate XML projection into a new directory.
    ImportNativeXml {
        input: PathBuf,
        destination: PathBuf,
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
    /// Import the verified single-project.xml C4P ZIP profile into a new directory.
    ImportNativeC4p {
        input: PathBuf,
        destination: PathBuf,
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
    /// Export the supported native XML projection to a new private file.
    ExportNativeXml {
        project: PathBuf,
        state: PathBuf,
        system: PathBuf,
        output: PathBuf,
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
    /// Export all three stopped controller databases into a new checked bundle.
    ExportBundle {
        project: PathBuf,
        state: PathBuf,
        system: PathBuf,
        destination: PathBuf,
        /// Confirm every writer, including writers on other hosts, is stopped.
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
    /// Validate and restore a checked bundle into a new directory; refuses overwrites.
    RestoreBundle {
        source: PathBuf,
        destination: PathBuf,
        /// Confirm every writer, including writers on other hosts, is stopped.
        #[arg(long, required = true)]
        offline_confirmed: bool,
    },
}

pub fn run(command: ProjectCommand) -> crate::Result<()> {
    let manifest = match command {
        ProjectCommand::InitializeNative {
            destination,
            offline_confirmed,
        } => {
            require_confirmation(offline_confirmed)?;
            return crate::print_json(&c4_project::initialize::create_native_profile(
                new_destination(destination)?,
            )?);
        }
        ProjectCommand::ImportNativeXml {
            input,
            destination,
            offline_confirmed,
        } => {
            require_confirmation(offline_confirmed)?;
            let limits = c4_project::native_xml::NativeXmlLimits::default();
            let bytes = crate::read_bounded(&input, limits.max_bytes)?;
            let xml = std::str::from_utf8(&bytes).map_err(|_| "native XML input must be UTF-8")?;
            return crate::print_json(&c4_project::native_xml::import_native_xml(
                xml,
                new_destination(destination)?,
                limits,
            )?);
        }
        ProjectCommand::ImportNativeC4p {
            input,
            destination,
            offline_confirmed,
        } => {
            require_confirmation(offline_confirmed)?;
            let limits = c4_project::native_xml::NativeXmlLimits::default();
            let bytes = crate::read_bounded(&input, limits.max_bytes)?;
            return crate::print_json(&c4_project::native_xml::import_native_c4p(
                &bytes,
                new_destination(destination)?,
                limits,
            )?);
        }
        ProjectCommand::ExportNativeXml {
            project,
            state,
            system,
            output,
            offline_confirmed,
        } => {
            use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
            require_confirmation(offline_confirmed)?;
            let exported = c4_project::native_xml_export::export_native_xml(
                &ProjectBundlePaths {
                    project: project.canonicalize()?,
                    state: state.canonicalize()?,
                    system: system.canonicalize()?,
                },
                c4_project::native_xml::NativeXmlLimits::default(),
            )?;
            let bytes = exported.xml.as_bytes();
            let hash = c4_crypto::compute_hash(
                c4_crypto::DigestAlgorithm::Sha256,
                bytes,
                c4_crypto::CryptoEncoding::Hex,
                c4_crypto::CryptoLimits::default(),
            )?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&output)?;
            if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
                drop(file);
                let _ = std::fs::remove_file(&output);
                return Err(error.into());
            }
            return crate::print_json(&serde_json::json!({"written_to": output,
                "reference_profile":exported.reference_profile,"items":exported.items,
                "bytes":bytes.len(),"sha256":std::str::from_utf8(&hash)?}));
        }
        ProjectCommand::ExportBundle {
            project,
            state,
            system,
            destination,
            offline_confirmed,
        } => {
            require_confirmation(offline_confirmed)?;
            export_bundle(
                &ProjectBundlePaths {
                    project: project.canonicalize()?,
                    state: state.canonicalize()?,
                    system: system.canonicalize()?,
                },
                &new_destination(destination)?,
                BundleLimits::default(),
                || Ok(!offline_confirmed),
            )?
        }
        ProjectCommand::RestoreBundle {
            source,
            destination,
            offline_confirmed,
        } => {
            require_confirmation(offline_confirmed)?;
            restore_bundle(
                &source.canonicalize()?,
                &new_destination(destination)?,
                BundleLimits::default(),
                || Ok(!offline_confirmed),
            )?
        }
    };
    crate::print_json(&manifest)
}

fn new_destination(path: PathBuf) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "destination requires a new directory name",
        )
    })?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    Ok(parent.canonicalize()?.join(name))
}

fn require_confirmation(confirmed: bool) -> io::Result<()> {
    if confirmed {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "all database writers must be stopped and --offline-confirmed supplied",
        ))
    }
}
