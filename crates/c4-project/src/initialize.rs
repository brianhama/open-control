//! Database profile initialization.
//!
//! New databases are created at caller-selected paths. Existing
//! controller files are never opened for writing or migrated. The source SQL
//! defines tables, indexes, trigger text and schema versions; page
//! layout, SQLite version, durability settings and publication are local policy.
//!
//! Full profiles build and check all three databases in private staging. An
//! exclusive directory creation reserves the output without replacing an existing empty
//! directory. Fixed-name hard links publish databases without replacement, and
//! an OpenControl completion marker is installed last. A publication I/O failure can
//! leave a partial output and returns its published-file receipt. This is not
//! one atomic transaction across the three databases or a claim of power-loss
//! recovery. The caller must keep the output parent quiescent against external
//! renames and must not select this directory as live state until completion.

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use thiserror::Error;

pub const REFERENCE_PROFILE: &str = "3.3.3.660628-res";
pub const COMPLETION_MARKER: &str = "initialized.c4profile";
const DATABASES: [(&str, &str, i64, usize); 3] = [
    (
        "project.db",
        include_str!("schema/native_3_3_3/project.sql"),
        4,
        9,
    ),
    (
        "state.db",
        include_str!("schema/native_3_3_3/state.sql"),
        0,
        2,
    ),
    (
        "system.db",
        include_str!("schema/native_3_3_3/system.sql"),
        0,
        2,
    ),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NativeProfilePaths {
    pub project: PathBuf,
    pub state: PathBuf,
    pub system: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InitializedDatabase {
    pub name: String,
    pub user_version: i64,
    pub application_id: i64,
    pub tables: usize,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InitializedProfile {
    pub reference_profile: String,
    pub directory: PathBuf,
    pub paths: NativeProfilePaths,
    pub databases: [InitializedDatabase; 3],
    pub completion_marker: PathBuf,
}

#[derive(Debug, Error)]
pub enum InitializationError {
    #[error("native profile file operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("native profile database operation failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid native profile destination: {0}")]
    Invalid(&'static str),
    #[error(
        "profile publication failed at {directory}; inspect its completion marker before use: {source}"
    )]
    Publication {
        directory: PathBuf,
        /// Names successfully linked before the error, including the marker if
        /// a final directory-sync operation failed after its publication.
        published_files: Vec<String>,
        #[source]
        source: io::Error,
    },
}

pub type Result<T> = std::result::Result<T, InitializationError>;

/// Create one empty project database, publishing only after schema validation.
/// The destination must be an absolute new file in an existing directory with
/// no symlink or parent-traversal components. Existing files are never replaced.
pub fn create_empty_project(path: impl AsRef<Path>) -> Result<InitializedDatabase> {
    let path = path.as_ref();
    let parent = destination_parent(path)?;
    let staging = tempfile::Builder::new()
        .prefix(".c4-empty-project-")
        .tempdir_in(&parent)?;
    let staged = staging.path().join("project.db");
    let (name, sql, version, tables) = DATABASES[0];
    let receipt = initialize_database(&staged, name, sql, version, tables)?;
    fs::hard_link(&staged, path)?;
    File::open(parent)?.sync_all()?;
    Ok(receipt)
}

/// Create the empty three-database profile in a new private directory.
///
/// The absolute destination must have an existing directory parent and no
/// symbolic-link or parent-traversal components. Any existing destination,
/// including a symlink or an empty directory, is refused without changes.
/// Unix private permission semantics are required. No identity database,
/// synthetic root item, agent, project setting or variable is fabricated.
pub fn create_native_profile(directory: impl AsRef<Path>) -> Result<InitializedProfile> {
    let directory = directory.as_ref();
    let parent = destination_parent(directory)?;
    let staging = tempfile::Builder::new()
        .prefix(".c4-native-profile-")
        .tempdir_in(&parent)?;
    let mut receipts = Vec::with_capacity(3);
    for (name, sql, version, tables) in DATABASES {
        receipts.push(initialize_database(
            &staging.path().join(name),
            name,
            sql,
            version,
            tables,
        )?);
    }
    let databases: [InitializedDatabase; 3] = receipts.try_into().expect("three fixed databases");
    let mut marker = private_file(&staging.path().join(COMPLETION_MARKER))?;
    marker.write_all(marker_text(&databases).as_bytes())?;
    marker.sync_all()?;
    drop(marker);
    // Revalidate after potentially slow SQLite work, before reserving output.
    destination_parent(directory)?;
    publish(staging.path(), directory, &parent)?;
    Ok(InitializedProfile {
        reference_profile: REFERENCE_PROFILE.into(),
        directory: directory.into(),
        paths: NativeProfilePaths {
            project: directory.join("project.db"),
            state: directory.join("state.db"),
            system: directory.join("system.db"),
        },
        databases,
        completion_marker: directory.join(COMPLETION_MARKER),
    })
}

fn initialize_database(
    path: &Path,
    name: &str,
    sql: &str,
    version: i64,
    tables: usize,
) -> Result<InitializedDatabase> {
    let output = private_file(path)?;
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=OFF; PRAGMA synchronous=FULL;")?;
    let transaction = connection.transaction()?;
    transaction.execute_batch(sql)?;
    transaction.commit()?;
    let check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(InitializationError::Invalid(
            "new database integrity check failed",
        ));
    }
    let actual_version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let actual_tables: usize = connection.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        [],
        |row| row.get(0),
    )?;
    if actual_version != version || application_id != 0 || actual_tables != tables {
        return Err(InitializationError::Invalid(
            "new database profile identity is invalid",
        ));
    }
    connection.close().map_err(|(_, error)| error)?;
    output.sync_all()?;
    drop(output);
    let bytes = fs::metadata(path)?.len();
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let size = input.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
    }
    Ok(InitializedDatabase {
        name: name.into(),
        user_version: version,
        application_id,
        tables,
        bytes,
        sha256: format!("{:x}", hash.finalize()),
    })
}

fn marker_text(databases: &[InitializedDatabase; 3]) -> String {
    // Retain the original on-disk format identifier for existing tooling.
    let mut result = format!("c4-v2-native-profile\t1\nreference-profile\t{REFERENCE_PROFILE}\n");
    for database in databases {
        result.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            database.name,
            database.user_version,
            database.application_id,
            database.bytes,
            database.sha256
        ));
    }
    result
}

#[cfg(unix)]
fn private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn private_file(_path: &Path) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "native profile initialization requires Unix private permissions",
    ))
}

#[cfg(unix)]
fn publish(staging: &Path, directory: &Path, parent: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(directory)?;
    let mut published_files = Vec::with_capacity(4);
    let install = (|| -> io::Result<()> {
        for (name, _, _, _) in DATABASES {
            fs::hard_link(staging.join(name), directory.join(name))?;
            published_files.push(name.into());
        }
        File::open(directory)?.sync_all()?;
        fs::hard_link(
            staging.join(COMPLETION_MARKER),
            directory.join(COMPLETION_MARKER),
        )?;
        published_files.push(COMPLETION_MARKER.into());
        File::open(directory)?.sync_all()?;
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    install.map_err(|source| InitializationError::Publication {
        directory: directory.into(),
        published_files,
        source,
    })
}

#[cfg(not(unix))]
fn publish(_staging: &Path, _directory: &Path, _parent: &Path) -> Result<()> {
    Err(InitializationError::Invalid(
        "native profile initialization requires Unix private permissions",
    ))
}

fn destination_parent(directory: &Path) -> Result<PathBuf> {
    if !directory.is_absolute()
        || directory.file_name().is_none()
        || directory
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(InitializationError::Invalid(
            "destination must be an absolute named path without parent traversal",
        ));
    }
    let parent = directory
        .parent()
        .ok_or(InitializationError::Invalid("destination has no parent"))?;
    let metadata = checked_parent(parent)?;
    if !metadata.is_dir() {
        return Err(InitializationError::Invalid(
            "destination parent is not a directory",
        ));
    }
    match fs::symlink_metadata(directory) {
        Ok(_) => Err(InitializationError::Invalid("destination already exists")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(parent.into()),
        Err(error) => Err(error.into()),
    }
}

fn checked_parent(path: &Path) -> Result<Metadata> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)?;
        if metadata.file_type().is_symlink() {
            return Err(InitializationError::Invalid(
                "symbolic links are not allowed in destination parents",
            ));
        }
        if !metadata.is_dir() {
            return Err(InitializationError::Invalid(
                "destination parent is not a directory",
            ));
        }
    }
    Ok(fs::symlink_metadata(path)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn failed_publication_retains_partial_receipt_and_has_no_completion_marker() {
        let temporary = tempfile::tempdir().unwrap();
        let parent = temporary.path().canonicalize().unwrap();
        let staging = tempfile::tempdir_in(&parent).unwrap();
        private_file(&staging.path().join("project.db")).unwrap();
        let destination = parent.join("partial");
        let error = publish(staging.path(), &destination, &parent).unwrap_err();
        let InitializationError::Publication {
            directory,
            published_files,
            ..
        } = error
        else {
            panic!("expected publication receipt")
        };
        assert_eq!(directory, destination);
        assert_eq!(published_files, ["project.db"]);
        assert!(destination.join("project.db").is_file());
        assert!(!destination.join(COMPLETION_MARKER).exists());
    }
}
