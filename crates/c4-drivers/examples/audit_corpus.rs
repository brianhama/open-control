use c4_drivers::{DriverPackage, PackageError, PackageLimits, Script};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    error::Error,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
struct Entry {
    path: String,
    format: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    jit_requested: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_kind: Option<&'static str>,
}

#[derive(Serialize)]
struct Report {
    schema_version: u32,
    scope: [&'static str; 2],
    limitations: [&'static str; 3],
    attempted: usize,
    successful: usize,
    failed: usize,
    formats: BTreeMap<&'static str, usize>,
    script_classifications: BTreeMap<&'static str, usize>,
    jit_requested: usize,
    error_classifications: BTreeMap<&'static str, usize>,
    entries: Vec<Entry>,
}

fn error_kind(error: &PackageError) -> &'static str {
    match error {
        PackageError::Io(_) => "io",
        PackageError::Zip(_) => "zip",
        PackageError::Utf8 => "manifest_or_script_utf8",
        PackageError::Xml(_) => "xml",
        PackageError::Limit(_) => "resource_limit",
        PackageError::UnsafePath(_) => "unsafe_archive_path",
        PackageError::Duplicate(_) => "duplicate_archive_path",
        PackageError::MissingManifest => "missing_manifest",
        PackageError::MissingScript(_) => "missing_script",
        PackageError::EncryptedZip => "encrypted_zip",
        PackageError::InvalidArchive(_) => "archive_integrity",
    }
}

fn paths(root: &Path, relative: &str, extension: &str) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(root.join(relative))? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok(paths)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or("usage: audit_corpus BACKUP_ROOT OUTPUT_JSON")?,
    );
    let output = PathBuf::from(
        args.next()
            .ok_or("usage: audit_corpus BACKUP_ROOT OUTPUT_JSON")?,
    );
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let scope = ["deb/opt/control4/var/drivers/c4i", "device/www/c4z"];
    let mut report = Report {
        schema_version: 1,
        scope,
        limitations: [
            "Package loading only; no Lua, native driver or physical device execution.",
            "Top-level C4I and C4Z files in the stated directories only; no global completeness claim.",
            "Native C4L execution is a separate unsupported ABI workstream.",
        ],
        attempted: 0,
        successful: 0,
        failed: 0,
        formats: BTreeMap::new(),
        script_classifications: BTreeMap::new(),
        jit_requested: 0,
        error_classifications: BTreeMap::new(),
        entries: Vec::new(),
    };
    for (directory, extension, format) in [(scope[0], "c4i", "c4i"), (scope[1], "c4z", "c4z")] {
        for path in paths(&root, directory, extension)? {
            report.attempted += 1;
            *report.formats.entry(format).or_default() += 1;
            let relative = path.strip_prefix(&root)?.to_string_lossy().into_owned();
            match DriverPackage::load(&path, PackageLimits::default()) {
                Ok(package) => {
                    let classification = match package.script {
                        Script::None => "none",
                        Script::Embedded(_) => "embedded_plaintext",
                        Script::File { .. } => "file_plaintext",
                        Script::Encrypted { .. } => "encrypted",
                    };
                    report.successful += 1;
                    *report
                        .script_classifications
                        .entry(classification)
                        .or_default() += 1;
                    report.jit_requested += usize::from(package.metadata.script_jit);
                    report.entries.push(Entry {
                        path: relative,
                        format,
                        status: "loaded",
                        script: Some(classification),
                        jit_requested: Some(package.metadata.script_jit),
                        error_kind: None,
                    });
                }
                Err(error) => {
                    report.failed += 1;
                    let kind = error_kind(&error);
                    *report.error_classifications.entry(kind).or_default() += 1;
                    // Only the source-relative filename and sanitized category
                    // are printed. Parser diagnostics can contain source text.
                    eprintln!("{relative}: {kind}");
                    report.entries.push(Entry {
                        path: relative,
                        format,
                        status: "error",
                        script: None,
                        jit_requested: None,
                        error_kind: Some(kind),
                    });
                }
            }
        }
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    println!(
        "{} attempted; {} loaded; {} failed",
        report.attempted, report.successful, report.failed
    );
    Ok(())
}
