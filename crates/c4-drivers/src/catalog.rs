//! Bounded, read-only resolution of existing project driver instances.
//! A load plan is factory input; it never executes Lua, decrypts source, loads
//! native objects, or claims lifecycle/physical-device compatibility.
use crate::{DriverMetadata, DriverPackage, EncryptedDriverCredentials, PackageLimits, Script};
use base64::Engine;
use c4_project::{DriverStateStore, Project, SqlValue, StateReadLimits, TableSnapshot};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "catalog_recovery.rs"]
mod recovery;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CatalogConfig {
    pub package_roots: Vec<PathBuf>,

    pub fallback_package_roots: Vec<PathBuf>,
    pub native_roots: Vec<PathBuf>,
    pub limits: CatalogLimits,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CatalogLimits {
    pub max_roots: usize,
    pub max_entries_per_root: usize,
    pub max_project_items: usize,
    pub max_seed_records: usize,
    pub max_seed_bytes: usize,
    pub max_descriptor_bytes: usize,
    pub max_default_state_bytes: usize,
    pub max_native_module_bytes: usize,
}
impl Default for CatalogLimits {
    fn default() -> Self {
        Self {
            max_roots: 16,
            max_entries_per_root: 4096,
            max_project_items: 4096,
            max_seed_records: 65536,
            max_seed_bytes: 32 << 20,
            max_descriptor_bytes: 64 << 20,
            max_default_state_bytes: 4 << 20,
            max_native_module_bytes: 64 << 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogIssue {
    InvalidDeviceId,
    UnsafeDriverIdentity,
    MissingPackage,
    AmbiguousPackage,
    InvalidPackage,
    MissingControl,
    MissingLuaScript,
    UnsafeControl,
    MissingNativeModule,
    AmbiguousNativeModule,
    InvalidNativeModule,
    SavedStateReadFailed,
    SavedStateLimit,
    InvalidSavedLuaState,
    EncryptedSavedProperty,
    SavedPropertyDecryptionFailed,
    UndeclaredSavedProperty,
    DuplicateSavedProperty,
    UnsupportedVariableSeed,
    MissingLegacyCredential,
    MissingPkcs12Credential,
    UnsupportedEncryptionScheme,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("invalid driver catalogue configuration")]
    InvalidConfig,
    #[error("driver catalogue source I/O failed")]
    Io,
    #[error("driver catalogue limit exceeded: {0}")]
    Limit(&'static str),
    #[error("invalid project seed table: {0}")]
    ProjectTable(&'static str),
    #[error("driver catalogue entry escapes its explicit root")]
    EscapedRoot,
    #[error("state database could not be opened read-only")]
    StateDatabase,
    #[error("agent registry could not be read from the explicit system database")]
    AgentRegistry,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactIdentity {
    pub root_index: usize,
    pub filename: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DriverImplementation {
    Lua {
        jit: bool,
        encrypted_scheme: Option<String>,
    },
    Native {
        module: Option<ArtifactIdentity>,
    },
    Unresolved {
        reason: CatalogIssue,
    },
}

#[derive(Clone)]
pub struct ResolvedDescriptor {
    pub package_path: PathBuf,
    pub artifact: ArtifactIdentity,
    pub manifest_xml: String,
    pub metadata: DriverMetadata,
    pub implementation: DriverImplementation,
    pub native_module_path: Option<PathBuf>,
    pub resolution_issues: Vec<CatalogIssue>,
    item_name_fallback: bool,
    lua_implementation: DriverImplementation,
    has_lua_script: bool,
}

/// Factory inputs for a native type-9 agent whose .c4i source identity need
/// not identify an on-disk descriptor. No descriptor XML is synthesized here.
#[derive(Clone)]
pub struct ResolvedNativeAgent {

    pub original_item: c4_project::Item,
    pub registry_database_path: PathBuf,
    pub library: String,
    pub implementation: DriverImplementation,
    pub native_module_path: Option<PathBuf>,
}
impl fmt::Debug for ResolvedNativeAgent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedNativeAgent")
            .field("device_id", &self.original_item.id)
            .field("library", &self.library)
            .field("implementation", &self.implementation)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct NativeAgentInputSummary {
    /// An exact friendly-name row in the explicitly selected system database.
    pub source: &'static str,
    pub library: String,
}
impl fmt::Debug for ResolvedDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedDescriptor")
            .field("artifact", &self.artifact)
            .field("implementation", &self.implementation)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SavedProperty {
    pub name: String,
    /// Private owner data, retained even if the property is not declared by the
    /// available descriptor. An encrypted value is never a plaintext override.
    pub value: String,
    pub encrypted: bool,
    pub declared: bool,

    pub decrypted_value: Option<String>,
}
impl fmt::Debug for SavedProperty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedProperty")
            .field("encrypted", &self.encrypted)
            .field("declared", &self.declared)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct VariableSeed {
    pub device_id: i64,
    pub variable_id: i64,
    pub name: Vec<u8>,
    pub value: Vec<u8>,
    pub type_tag: i64,
    pub readonly: i64,
    pub hidden: i64,
    pub description: Option<Vec<u8>>,
}
impl fmt::Debug for VariableSeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VariableSeed")
            .field("device_id", &self.device_id)
            .field("variable_id", &self.variable_id)
            .field("type_tag", &self.type_tag)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlanOptions {
    /// Read-only source for initial saved properties. This does not authorize
    /// that path as a writable runtime persistence database.
    pub state_database: Option<PathBuf>,

    pub system_database: Option<PathBuf>,
    pub encryption: Option<EncryptedDriverCredentials>,
}

pub struct PlannedDriver {
    pub device_id: i64,
    pub parent_id: i64,
    pub enabled: Option<i64>,
    pub source_driver_file: String,
    pub config_data_file: Option<String>,
    pub descriptor: Option<Arc<ResolvedDescriptor>>,
    pub native_agent: Option<ResolvedNativeAgent>,
    pub saved_properties: Vec<SavedProperty>,
    pub variables: Vec<VariableSeed>,
    pub encryption: Option<EncryptedDriverCredentials>,
    pub saved_state_bytes: Option<usize>,
    pub saved_state_sha256: Option<String>,
    /// Exact private [:default:] bytes for native Initialize/persistence and
    /// unresolved descriptors. Never serialized by the metadata audit.
    pub saved_default_state: Option<Vec<u8>>,

    pub persistent_json: Option<String>,
    pub licensed_device_guid: Option<String>,
    pub issues: Vec<CatalogIssue>,
}
impl PlannedDriver {
    /// Only proven plaintext values belonging to current declarations can be
    /// passed into the existing strict property_overrides runtime interface.
    /// Other saved entries remain available in saved_properties plus issues.
    pub fn property_overrides(&self) -> BTreeMap<String, String> {
        self.saved_properties
            .iter()
            .filter(|p| p.declared)
            .filter_map(|p| {
                let value = if p.encrypted {
                    p.decrypted_value.as_ref()?
                } else {
                    &p.value
                };
                Some((p.name.clone(), value.clone()))
            })
            .collect()
    }
}

pub struct DriverLoadPlan {
    pub drivers: Vec<PlannedDriver>,
    pub items_without_driver: Vec<i64>,
    pub variables_without_driver: Vec<VariableSeed>,
    pub agent_registry: AgentRegistrySummary,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentRegistrySummary {
    pub database_selected: bool,
    pub row_count: usize,
    pub constructor_fallback: bool,
}

#[derive(Debug, Serialize)]
pub struct DriverPlanEntrySummary {
    pub device_id: i64,
    pub enabled: Option<i64>,
    pub source_driver_file: String,
    pub artifact: Option<ArtifactIdentity>,
    pub native_agent: Option<NativeAgentInputSummary>,
    pub implementation: Option<DriverImplementation>,
    pub saved_property_count: usize,
    pub encrypted_saved_property_count: usize,
    pub decrypted_saved_property_count: usize,
    pub variable_count: usize,
    pub saved_state_bytes: Option<usize>,
    pub issues: Vec<CatalogIssue>,
}
#[derive(Debug, Serialize)]
pub struct DriverPlanSummary {
    pub schema_version: u32,
    pub project_items: usize,
    pub driver_items: usize,
    pub descriptors_resolved: usize,
    pub descriptor_factory_inputs_complete: usize,
    pub native_agent_inputs: usize,
    pub native_agent_inputs_resolved: usize,
    pub factory_inputs_complete: usize,
    pub items_without_driver: usize,
    pub variables_without_driver: usize,
    pub agent_registry: AgentRegistrySummary,
    pub entries: Vec<DriverPlanEntrySummary>,
    pub lua_executed: bool,
    pub native_factories_executed: bool,
    pub property_or_variable_values_exported: bool,
}
impl DriverLoadPlan {
    pub fn summary(&self) -> DriverPlanSummary {
        DriverPlanSummary {
            schema_version: 2,
            project_items: self.drivers.len() + self.items_without_driver.len(),
            driver_items: self.drivers.len(),
            descriptors_resolved: self
                .drivers
                .iter()
                .filter(|d| d.descriptor.is_some())
                .count(),
            factory_inputs_complete: self
                .drivers
                .iter()
                .filter(|d| {
                    (d.descriptor.is_some() || d.native_agent.is_some()) && d.issues.is_empty()
                })
                .count(),
            descriptor_factory_inputs_complete: self
                .drivers
                .iter()
                .filter(|d| d.descriptor.is_some() && d.issues.is_empty())
                .count(),
            native_agent_inputs: self
                .drivers
                .iter()
                .filter(|d| d.native_agent.is_some())
                .count(),
            native_agent_inputs_resolved: self
                .drivers
                .iter()
                .filter(|d| {
                    d.native_agent.as_ref().is_some_and(|agent| {
                        matches!(
                            agent.implementation,
                            DriverImplementation::Native { module: Some(_) }
                        )
                    })
                })
                .count(),
            items_without_driver: self.items_without_driver.len(),
            variables_without_driver: self.variables_without_driver.len(),
            agent_registry: self.agent_registry.clone(),
            entries: self
                .drivers
                .iter()
                .map(|d| DriverPlanEntrySummary {
                    device_id: d.device_id,
                    enabled: d.enabled,
                    source_driver_file: d.source_driver_file.clone(),
                    artifact: d.descriptor.as_ref().map(|x| x.artifact.clone()),
                    native_agent: d
                        .native_agent
                        .as_ref()
                        .map(|agent| NativeAgentInputSummary {
                            source: "explicit_system_agent_registry",
                            library: agent.library.clone(),
                        }),
                    implementation: d
                        .descriptor
                        .as_ref()
                        .map(|x| x.implementation.clone())
                        .or_else(|| d.native_agent.as_ref().map(|x| x.implementation.clone())),
                    saved_property_count: d.saved_properties.len(),
                    encrypted_saved_property_count: d
                        .saved_properties
                        .iter()
                        .filter(|p| p.encrypted)
                        .count(),
                    decrypted_saved_property_count: d
                        .saved_properties
                        .iter()
                        .filter(|p| p.decrypted_value.is_some())
                        .count(),
                    variable_count: d.variables.len(),
                    saved_state_bytes: d.saved_state_bytes,
                    issues: d.issues.clone(),
                })
                .collect(),
            lua_executed: false,
            native_factories_executed: false,
            property_or_variable_values_exported: false,
        }
    }
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    root_index: usize,
    filename: String,
}
pub struct DriverCatalog {
    config: CatalogConfig,
    packages: BTreeMap<String, Vec<Entry>>,
    native: BTreeMap<String, Vec<Entry>>,
}

fn basename(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

fn legacy_library(id: &str) -> Option<&'static str> {
    Some(match id {
        "118" => "control4_agent_announcements",
        "114" => "control4_agent_audioscenes",
        "111" => "control4_agent_custombuttons",
        "115" => "control4_agent_diagnostics",
        "124" => "control4_agent_driverupdate",
        "113" => "control4_agent_emailnotification",
        "121" => "control4_agent_hospitality",
        "102" => "control4_agent_lightingscenes",
        "117" => "control4_agent_remoteaccess",
        "112" => "control4_agent_screensaver",
        "120" => "control4_agent_timer",
        "116" => "control4_agent_updatemanager",
        "110" => "control4_agent_videowall",
        "123" => "control4_agent_zwave",
        "100000" => "roomdevice",
        "104" => "control4_agent_wakeup",
        "100" => "control4_agent_scheduler",
        _ => return None,
    })
}

/// The empty-registry constructor fallback accepts these exact friendly names
/// and canonical agent module names. It normalizes a local copy, never renames
/// the persisted project item. Control selectors bypass this name bimap.
fn builtin_name_library(name: &str) -> Option<&'static str> {
    const PAIRS: &[(&str, &str)] = &[
        ("4Store", "control4_agent_4store"),
        ("Announcement", "control4_agent_announcements"),
        ("Intercom", "control4_agent_intercom"),
        ("LDAP", "control4_agent_ldap"),
        ("Wakeup", "control4_agent_wakeup"),
        ("Wakeup Agent", "control4_agent_wakeup"),
        ("Access", "control4_agent_access"),
        ("Advanced Lighting", "control4_agent_adv_lighting"),
        ("Announcement Agent", "control4_agent_announcements"),
        ("Media Scenes", "control4_agent_audioscenes"),
        ("Backup", "control4_agent_backup"),
        ("Custom Buttons", "control4_agent_custombuttons"),
        ("System Diagnostics", "control4_agent_diagnostics"),
        ("Email Notification", "control4_agent_emailnotification"),
        ("History", "control4_agent_history"),
        ("Light Properties", "control4_agent_light_properties"),
        ("Lighting Scenes", "control4_agent_lightingscenes"),
        ("Macros", "control4_agent_macros"),
        ("Notification", "control4_agent_notification"),
        ("Push Notification", "control4_agent_notification"),
        ("Remote Access", "control4_agent_remoteaccess"),
        ("Scheduler", "control4_agent_scheduler"),
        ("Screen Saver", "control4_agent_screensaver"),
        ("Timer", "control4_agent_timer"),
        ("Timer Agent", "control4_agent_timer"),
        ("Update Manager", "control4_agent_updatemanager"),
        ("UI Configuration", "control4_agent_uiconfiguration"),
        ("Communication", "control4_agent_videointercom"),
        ("Driver Update", "control4_agent_driverupdate"),
        ("Hospitality WMB", "control4_agent_hospitality_wmb"),
        ("Hospitality", "control4_agent_hospitality"),
        ("Guest Services", "control4_agent_services"),
        ("Wake-up & Goodnight", "control4_agent_wakeup_goodnight"),
        ("Wakeup/Goodnight", "control4_agent_wakeup_goodnight"),
        ("Z-Wave", "control4_agent_zwave"),
        ("Identity", "control4_agent_identity"),
    ];
    PAIRS
        .iter()
        .find_map(|(alias, module)| (name == *alias || name == *module).then_some(*module))
}

fn agent_library<'a>(
    name: &str,
    registry: &'a Option<BTreeMap<String, String>>,
) -> Option<&'a str> {
    match registry {
        Some(rows) => rows.get(name).map(String::as_str).or_else(|| {
            rows.values()
                .find(|library| library.as_str() == name)
                .map(String::as_str)
        }),
        None => builtin_name_library(name),
    }
    .filter(|library| !library.is_empty())
}

fn read_agent_registry(
    path: Option<&Path>,
    budget: &mut SeedBudget,
) -> Result<Option<BTreeMap<String, String>>, CatalogError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let database = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| CatalogError::AgentRegistry)?;
    database
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| CatalogError::AgentRegistry)?;
    database
        .execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(|_| CatalogError::AgentRegistry)?;
    let mut statement = database
        .prepare("SELECT name,library FROM agents")
        .map_err(|_| CatalogError::AgentRegistry)?;
    let mut rows = statement
        .query([])
        .map_err(|_| CatalogError::AgentRegistry)?;
    let mut registry = BTreeMap::new();
    while let Some(row) = rows.next().map_err(|_| CatalogError::AgentRegistry)? {
        let (rusqlite::types::ValueRef::Text(name), rusqlite::types::ValueRef::Text(library)) = (
            row.get_ref(0).map_err(|_| CatalogError::AgentRegistry)?,
            row.get_ref(1).map_err(|_| CatalogError::AgentRegistry)?,
        ) else {
            return Err(CatalogError::AgentRegistry);
        };
        budget.charge(1, name.len().saturating_add(library.len()))?;

        let name = &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())];
        let library = &library[..library
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(library.len())];
        let name = std::str::from_utf8(name)
            .map_err(|_| CatalogError::AgentRegistry)?
            .to_owned();
        let library = std::str::from_utf8(library)
            .map_err(|_| CatalogError::AgentRegistry)?
            .to_owned();
        if registry.insert(name, library).is_some() {
            return Err(CatalogError::AgentRegistry);
        }
    }
    // Native constructor falls back only if the result vector is empty.
    Ok((!registry.is_empty()).then_some(registry))
}

fn index(
    roots: &[PathBuf],
    extensions: &[&str],
    limit: usize,
) -> Result<BTreeMap<String, Vec<Entry>>, CatalogError> {
    let mut result = BTreeMap::<String, Vec<Entry>>::new();
    for (root_index, root) in roots.iter().enumerate() {
        let root = root.canonicalize().map_err(|_| CatalogError::Io)?;
        if !root.is_dir() {
            return Err(CatalogError::InvalidConfig);
        }
        let mut seen = BTreeSet::new();
        for (count, entry) in std::fs::read_dir(&root)
            .map_err(|_| CatalogError::Io)?
            .enumerate()
        {
            if count >= limit {
                return Err(CatalogError::Limit("directory entries"));
            }
            let entry = entry.map_err(|_| CatalogError::Io)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !extensions
                .iter()
                .any(|ext| Path::new(name).extension().is_some_and(|s| s == *ext))
            {
                continue;
            }
            let path = entry.path().canonicalize().map_err(|_| CatalogError::Io)?;
            if !path.starts_with(&root) {
                return Err(CatalogError::EscapedRoot);
            }
            if !path.is_file() || !seen.insert((name.to_owned(), path.clone())) {
                continue;
            }
            let values = result.entry(name.to_owned()).or_default();
            if !values.iter().any(|e| e.path == path) {
                values.push(Entry {
                    path,
                    root_index,
                    filename: name.to_owned(),
                });
            }
        }
    }
    Ok(result)
}

fn open_catalog_file(path: &Path) -> Result<File, CatalogIssue> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    let file = options
        .open(path)
        .map_err(|_| CatalogIssue::InvalidPackage)?;
    if !file
        .metadata()
        .map_err(|_| CatalogIssue::InvalidPackage)?
        .is_file()
    {
        return Err(CatalogIssue::InvalidPackage);
    }
    Ok(file)
}

fn identity(entry: &Entry, max: u64) -> Result<ArtifactIdentity, CatalogIssue> {
    let file = open_catalog_file(&entry.path)?;
    let bytes = file
        .metadata()
        .map_err(|_| CatalogIssue::InvalidPackage)?
        .len();
    if bytes > max {
        return Err(CatalogIssue::InvalidPackage);
    }
    let mut reader = file.take(max.saturating_add(1));
    let mut hash = openssl::sha::Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 65536];
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|_| CatalogIssue::InvalidPackage)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max {
            return Err(CatalogIssue::InvalidPackage);
        }
        hash.update(&buffer[..n]);
    }
    if total != bytes {
        return Err(CatalogIssue::InvalidPackage);
    }
    Ok(ArtifactIdentity {
        root_index: entry.root_index,
        filename: entry.filename.clone(),
        bytes,
        sha256: hash.finish().iter().map(|b| format!("{b:02x}")).collect(),
    })
}

fn parse_package_snapshot(
    entry: &Entry,
    bytes: &[u8],
    limits: PackageLimits,
) -> Result<(ArtifactIdentity, DriverPackage), CatalogIssue> {
    let package = if entry
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("c4z") || extension.eq_ignore_ascii_case("zip")
        }) {
        DriverPackage::from_zip(std::io::Cursor::new(bytes), limits)
    } else {
        DriverPackage::from_xml(
            std::str::from_utf8(bytes).map_err(|_| CatalogIssue::InvalidPackage)?,
            limits,
        )
    }
    .map_err(|_| CatalogIssue::InvalidPackage)?;
    let artifact = ArtifactIdentity {
        root_index: entry.root_index,
        filename: entry.filename.clone(),
        bytes: bytes.len() as u64,
        sha256: openssl::sha::sha256(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    };
    Ok((artifact, package))
}

fn package_snapshot(
    entry: &Entry,
    limits: PackageLimits,
) -> Result<(ArtifactIdentity, DriverPackage), CatalogIssue> {
    let file = open_catalog_file(&entry.path)?;
    let metadata = file.metadata().map_err(|_| CatalogIssue::InvalidPackage)?;
    let archive = entry
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("c4z") || extension.eq_ignore_ascii_case("zip")
        });
    let max = if archive {
        limits.max_archive_bytes
    } else {
        limits.max_entry_bytes.min(limits.max_archive_bytes)
    };
    if !metadata.is_file() || metadata.len() > max {
        return Err(CatalogIssue::InvalidPackage);
    }
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| CatalogIssue::InvalidPackage)?;
    if bytes.len() as u64 > max || bytes.len() as u64 != metadata.len() {
        return Err(CatalogIssue::InvalidPackage);
    }
    // The identity and parsed descriptor refer to exactly the same bounded
    // byte snapshot, even if the pathname changes after this read.
    parse_package_snapshot(entry, &bytes, limits)
}

impl DriverCatalog {
    pub fn open(config: CatalogConfig) -> Result<Self, CatalogError> {
        let limits = config.limits;
        if config
            .package_roots
            .len()
            .saturating_add(config.fallback_package_roots.len())
            .saturating_add(config.native_roots.len())
            > limits.max_roots
            || limits.max_roots == 0
            || limits.max_entries_per_root == 0
            || limits.max_project_items == 0
            || limits.max_seed_records == 0
            || limits.max_seed_bytes == 0
            || limits.max_default_state_bytes == 0
        {
            return Err(CatalogError::InvalidConfig);
        }
        let packages = recovery::index_package_tiers(&config)?;
        let native = index(&config.native_roots, &["c4l"], limits.max_entries_per_root)?;
        Ok(Self {
            config,
            packages,
            native,
        })
    }

    fn descriptor(
        &self,
        name: &str,
        native_cache: &mut BTreeMap<PathBuf, Result<ArtifactIdentity, CatalogIssue>>,
    ) -> Result<Arc<ResolvedDescriptor>, CatalogIssue> {
        if !basename(name) {
            return Err(CatalogIssue::UnsafeDriverIdentity);
        }
        let entries = self
            .packages
            .get(name)
            .ok_or(CatalogIssue::MissingPackage)?;
        if entries.len() != 1 {
            return Err(CatalogIssue::AmbiguousPackage);
        }
        let entry = &entries[0];
        let (artifact, package) = package_snapshot(entry, PackageLimits::default())?;

        let selector = {
            let doc = roxmltree::Document::parse(&package.manifest_xml)
                .map_err(|_| CatalogIssue::InvalidPackage)?;
            let root = doc.root_element();
            let raw = |tag: &str| {
                root.children()
                    .find(|n| n.has_tag_name(tag))
                    .and_then(|n| n.text())
                    .unwrap_or("")
            };
            if !raw("control").is_empty() {
                Some(raw("control").to_owned())
            } else {
                legacy_library(raw("driver")).map(str::to_owned)
            }
        };
        let lua_implementation = DriverImplementation::Lua {
            jit: package.metadata.script_jit,
            encrypted_scheme: match &package.script {
                Script::Encrypted { scheme, .. } => Some(scheme.clone()),
                _ => None,
            },
        };
        let has_lua_script = !matches!(package.script, Script::None);
        let (implementation, native_module_path, resolution_issues) = match &selector {
            Some(selector) => {
                self.resolve_library(selector, &lua_implementation, has_lua_script, native_cache)
            }
            None => (
                DriverImplementation::Unresolved {
                    reason: CatalogIssue::MissingControl,
                },
                None,
                vec![CatalogIssue::MissingControl],
            ),
        };
        Ok(Arc::new(ResolvedDescriptor {
            package_path: entry.path.clone(),
            artifact,
            manifest_xml: package.manifest_xml,
            metadata: package.metadata,
            implementation,
            native_module_path,
            resolution_issues,
            item_name_fallback: selector.is_none(),
            lua_implementation,
            has_lua_script,
        }))
    }

    fn resolve_library(
        &self,
        selector: &str,
        lua: &DriverImplementation,
        has_lua_script: bool,
        native_cache: &mut BTreeMap<PathBuf, Result<ArtifactIdentity, CatalogIssue>>,
    ) -> (DriverImplementation, Option<PathBuf>, Vec<CatalogIssue>) {
        if selector.is_empty() || !basename(selector) {
            let reason = if selector.is_empty() {
                CatalogIssue::MissingControl
            } else {
                CatalogIssue::UnsafeControl
            };
            return (
                DriverImplementation::Unresolved {
                    reason: reason.clone(),
                },
                None,
                vec![reason],
            );
        }

        if selector == "lua_gen" {
            return (
                lua.clone(),
                None,
                if has_lua_script {
                    Vec::new()
                } else {
                    vec![CatalogIssue::MissingLuaScript]
                },
            );
        }
        // Director uses boost::filesystem::path::replace_extension, including
        // the display-name fallback (e.g. roomdevice.c4i -> roomdevice.c4l).
        // Boost 1.75 also replaces a leading-dot filename's whole extension:
        // .hidden -> .c4l (unlike Rust Path::with_extension).
        let stem = selector.rsplit_once('.').map_or(selector, |(stem, _)| stem);
        let filename = format!("{stem}.c4l");
        let Some(entries) = self.native.get(&filename) else {
            return (
                DriverImplementation::Native { module: None },
                None,
                vec![CatalogIssue::MissingNativeModule],
            );
        };
        if entries.len() != 1 {
            return (
                DriverImplementation::Native { module: None },
                None,
                vec![CatalogIssue::AmbiguousNativeModule],
            );
        }
        let entry = &entries[0];
        let module = native_cache.entry(entry.path.clone()).or_insert_with(|| {
            identity(entry, self.config.limits.max_native_module_bytes as u64)
                .map_err(|_| CatalogIssue::InvalidNativeModule)
        });
        match module {
            Ok(module) => (
                DriverImplementation::Native {
                    module: Some(module.clone()),
                },
                Some(entry.path.clone()),
                Vec::new(),
            ),
            Err(issue) => (
                DriverImplementation::Native { module: None },
                None,
                vec![issue.clone()],
            ),
        }
    }

    pub fn plan_project(
        &self,
        project: &Project,
        options: &PlanOptions,
    ) -> Result<DriverLoadPlan, CatalogError> {
        if project.items.len() > self.config.limits.max_project_items {
            return Err(CatalogError::Limit("project items"));
        }
        let state = options
            .state_database
            .as_ref()
            .map(|path| {
                DriverStateStore::open_existing_with_limits(
                    path,
                    StateReadLimits {
                        max_key_bytes: 65536,
                        max_value_bytes: self.config.limits.max_default_state_bytes,
                    },
                )
            })
            .transpose()
            .map_err(|_| CatalogError::StateDatabase)?;
        let mut budget = SeedBudget {
            records: self.config.limits.max_seed_records,
            bytes: self.config.limits.max_seed_bytes,
        };
        let agent_registry = read_agent_registry(options.system_database.as_deref(), &mut budget)?;
        let config_files = config_files(project, &mut budget)?;
        let mut variables = variable_seeds(project, &mut budget)?;
        let mut plan = DriverLoadPlan {
            drivers: Vec::new(),
            items_without_driver: Vec::new(),
            variables_without_driver: Vec::new(),
            agent_registry: AgentRegistrySummary {
                database_selected: options.system_database.is_some(),
                row_count: agent_registry.as_ref().map_or(0, BTreeMap::len),
                constructor_fallback: agent_registry.is_none(),
            },
        };
        let mut cache = BTreeMap::new();
        let mut native_cache = BTreeMap::new();
        let mut fallback_cache = BTreeMap::new();
        let mut descriptor_bytes = 0usize;
        let mut identities = BTreeSet::new();
        for item in &project.items {
            if !identities.insert(item.id) {
                return Err(CatalogError::ProjectTable("duplicate item identity"));
            }
            let Some(name) = item.driver_file.as_ref().filter(|s| !s.is_empty()) else {
                plan.items_without_driver.push(item.id);
                continue;
            };
            let mut driver = PlannedDriver {
                device_id: item.id,
                parent_id: item.parent_id,
                enabled: item.enabled,
                source_driver_file: name.clone(),
                config_data_file: config_files.get(&item.id).cloned(),
                descriptor: None,
                native_agent: None,
                saved_properties: Vec::new(),
                variables: variables.remove(&item.id).unwrap_or_default(),
                encryption: options.encryption.clone(),
                saved_state_bytes: None,
                saved_state_sha256: None,
                saved_default_state: None,
                persistent_json: None,
                licensed_device_guid: None,
                issues: Vec::new(),
            };
            if u32::try_from(item.id).is_err() {
                driver.issues.push(CatalogIssue::InvalidDeviceId);
            }
            let first_descriptor = !cache.contains_key(name);
            let resolved = cache
                .entry(name.clone())
                .or_insert_with(|| self.descriptor(name, &mut native_cache));
            match resolved {
                Ok(descriptor) => {
                    if first_descriptor {
                        descriptor_bytes = descriptor_bytes
                            .saturating_add(descriptor.manifest_xml.len().saturating_mul(3));
                        if descriptor_bytes > self.config.limits.max_descriptor_bytes {
                            return Err(CatalogError::Limit("descriptor bytes"));
                        }
                    }
                    let descriptor = if descriptor.item_name_fallback {
                        let key = (name.clone(), item.name.clone());
                        if !fallback_cache.contains_key(&key) {
                            descriptor_bytes = descriptor_bytes
                                .saturating_add(descriptor.manifest_xml.len().saturating_mul(3));
                            if descriptor_bytes > self.config.limits.max_descriptor_bytes {
                                return Err(CatalogError::Limit("descriptor bytes"));
                            }
                        }
                        fallback_cache
                            .entry(key)
                            .or_insert_with(|| {
                                let mut resolved = (**descriptor).clone();
                                let (implementation, path, issues) = self.resolve_library(
                                    agent_library(&item.name, &agent_registry)
                                        .unwrap_or(&item.name),
                                    &descriptor.lua_implementation,
                                    descriptor.has_lua_script,
                                    &mut native_cache,
                                );
                                resolved.implementation = implementation;
                                resolved.native_module_path = path;
                                resolved.resolution_issues = issues;
                                resolved.item_name_fallback = false;
                                Arc::new(resolved)
                            })
                            .clone()
                    } else {
                        descriptor.clone()
                    };
                    driver.issues.extend(descriptor.resolution_issues.clone());
                    driver.descriptor = Some(descriptor);
                }
                Err(CatalogIssue::MissingPackage) => {
                    if let Some(library) = recovery::registered_native_agent(item, &agent_registry)
                    {
                        let item_bytes = item
                            .name
                            .len()
                            .saturating_add(item.driver_file.as_ref().map_or(0, String::len))
                            .saturating_add(item.created_datetime.as_ref().map_or(0, String::len))
                            .saturating_add(item.modified_datetime.as_ref().map_or(0, String::len))
                            .saturating_add(library.len());
                        budget.charge(1, item_bytes)?;
                        let (implementation, native_module_path, issues) = self.resolve_library(
                            library,
                            &DriverImplementation::Unresolved {
                                reason: CatalogIssue::MissingPackage,
                            },
                            false,
                            &mut native_cache,
                        );
                        driver.issues.extend(issues);
                        driver.native_agent = Some(ResolvedNativeAgent {
                            original_item: item.clone(),
                            registry_database_path: options
                                .system_database
                                .as_ref()
                                .expect("nonempty registry has explicit source")
                                .clone(),
                            library: library.to_owned(),
                            implementation,
                            native_module_path,
                        });
                    } else {
                        driver.issues.push(CatalogIssue::MissingPackage);
                    }
                }
                Err(issue) => driver.issues.push(issue.clone()),
            }
            if let Some(descriptor) = &driver.descriptor
                && let DriverImplementation::Lua {
                    encrypted_scheme: Some(scheme),
                    ..
                } = &descriptor.implementation
            {
                match scheme.as_str() {
                    "1" if options
                        .encryption
                        .as_ref()
                        .and_then(|c| c.legacy_aes_key_path.as_ref())
                        .is_none() =>
                    {
                        driver.issues.push(CatalogIssue::MissingLegacyCredential)
                    }
                    "2" if options.encryption.as_ref().is_none_or(|c| {
                        c.pkcs12_path.is_none() || c.pkcs12_password_path.is_none()
                    }) =>
                    {
                        driver.issues.push(CatalogIssue::MissingPkcs12Credential)
                    }
                    scheme if !matches!(scheme, "0" | "1" | "2") => driver
                        .issues
                        .push(CatalogIssue::UnsupportedEncryptionScheme),
                    _ => {}
                }
            }
            if let (Some(state), Ok(id)) = (&state, u32::try_from(item.id)) {
                match state.read(id, b"[:default:]") {
                    Ok(Some(bytes)) => {
                        budget.charge(1, bytes.len())?;
                        driver.saved_state_bytes = Some(bytes.len());
                        driver.saved_state_sha256 = Some(
                            openssl::sha::sha256(&bytes)
                                .iter()
                                .map(|b| format!("{b:02x}"))
                                .collect(),
                        );
                        let saved_lua_root = std::str::from_utf8(&bytes)
                            .ok()
                            .and_then(|s| roxmltree::Document::parse(s).ok())
                            .is_some_and(|doc| {
                                doc.root_element().has_tag_name("lua_gen_persisting")
                            });
                        if saved_lua_root
                            || driver.descriptor.as_ref().is_some_and(|d| {
                                matches!(d.implementation, DriverImplementation::Lua { .. })
                            })
                        {
                            saved_properties(&bytes, &mut driver, &mut budget)?;
                        }
                        driver.saved_default_state = Some(bytes);
                    }
                    Ok(None) => {}
                    Err(c4_project::Error::Limit { .. }) => {
                        driver.issues.push(CatalogIssue::SavedStateLimit)
                    }
                    Err(_) => driver.issues.push(CatalogIssue::SavedStateReadFailed),
                }
            }
            plan.drivers.push(driver);
        }
        plan.variables_without_driver = variables.into_values().flatten().collect();
        Ok(plan)
    }
}

struct SeedBudget {
    records: usize,
    bytes: usize,
}
impl SeedBudget {
    fn charge(&mut self, records: usize, bytes: usize) -> Result<(), CatalogError> {
        self.records = self
            .records
            .checked_sub(records)
            .ok_or(CatalogError::Limit("seed records"))?;
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or(CatalogError::Limit("seed bytes"))?;
        Ok(())
    }
}
fn table<'a>(project: &'a Project, name: &'static str) -> Result<&'a TableSnapshot, CatalogError> {
    project
        .snapshot
        .tables
        .get(name)
        .ok_or(CatalogError::ProjectTable(name))
}
fn column(table: &TableSnapshot, name: &'static str) -> Result<usize, CatalogError> {
    table
        .columns
        .iter()
        .position(|x| x == name)
        .ok_or(CatalogError::ProjectTable(name))
}
fn integer(row: &[SqlValue], index: usize) -> Result<i64, CatalogError> {
    match row.get(index) {
        Some(SqlValue::Integer(n)) => Ok(*n),
        _ => Err(CatalogError::ProjectTable("integer seed field")),
    }
}
fn bytes(row: &[SqlValue], index: usize) -> Result<&[u8], CatalogError> {
    match row.get(index) {
        Some(SqlValue::Text(s)) => Ok(s),
        _ => Err(CatalogError::ProjectTable("text seed field")),
    }
}
fn config_files(
    project: &Project,
    budget: &mut SeedBudget,
) -> Result<BTreeMap<i64, String>, CatalogError> {
    let t = table(project, "item_properties")?;
    let id = column(t, "item_id")?;
    let name = column(t, "name")?;
    let value = column(t, "value")?;
    let mut values = BTreeMap::new();
    for row in &t.rows {
        if bytes(row, name)? != b"config_data_file" {
            continue;
        }
        let owner = integer(row, id)?;
        let raw = bytes(row, value)?;
        budget.charge(1, raw.len())?;
        let value = std::str::from_utf8(raw)
            .map_err(|_| CatalogError::ProjectTable("config_data_file UTF-8"))?
            .to_owned();
        if values.insert(owner, value).is_some() {
            return Err(CatalogError::ProjectTable("duplicate config_data_file"));
        }
    }
    Ok(values)
}
fn variable_seeds(
    project: &Project,
    budget: &mut SeedBudget,
) -> Result<BTreeMap<i64, Vec<VariableSeed>>, CatalogError> {
    let t = table(project, "variables")?;
    let names = [
        "item_id",
        "variable_id",
        "name",
        "value",
        "type",
        "readonly",
        "hidden",
        "description",
    ];
    let indices = names
        .map(|name| column(t, name))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut values = BTreeMap::<i64, Vec<VariableSeed>>::new();
    let mut identities = BTreeSet::new();
    for row in &t.rows {
        let device_id = integer(row, indices[0])?;
        let variable_id = integer(row, indices[1])?;
        if !identities.insert((device_id, variable_id)) {
            return Err(CatalogError::ProjectTable("duplicate variable identity"));
        }
        let name = bytes(row, indices[2])?;
        let value = bytes(row, indices[3])?;
        let description = match row.get(indices[7]) {
            Some(SqlValue::Null) => None,
            Some(SqlValue::Text(s)) => Some(s.as_slice()),
            _ => return Err(CatalogError::ProjectTable("variable description")),
        };
        budget.charge(
            1,
            name.len()
                .saturating_add(value.len())
                .saturating_add(description.map_or(0, <[u8]>::len)),
        )?;
        values.entry(device_id).or_default().push(VariableSeed {
            device_id,
            variable_id,
            name: name.to_vec(),
            value: value.to_vec(),
            type_tag: integer(row, indices[4])?,
            readonly: integer(row, indices[5])?,
            hidden: integer(row, indices[6])?,
            description: description.map(<[u8]>::to_vec),
        });
    }
    Ok(values)
}
fn saved_properties(
    bytes: &[u8],
    driver: &mut PlannedDriver,
    budget: &mut SeedBudget,
) -> Result<(), CatalogError> {
    let bytes = &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())];
    let Some(text) = std::str::from_utf8(bytes).ok() else {
        driver.issues.push(CatalogIssue::InvalidSavedLuaState);
        return Ok(());
    };
    let Ok(doc) = roxmltree::Document::parse(text) else {
        driver.issues.push(CatalogIssue::InvalidSavedLuaState);
        return Ok(());
    };
    let root = doc.root_element();
    if !root.has_tag_name("lua_gen_persisting") {
        driver.issues.push(CatalogIssue::InvalidSavedLuaState);
        return Ok(());
    }
    if doc.descendants().any(|n| n.ancestors().count() > 128) {
        driver.issues.push(CatalogIssue::InvalidSavedLuaState);
        return Ok(());
    }
    let mut names = BTreeSet::new();
    for (tag, target) in [
        ("JSONPersistentData", &mut driver.persistent_json),
        ("LicensedDeviceGuid", &mut driver.licensed_device_guid),
    ] {
        if let Some(node) = root.children().find(|n| n.has_tag_name(tag)) {
            let value = node.text().unwrap_or("");
            budget.charge(1, value.len())?;
            *target = Some(value.to_owned());
        }
    }
    for property in root
        .children()
        .filter(|n| n.has_tag_name("properties"))
        .flat_map(|n| n.children().filter(|n| n.has_tag_name("property")))
    {
        let name = property
            .children()
            .find(|n| n.has_tag_name("name"))
            .and_then(|n| n.text())
            .unwrap_or("")
            .to_owned();
        let Some(value) = property.children().find(|n| n.has_tag_name("value")) else {
            driver.issues.push(CatalogIssue::InvalidSavedLuaState);
            continue;
        };
        if !names.insert(name.clone()) {
            driver.issues.push(CatalogIssue::DuplicateSavedProperty);
        }
        let encrypted = value
            .attribute("encrypted")
            // pugixml xml_attribute::as_bool accepts leading 1/t/T/y/Y.
            .and_then(|s| s.as_bytes().first())
            .is_some_and(|c| matches!(c, b'1' | b't' | b'T' | b'y' | b'Y'));
        let declared = driver
            .descriptor
            .as_ref()
            .is_some_and(|d| d.metadata.properties.iter().any(|p| p.name == name));
        let raw_value = value.text().unwrap_or("");
        let decrypted_value = if encrypted {
            match driver
                .encryption
                .as_ref()
                .filter(|c| c.pkcs12_path.is_some() && c.pkcs12_password_path.is_some())
            {
                None => {
                    driver.issues.push(CatalogIssue::EncryptedSavedProperty);
                    None
                }
                Some(credentials) => {
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(raw_value)
                        .ok()
                        .and_then(|der| {
                            crate::encryption::decrypt_module(&der, credentials, bytes.len()).ok()
                        })
                        .and_then(|plain| std::str::from_utf8(&plain).ok().map(str::to_owned));
                    if decoded.is_none() {
                        driver
                            .issues
                            .push(CatalogIssue::SavedPropertyDecryptionFailed);
                    }
                    decoded
                }
            }
        } else {
            None
        };
        if !declared && driver.descriptor.is_some() {
            driver.issues.push(CatalogIssue::UndeclaredSavedProperty);
        }
        budget.charge(
            1,
            name.len()
                .saturating_add(raw_value.len())
                .saturating_add(decrypted_value.as_ref().map_or(0, String::len)),
        )?;
        driver.saved_properties.push(SavedProperty {
            name,
            value: raw_value.to_owned(),
            encrypted,
            declared,
            decrypted_value,
        });
    }
    Ok(())
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn reference_name_aliases_match_all_original_lookup_records() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/native-drivers/selector-agent-registry.json"
        ))
        .unwrap();
        let registry = Some(
            source["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    (
                        row["name"].as_str().unwrap().to_owned(),
                        row["library"].as_str().unwrap().to_owned(),
                    )
                })
                .collect(),
        );
        let oracle: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/native-drivers/selector-runtime.json"
        ))
        .unwrap();
        let mut cases = 0;
        for record in oracle["records"].as_array().unwrap() {
            if record["kind"] != "actual-name-lookup" {
                continue;
            }
            let name = record["name"].as_str().unwrap();
            let expected = record["library"].as_str().unwrap();
            assert_eq!(
                agent_library(name, &registry).unwrap_or(""),
                expected,
                "reference name case {name}"
            );
            cases += 1;
        }
        assert!(cases >= 76);
    }

    #[test]
    fn parsed_metadata_and_hash_keep_the_same_bytes_after_path_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("driver.c4i");
        let original = b"<devicedata><name>Snapshot A</name><config><script>error('never executed')</script></config></devicedata>";
        std::fs::write(&path, original).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, "<devicedata><name>Replacement B</name></devicedata>").unwrap();
        let entry = Entry {
            path,
            root_index: 0,
            filename: "driver.c4i".into(),
        };
        let (artifact, package) =
            parse_package_snapshot(&entry, &bytes, PackageLimits::default()).unwrap();
        assert_eq!(package.metadata.name.as_deref(), Some("Snapshot A"));
        assert_eq!(artifact.bytes, original.len() as u64);
        assert_eq!(
            artifact.sha256,
            openssl::sha::sha256(original)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        assert_ne!(artifact.sha256, identity(&entry, 4096).unwrap().sha256);
    }
}
