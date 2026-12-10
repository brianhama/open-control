//! Transport-style INI persistence with caller-selected files and defaults.
//! Primary/backup/default selection follows the observed TransportConfig roles;
//! parsing bounds and atomic replacement are explicit Rust implementation policy.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IniDocument {
    /// Empty section name denotes root-level properties. Unknown keys persist.
    pub sections: BTreeMap<String, BTreeMap<String, String>>,
}
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("transport INI exceeds {MAX_CONFIG_BYTES} bytes")]
    TooLarge,
    #[error("invalid transport INI at line {line}: {reason}")]
    Invalid { line: usize, reason: &'static str },
    #[error("primary and backup must be distinct regular-file paths")]
    InvalidPaths,
}
impl IniDocument {
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        if text.len() > MAX_CONFIG_BYTES {
            return Err(ConfigError::TooLarge);
        }
        let mut result = Self::default();
        let mut current = String::new();
        let mut seen_sections = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if line.contains('\0') {
                return invalid(number, "NUL byte");
            }
            if line.starts_with('[') {
                let section = line
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or(ConfigError::Invalid {
                        line: number,
                        reason: "invalid section",
                    })?;
                if section.contains(['[', ']']) || !seen_sections.insert(section.to_owned()) {
                    return invalid(number, "invalid or duplicate section");
                }
                current = section.into();
                result.sections.entry(current.clone()).or_default();
            } else {
                let (key, value) = line.split_once('=').ok_or(ConfigError::Invalid {
                    line: number,
                    reason: "expected key=value",
                })?;
                let key = key.trim();
                if key.is_empty() || key.contains(['[', ']']) {
                    return invalid(number, "invalid key");
                }
                if result
                    .sections
                    .entry(current.clone())
                    .or_default()
                    .insert(key.into(), value.trim().into())
                    .is_some()
                {
                    return invalid(number, "duplicate key");
                }
            }
        }
        Ok(result)
    }
    pub fn encode(&self) -> Result<String, ConfigError> {
        let mut text = String::new();
        // BTreeMap orders the root section first; output is deterministic.
        for (section, values) in &self.sections {
            if section.contains(['\0', '\r', '\n', '[', ']']) || section.trim() != section {
                return invalid(0, "invalid section");
            }
            if !section.is_empty() {
                text.push_str(&format!("[{section}]\n"));
            }
            for (key, value) in values {
                if key.is_empty()
                    || key.trim() != key
                    || key.starts_with([';', '#'])
                    || key.contains(['\0', '\r', '\n', '=', '[', ']'])
                    || value.contains(['\0', '\r', '\n'])
                    || value.trim() != value
                {
                    return invalid(
                        0,
                        "key/value cannot be represented without changing its meaning",
                    );
                }
                text.push_str(&format!("{key}={value}\n"));
                if text.len() > MAX_CONFIG_BYTES {
                    return Err(ConfigError::TooLarge);
                }
            }
        }
        if text.len() > MAX_CONFIG_BYTES {
            return Err(ConfigError::TooLarge);
        }
        Ok(text)
    }
}
fn invalid<T>(line: usize, reason: &'static str) -> Result<T, ConfigError> {
    Err(ConfigError::Invalid { line, reason })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigSource {
    Primary,
    Backup,
    Defaults,
}
#[derive(Debug, Clone, Serialize)]
pub struct LoadedConfig {
    pub document: IniDocument,
    pub source: ConfigSource,
}
#[derive(Debug, Clone)]
pub struct TransportConfigStore {
    pub primary: PathBuf,
    pub backup: PathBuf,
}
impl TransportConfigStore {
    pub fn new(
        primary: impl Into<PathBuf>,
        backup: impl Into<PathBuf>,
    ) -> Result<Self, ConfigError> {
        let (primary, backup) = validate_paths(&primary.into(), &backup.into())?;
        Ok(Self { primary, backup })
    }
    /// Read primary, then backup; recover a valid backup to primary. If both
    /// are missing/malformed, persist supplied defaults. Permission/I/O errors
    /// other than NotFound are returned rather than overwriting unreadable data.
    pub fn load_or_initialize(&self, defaults: &IniDocument) -> Result<LoadedConfig, ConfigError> {
        let (primary, backup) = validate_paths(&self.primary, &self.backup)?;
        if let Some(document) = read_optional(&primary)? {
            return Ok(LoadedConfig {
                document,
                source: ConfigSource::Primary,
            });
        }
        if let Some(document) = read_optional(&backup)? {
            atomic_write(&primary, document.encode()?.as_bytes())?;
            return Ok(LoadedConfig {
                document,
                source: ConfigSource::Backup,
            });
        }
        let bytes = defaults.encode()?;
        atomic_write(&backup, bytes.as_bytes())?;
        atomic_write(&primary, bytes.as_bytes())?;
        Ok(LoadedConfig {
            document: defaults.clone(),
            source: ConfigSource::Defaults,
        })
    }
    /// Preserve the prior valid primary as backup, then atomically replace the
    /// primary. Each filename replacement is atomic; the pair is not one
    /// filesystem transaction. Invalid primary bytes never replace a good backup.
    pub fn save(&self, document: &IniDocument) -> Result<(), ConfigError> {
        let (primary, backup) = validate_paths(&self.primary, &self.backup)?;
        let bytes = document.encode()?;
        if let Some(previous) = read_optional(&primary)? {
            atomic_write(&backup, previous.encode()?.as_bytes())?;
        }
        atomic_write(&primary, bytes.as_bytes())?;
        Ok(())
    }
}
fn validate_paths(primary: &Path, backup: &Path) -> Result<(PathBuf, PathBuf), ConfigError> {
    let primary = normalize_target(primary)?;
    let backup = normalize_target(backup)?;
    if primary == backup {
        return Err(ConfigError::InvalidPaths);
    }
    #[cfg(unix)]
    if let (Ok(left), Ok(right)) = (fs::metadata(&primary), fs::metadata(&backup)) {
        use std::os::unix::fs::MetadataExt;
        if left.dev() == right.dev() && left.ino() == right.ino() {
            return Err(ConfigError::InvalidPaths);
        }
    }
    Ok((primary, backup))
}
// Resolve existing parent aliases, retain a not-yet-created suffix, and reject
// parent traversal and final symlinks before any backup or primary writes.
fn normalize_target(path: &Path) -> Result<PathBuf, ConfigError> {
    use std::path::Component;
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(ConfigError::InvalidPaths);
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    let name = absolute
        .file_name()
        .ok_or(ConfigError::InvalidPaths)?
        .to_owned();
    let mut ancestor = absolute
        .parent()
        .ok_or(ConfigError::InvalidPaths)?
        .to_owned();
    let mut missing = Vec::new();
    let mut resolved = loop {
        match fs::canonicalize(&ancestor) {
            Ok(resolved) => {
                if !fs::metadata(&resolved)?.is_dir() {
                    return Err(ConfigError::InvalidPaths);
                }
                break resolved;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                missing.push(
                    ancestor
                        .file_name()
                        .ok_or(ConfigError::InvalidPaths)?
                        .to_owned(),
                );
                if !ancestor.pop() {
                    return Err(ConfigError::InvalidPaths);
                }
            }
            Err(error) => return Err(error.into()),
        }
    };
    for component in missing.into_iter().rev() {
        resolved.push(component);
    }
    resolved.push(name);
    match fs::symlink_metadata(&resolved) {
        Ok(metadata) if !metadata.is_file() => return Err(ConfigError::InvalidPaths),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    Ok(resolved)
}
fn read_optional(path: &Path) -> Result<Option<IniDocument>, ConfigError> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !file.metadata()?.is_file() {
        return Err(ConfigError::InvalidPaths);
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Ok(None);
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(None);
    };
    match IniDocument::parse(text) {
        Ok(document) => Ok(Some(document)),
        Err(ConfigError::Invalid { .. } | ConfigError::TooLarge) => Ok(None),
        Err(error) => Err(error),
    }
}
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && !metadata.is_file()
    {
        return Err(ConfigError::InvalidPaths);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .ok_or(ConfigError::InvalidPaths)?
        .to_string_lossy();
    let (temporary, mut file) = loop {
        let candidate = parent.join(format!(
            ".{name}.c4-system-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(ConfigError::from)
}
