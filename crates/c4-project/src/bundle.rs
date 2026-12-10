//! Offline, integrity-checked copies of the three controller databases.
//!
//! This directory format is owned by OpenControl; it is not DirectorState XML or C4P.
//! Each SQLite backup is internally consistent and includes committed WAL data.
//! The caller must keep every writer stopped for the whole operation: three
//! independent SQLite backups do not form a cross-database transaction. The
//! mandatory process hook is checked repeatedly, but cannot exclude other
//! writers or replace operating-system process supervision.
//!
//! All source paths and the destination parent must be absolute and contain no
//! symbolic links or parent traversal. Sources must be distinct regular files.
//! Operations stage and validate everything before reserving a new destination
//! directory. Fixed-name files are installed without replacement; the manifest
//! is the final completion marker. A publication I/O failure can leave an
//! incomplete destination and is reported explicitly. Existing directories are
//! never merged or replaced. Callers must keep the destination parent quiescent
//! against external renames during publication.

use crate::Database;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use thiserror::Error;

const MANIFEST_NAME: &str = "manifest.c4bundle";
const DATABASE_NAMES: [&str; 3] = ["project.db", "state.db", "system.db"];
const MAX_MANIFEST_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectBundlePaths {
    pub project: PathBuf,
    pub state: PathBuf,
    pub system: PathBuf,
}

impl ProjectBundlePaths {
    fn sources(&self) -> [&Path; 3] {
        [&self.project, &self.state, &self.system]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BundleLimits {
    pub max_database_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for BundleLimits {
    fn default() -> Self {
        Self {
            max_database_bytes: 1024 * 1024 * 1024,
            max_total_bytes: 3 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DatabaseReceipt {
    /// One of the three fixed filenames, never a path supplied by a manifest.
    pub name: String,
    pub user_version: i64,
    pub application_id: i64,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BundleManifest {
    pub format_version: u32,
    pub databases: [DatabaseReceipt; 3],
}

#[derive(Debug, Error)]
pub enum BundleError {
    #[error("bundle file operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("bundle database validation failed: {0}")]
    Database(#[from] crate::Error),
    #[error("invalid project bundle: {0}")]
    Invalid(String),
    #[error("project bundle exceeds {kind} byte limit ({limit})")]
    Limit { kind: &'static str, limit: u64 },
    #[error("cannot copy a project bundle while Director is running")]
    DirectorRunning,
    #[error(
        "bundle publication failed at {destination}; inspect its completion manifest before use: {source}"
    )]
    Publication {
        destination: PathBuf,
        #[source]
        source: io::Error,
    },
}

pub type Result<T> = std::result::Result<T, BundleError>;

/// Export three explicit, offline source databases to a new directory.
///
/// The hook must answer whether Director is running; errors fail closed. Unknown
/// schemas, tables, storage types, triggers and indices remain in the SQLite
/// copies. No row data appears in the manifest. SHA-256 detects changed files;
/// this format has no signature and does not authenticate its source.
pub fn export_bundle(
    paths: &ProjectBundlePaths,
    destination: &Path,
    limits: BundleLimits,
    mut director_running: impl FnMut() -> io::Result<bool>,
) -> Result<BundleManifest> {
    check_stopped(&mut director_running)?;
    let parent = destination_parent(destination)?;
    validate_sources(paths)?;
    let staging = tempfile::Builder::new()
        .prefix(".c4-project-bundle-")
        .tempdir_in(&parent)?;
    let mut receipts = Vec::with_capacity(3);
    let mut total = 0u64;
    for (name, source) in DATABASE_NAMES.into_iter().zip(paths.sources()) {
        check_stopped(&mut director_running)?;
        // Recheck before each open. The caller's offline/quiescent contract also
        // excludes external pathname replacement between this check and open.
        checked_file(source)?;
        let database = Database::open_read_only(source)?;
        let (_, _, logical_bytes) = validate_database(&database, limits.max_database_bytes)?;
        // Reject known over-budget copies before allocating their staged files.
        // Account the actual exported size separately after SQLite finishes.
        let mut prospective_total = total;
        account_total(&mut prospective_total, logical_bytes, limits)?;
        let target = staging.path().join(name);
        database.export_copy(&target)?;
        let receipt = inspect_copy(&target, name, limits.max_database_bytes)?;
        account_total(&mut total, receipt.bytes, limits)?;
        receipts.push(receipt);
    }
    let manifest = BundleManifest {
        format_version: 1,
        databases: receipts.try_into().expect("three fixed database names"),
    };
    write_manifest(staging.path(), &manifest)?;
    check_stopped(&mut director_running)?;
    publish(staging.path(), destination, &parent)?;
    Ok(manifest)
}

/// Restore a completed bundle into a new working directory, retaining its
/// manifest. The original working files are never replaced. The caller can
/// select the new directory at the next controlled service start.
///
/// Restore copies the exact standalone database bytes into private staging,
/// then verifies their digests and SQLite integrity before publishing. It does
/// not let sibling WAL/journal files affect database interpretation. Unexpected
/// bundle entries, symlinks, changed content and malformed manifests fail.
pub fn restore_bundle(
    source: &Path,
    destination: &Path,
    limits: BundleLimits,
    mut director_running: impl FnMut() -> io::Result<bool>,
) -> Result<BundleManifest> {
    check_stopped(&mut director_running)?;
    checked_directory(source)?;
    let parent = destination_parent(destination)?;
    let expected: BTreeSet<_> = DATABASE_NAMES
        .into_iter()
        .chain([MANIFEST_NAME])
        .map(str::to_owned)
        .collect();
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| BundleError::Invalid("non-UTF-8 bundle filename".into()))?;
        if !expected.contains(&name) {
            return Err(BundleError::Invalid("unexpected bundle entry".into()));
        }
        checked_file(&entry.path())?;
        actual.insert(name);
    }
    if actual != expected {
        return Err(BundleError::Invalid("incomplete bundle directory".into()));
    }
    let manifest = read_manifest(&source.join(MANIFEST_NAME))?;
    let staging = tempfile::Builder::new()
        .prefix(".c4-project-restore-")
        .tempdir_in(&parent)?;
    let mut total = 0u64;
    for receipt in &manifest.databases {
        check_stopped(&mut director_running)?;
        account_total(&mut total, receipt.bytes, limits)?;
        if receipt.bytes > limits.max_database_bytes {
            return Err(BundleError::Limit {
                kind: "database",
                limit: limits.max_database_bytes,
            });
        }
        let original = source.join(&receipt.name);
        checked_file(&original)?;
        let target = staging.path().join(&receipt.name);
        copy_bounded(&original, &target, receipt.bytes)?;
        let copied = inspect_copy(&target, &receipt.name, limits.max_database_bytes)?;
        if &copied != receipt {
            return Err(BundleError::Invalid(
                "database content or metadata differs from its manifest".into(),
            ));
        }
    }
    write_manifest(staging.path(), &manifest)?;
    check_stopped(&mut director_running)?;
    publish(staging.path(), destination, &parent)?;
    Ok(manifest)
}

fn check_stopped(check: &mut impl FnMut() -> io::Result<bool>) -> Result<()> {
    if check()? {
        return Err(BundleError::DirectorRunning);
    }
    Ok(())
}

fn account_total(total: &mut u64, bytes: u64, limits: BundleLimits) -> Result<()> {
    *total = total.checked_add(bytes).ok_or(BundleError::Limit {
        kind: "total",
        limit: limits.max_total_bytes,
    })?;
    if *total > limits.max_total_bytes {
        return Err(BundleError::Limit {
            kind: "total",
            limit: limits.max_total_bytes,
        });
    }
    Ok(())
}

fn validate_database(database: &Database, max_bytes: u64) -> Result<(i64, i64, u64)> {
    let page_count: u64 = database
        .connection
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .map_err(crate::Error::from)?;
    let page_size: u64 = database
        .connection
        .pragma_query_value(None, "page_size", |row| row.get(0))
        .map_err(crate::Error::from)?;
    let logical_bytes = page_count
        .checked_mul(page_size)
        .ok_or(BundleError::Limit {
            kind: "database",
            limit: max_bytes,
        })?;
    if logical_bytes > max_bytes {
        return Err(BundleError::Limit {
            kind: "database",
            limit: max_bytes,
        });
    }
    let mut check = database
        .connection
        .prepare("PRAGMA quick_check(1)")
        .map_err(crate::Error::from)?;
    let mut rows = check.query([]).map_err(crate::Error::from)?;
    let mut good = false;
    while let Some(row) = rows.next().map_err(crate::Error::from)? {
        let value: String = row.get(0).map_err(crate::Error::from)?;
        if value != "ok" || good {
            return Err(BundleError::Invalid("SQLite integrity check failed".into()));
        }
        good = true;
    }
    if !good {
        return Err(BundleError::Invalid(
            "SQLite integrity check was empty".into(),
        ));
    }
    Ok((
        database
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(crate::Error::from)?,
        database
            .connection
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(crate::Error::from)?,
        logical_bytes,
    ))
}

fn inspect_copy(path: &Path, name: &str, max_bytes: u64) -> Result<DatabaseReceipt> {
    let bytes = checked_file(path)?.len();
    if bytes > max_bytes {
        return Err(BundleError::Limit {
            kind: "database",
            limit: max_bytes,
        });
    }
    let sha256 = digest_file(path, max_bytes)?;
    let database = Database::open_read_only(path)?;
    let (user_version, application_id, _) = validate_database(&database, max_bytes)?;
    Ok(DatabaseReceipt {
        name: name.into(),
        user_version,
        application_id,
        bytes,
        sha256,
    })
}

fn digest_file(path: &Path, max_bytes: u64) -> Result<String> {
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total = total.checked_add(n as u64).ok_or(BundleError::Limit {
            kind: "database",
            limit: max_bytes,
        })?;
        if total > max_bytes {
            return Err(BundleError::Limit {
                kind: "database",
                limit: max_bytes,
            });
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn copy_bounded(source: &Path, target: &Path, expected: u64) -> Result<()> {
    if checked_file(source)?.len() != expected {
        return Err(BundleError::Invalid(
            "database length differs from manifest".into(),
        ));
    }
    let mut input = File::open(source)?.take(expected.saturating_add(1));
    let mut output = create_private_file(target)?;
    let copied = io::copy(&mut input, &mut output)?;
    if copied != expected {
        return Err(BundleError::Invalid(
            "database changed while copying".into(),
        ));
    }
    output.sync_all()?;
    Ok(())
}

fn manifest_text(manifest: &BundleManifest) -> String {
    // The format identifier is stable across the OpenControl rename.
    let mut text = format!("c4-v2-project-bundle\t{}\n", manifest.format_version);
    for receipt in &manifest.databases {
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            receipt.name,
            receipt.user_version,
            receipt.application_id,
            receipt.bytes,
            receipt.sha256
        ));
    }
    text
}

fn write_manifest(directory: &Path, manifest: &BundleManifest) -> Result<()> {
    let mut output = create_private_file(&directory.join(MANIFEST_NAME))?;
    output.write_all(manifest_text(manifest).as_bytes())?;
    output.sync_all()?;
    Ok(())
}

fn read_manifest(path: &Path) -> Result<BundleManifest> {
    checked_file(path)?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(BundleError::Invalid("bundle manifest is too large".into()));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| BundleError::Invalid("bundle manifest must be UTF-8".into()))?;
    let mut lines = text.lines();
    if lines.next() != Some("c4-v2-project-bundle\t1") {
        return Err(BundleError::Invalid(
            "unsupported bundle manifest version".into(),
        ));
    }
    let mut receipts = Vec::with_capacity(3);
    for name in DATABASE_NAMES {
        let fields: Vec<_> = lines
            .next()
            .ok_or_else(|| BundleError::Invalid("incomplete bundle manifest".into()))?
            .split('\t')
            .collect();
        if fields.len() != 5 || fields[0] != name {
            return Err(BundleError::Invalid(
                "invalid bundle database identity/order".into(),
            ));
        }
        let invalid = || BundleError::Invalid("invalid bundle database metadata".into());
        let receipt = DatabaseReceipt {
            name: name.into(),
            user_version: fields[1].parse().map_err(|_| invalid())?,
            application_id: fields[2].parse().map_err(|_| invalid())?,
            bytes: fields[3].parse().map_err(|_| invalid())?,
            sha256: fields[4].into(),
        };
        if receipt.sha256.len() != 64
            || !receipt
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(invalid());
        }
        receipts.push(receipt);
    }
    if lines.next().is_some() {
        return Err(BundleError::Invalid(
            "unexpected bundle manifest fields".into(),
        ));
    }
    let manifest = BundleManifest {
        format_version: 1,
        databases: receipts.try_into().expect("three fixed database names"),
    };
    if manifest_text(&manifest) != text {
        return Err(BundleError::Invalid("noncanonical bundle manifest".into()));
    }
    Ok(manifest)
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn publish(staging: &Path, destination: &Path, parent: &Path) -> Result<()> {
    // mkdir is the no-clobber reservation: rename alone could replace an empty
    // existing directory. Hard links publish private staged files atomically
    // without replacement on the same filesystem.
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(destination)?;
    let install = || -> io::Result<()> {
        for name in DATABASE_NAMES {
            fs::hard_link(staging.join(name), destination.join(name))?;
        }
        File::open(destination)?.sync_all()?;
        fs::hard_link(staging.join(MANIFEST_NAME), destination.join(MANIFEST_NAME))?;
        File::open(destination)?.sync_all()?;
        File::open(parent)?.sync_all()?;
        Ok(())
    };
    install().map_err(|source| BundleError::Publication {
        destination: destination.to_owned(),
        source,
    })
}

fn destination_parent(destination: &Path) -> Result<PathBuf> {
    normalized_absolute(destination)?;
    let parent = destination
        .parent()
        .ok_or_else(|| BundleError::Invalid("destination has no parent".into()))?;
    checked_directory(parent)?;
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(BundleError::Invalid("destination already exists".into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(parent.to_owned()),
        Err(error) => Err(error.into()),
    }
}

fn validate_sources(paths: &ProjectBundlePaths) -> Result<()> {
    let mut identities = BTreeSet::new();
    for path in paths.sources() {
        let metadata = checked_file(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if !identities.insert((metadata.dev(), metadata.ino())) {
                return Err(BundleError::Invalid(
                    "source databases must be distinct files".into(),
                ));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (&metadata, &mut identities);
            return Err(BundleError::Invalid(
                "bundle source identity checks require Unix".into(),
            ));
        }
    }
    Ok(())
}

fn normalized_absolute(path: &Path) -> Result<()> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(BundleError::Invalid(
            "bundle paths must be absolute named paths".into(),
        ));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(BundleError::Invalid(
            "parent traversal is not allowed in bundle paths".into(),
        ));
    }
    Ok(())
}

fn checked_path(path: &Path) -> Result<Metadata> {
    normalized_absolute(path)?;
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&prefix)?;
        if metadata.file_type().is_symlink() {
            return Err(BundleError::Invalid(
                "symbolic links are not allowed in bundle paths".into(),
            ));
        }
        if prefix == path {
            return Ok(metadata);
        }
        if !metadata.is_dir() {
            return Err(BundleError::Invalid(
                "bundle path parent is not a directory".into(),
            ));
        }
    }
    Err(BundleError::Invalid("bundle path has no target".into()))
}

fn checked_file(path: &Path) -> Result<Metadata> {
    let metadata = checked_path(path)?;
    if !metadata.is_file() {
        return Err(BundleError::Invalid(
            "bundle source is not a regular file".into(),
        ));
    }
    Ok(metadata)
}

fn checked_directory(path: &Path) -> Result<()> {
    if !checked_path(path)?.is_dir() {
        return Err(BundleError::Invalid(
            "bundle path is not a directory".into(),
        ));
    }
    Ok(())
}
