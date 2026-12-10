//! Persistent project selection and first-start initialization.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const DEFAULT_PROJECT: &str = "project.db";

/// Resolve the parent so relative paths and platform aliases such as /tmp use
/// the same destination. Keep the final component unresolved to reject dangling
/// symlinks instead of treating them as missing projects.
pub fn resolve(path: Option<&Path>) -> crate::Result<PathBuf> {
    let path = path.unwrap_or_else(|| Path::new(DEFAULT_PROJECT));
    let name = path
        .file_name()
        .ok_or("working project requires a file name")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(fs::canonicalize(parent)?.join(name))
}

/// Missing projects are valid startup inputs. Checking a configuration never
/// creates a database; all existing inputs still undergo schema validation.
pub fn validate(path: &Path) -> crate::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            c4_project::Project::load(path)?;
            Ok(())
        }
        Ok(_) => Err("working project must be a regular file, not a directory or symlink".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub fn prepare(path: Option<&Path>) -> crate::Result<PathBuf> {
    let path = resolve(path)?;
    match fs::symlink_metadata(&path) {
        Ok(_) => validate(&path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match c4_project::initialize::create_empty_project(&path) {
                Ok(_) => crate::logging::info(
                    "director.project",
                    &format!("created empty project at {}", path.display()),
                ),
                // A concurrent first start may have published a complete file.
                // Load only a valid project and never overwrite the winner.
                Err(c4_project::initialize::InitializationError::Invalid(
                    "destination already exists",
                )) => validate(&path)?,
                Err(c4_project::initialize::InitializationError::Io(error))
                    if error.kind() == io::ErrorKind::AlreadyExists =>
                {
                    validate(&path)?
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(error) => return Err(error.into()),
    }
    Ok(path)
}
