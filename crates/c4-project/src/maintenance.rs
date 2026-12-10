//! Explicit offline project-clear orchestration for deliberate working copies.

//!
//! This is not a filesystem transaction. Reports retain each completed removal
//! and identify indeterminate state after removal or initialization failures.
//! Path/identity checks and repeated process checks are local policies. They
//! require quiescent working copies and cannot prevent external replacement
//! between the final metadata check and unlink. Initializer effects belong to
//! the explicitly supplied caller hook.

use serde::Serialize;
use std::{
    ffi::OsString,
    fmt,
    fs::{self, Metadata},
    io,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectClearPaths {
    pub system: PathBuf,
    pub project: PathBuf,
    pub state: PathBuf,
    pub identity: PathBuf,
}

impl ProjectClearPaths {
    fn all(&self) -> [&Path; 4] {
        [&self.system, &self.project, &self.state, &self.identity]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearState {
    Refused,
    Complete,
    Indeterminate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearTarget {
    Project,
    State,
    Identity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemovalOutcome {
    NotAttempted,
    Removed,
    Missing,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemovalReceipt {
    pub target: ClearTarget,
    pub path: PathBuf,
    pub outcome: RemovalOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InitializationOutcome {
    NotAttempted,
    Succeeded,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearStage {
    Preflight,
    ProcessCheck,
    Confirmation,
    RemoveProject,
    RemoveState,
    RemoveIdentity,
    Initialize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClearFailure {
    pub stage: ClearStage,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectClearReport {
    pub paths: ProjectClearPaths,
    pub state: ClearState,
    /// Always project, state, identity order; system cannot be a removal target.
    pub removals: [RemovalReceipt; 3],
    pub initialization: InitializationOutcome,
    pub failure: Option<ClearFailure>,
}

impl ProjectClearReport {
    pub fn succeeded(&self) -> bool {
        self.state == ClearState::Complete
    }

    fn new(paths: &ProjectClearPaths) -> Self {
        Self {
            paths: paths.clone(),
            state: ClearState::Refused,
            removals: [
                (ClearTarget::Project, &paths.project),
                (ClearTarget::State, &paths.state),
                (ClearTarget::Identity, &paths.identity),
            ]
            .map(|(target, path)| RemovalReceipt {
                target,
                path: path.clone(),
                outcome: RemovalOutcome::NotAttempted,
            }),
            initialization: InitializationOutcome::NotAttempted,
            failure: None,
        }
    }

    fn stopped(mut self, state: ClearState, stage: ClearStage, message: impl Into<String>) -> Self {
        self.state = state;
        self.failure = Some(ClearFailure {
            stage,
            message: message.into(),
        });
        self
    }
}

/// Clear three explicitly named working files, preserving the system file.
///
/// All four paths must be absolute and distinct; symbolic links in any path
/// component, parent traversal, nonregular files and same-inode hard links
/// across targets are refused before any removal. Unix file identities are
/// required; unsupported hosts fail during preflight. macOS name comparisons
/// conservatively reject case-only aliases even on a case-sensitive volume.
/// Missing project/state/identity files count as successful absence.
///
/// The caller's process check must report whether Director is running. It runs
/// before confirmation, before each removal and before initialization. The
/// confirmation callback must explicitly accept the validated paths. The
/// mandatory initializer runs only after every removal succeeds or is missing.
/// Complete means that supplied hook returned Ok, not that native initialization
/// or a particular database schema was reproduced.
pub fn clear_project<P, C, I, E>(
    paths: &ProjectClearPaths,
    mut director_running: P,
    confirm: C,
    initialize: I,
) -> ProjectClearReport
where
    P: FnMut() -> io::Result<bool>,
    C: FnOnce(&ProjectClearPaths) -> io::Result<bool>,
    I: FnOnce(&ProjectClearPaths) -> Result<(), E>,
    E: fmt::Display,
{
    let mut report = ProjectClearReport::new(paths);
    let (paths, snapshots) = match preflight(paths) {
        Ok(plan) => plan,
        Err(message) => return report.stopped(ClearState::Refused, ClearStage::Preflight, message),
    };
    report = ProjectClearReport::new(&paths);
    if let Err(message) = check_process(&mut director_running) {
        return report.stopped(ClearState::Refused, ClearStage::ProcessCheck, message);
    }
    match confirm(&paths) {
        Ok(true) => {}
        Ok(false) => {
            return report.stopped(
                ClearState::Refused,
                ClearStage::Confirmation,
                "project clear was not confirmed",
            );
        }
        Err(error) => {
            return report.stopped(
                ClearState::Refused,
                ClearStage::Confirmation,
                error.to_string(),
            );
        }
    }
    let stages = [
        ClearStage::RemoveProject,
        ClearStage::RemoveState,
        ClearStage::RemoveIdentity,
    ];
    for (index, stage) in stages.into_iter().enumerate() {
        if let Err(message) = check_process(&mut director_running) {
            let state = if index == 0 {
                ClearState::Refused
            } else {
                ClearState::Indeterminate
            };
            return report.stopped(state, ClearStage::ProcessCheck, message);
        }
        let path = &report.removals[index].path;
        let removal = system_unchanged(&paths.system, snapshots[0])
            .and_then(|()| remove_checked(path, snapshots[index + 1]));
        match removal {
            Ok(outcome) => report.removals[index].outcome = outcome,
            Err(message) => {
                report.removals[index].outcome = RemovalOutcome::Failed;
                return report.stopped(ClearState::Indeterminate, stage, message);
            }
        }
    }
    if let Err(message) = check_process(&mut director_running) {
        return report.stopped(ClearState::Indeterminate, ClearStage::ProcessCheck, message);
    }
    if let Err(message) = system_unchanged(&paths.system, snapshots[0]) {
        return report.stopped(ClearState::Indeterminate, ClearStage::Initialize, message);
    }
    match initialize(&paths) {
        Ok(()) => {
            report.initialization = InitializationOutcome::Succeeded;
            report.state = ClearState::Complete;
            report
        }
        Err(error) => {
            report.initialization = InitializationOutcome::Failed;
            report.stopped(
                ClearState::Indeterminate,
                ClearStage::Initialize,
                error.to_string(),
            )
        }
    }
}

fn check_process(check: &mut impl FnMut() -> io::Result<bool>) -> Result<(), String> {
    match check() {
        Ok(false) => Ok(()),
        Ok(true) => Err("cannot clear the project while Director is running".into()),
        Err(error) => Err(format!(
            "could not determine whether Director is running: {error}"
        )),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileIdentity {
    device: u64,
    inode: u64,
}

#[cfg(unix)]
fn file_identity(metadata: &Metadata) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    }
}

#[cfg(not(unix))]
fn file_identity(_metadata: &Metadata) -> FileIdentity {
    // No operation reaches this fallback: preflight refuses non-Unix hosts.
    FileIdentity {
        device: 0,
        inode: 0,
    }
}

fn normalized(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("every project-clear database path must be absolute".into());
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err("parent traversal is not allowed in project-clear paths".into());
            }
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.file_name().is_none() {
        return Err("project-clear targets must name database files".into());
    }
    Ok(normalized)
}

fn alias_key(path: &Path) -> OsString {
    #[cfg(target_os = "macos")]
    {
        path.to_string_lossy().to_lowercase().into()
    }
    #[cfg(not(target_os = "macos"))]
    {
        path.as_os_str().to_owned()
    }
}

fn preflight(
    paths: &ProjectClearPaths,
) -> Result<(ProjectClearPaths, [Option<FileIdentity>; 4]), String> {
    if !cfg!(unix) {
        return Err("project clearing requires Unix file identity checks on this host".into());
    }
    let mut checked_paths = Vec::new();
    let mut identities = [None; 4];
    for (index, path) in paths.all().into_iter().enumerate() {
        let path = normalized(path)?;
        if checked_paths
            .iter()
            .any(|other: &PathBuf| alias_key(other) == alias_key(&path))
        {
            return Err("project-clear database paths must not alias one another".into());
        }
        identities[index] = inspect(&path)?;
        if identities[index].is_some() && identities[..index].contains(&identities[index]) {
            return Err("project-clear database files must not share a file identity".into());
        }
        checked_paths.push(path);
    }
    let [system, project, state, identity]: [PathBuf; 4] =
        checked_paths.try_into().expect("four explicit paths");
    Ok((
        ProjectClearPaths {
            system,
            project,
            state,
            identity,
        },
        identities,
    ))
}

/// Walk without following symbolic links, including missing-target parents.
fn inspect(path: &Path) -> Result<Option<FileIdentity>, String> {
    let components = path.components().collect::<Vec<_>>();
    let mut current = PathBuf::new();
    for (index, component) in components.iter().enumerate() {
        current.push(component.as_os_str());
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("could not inspect {}: {error}", current.display())),
        };
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "symbolic links are not allowed in project-clear paths: {}",
                current.display()
            ));
        }
        if index + 1 == components.len() {
            if !metadata.is_file() {
                return Err(format!(
                    "project-clear database target is not a regular file: {}",
                    current.display()
                ));
            }
            return Ok(Some(file_identity(&metadata)));
        }
        if !metadata.is_dir() {
            return Err(format!(
                "project-clear path parent is not a directory: {}",
                current.display()
            ));
        }
    }
    Err("project-clear target has no file component".into())
}

fn system_unchanged(path: &Path, expected: Option<FileIdentity>) -> Result<(), String> {
    if inspect(path)? != expected {
        return Err("system database identity changed after project-clear preflight".into());
    }
    Ok(())
}

fn remove_checked(path: &Path, expected: Option<FileIdentity>) -> Result<RemovalOutcome, String> {
    let current = inspect(path)?;
    if current.is_none() {
        return Ok(RemovalOutcome::Missing);
    }
    if current != expected {
        return Err(format!(
            "database file identity changed after preflight: {}",
            path.display()
        ));
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(RemovalOutcome::Removed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(RemovalOutcome::Missing),
        Err(error) => Err(format!("could not remove {}: {error}", path.display())),
    }
}
