use crate::{LogLevel, PatternLayout};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

pub const MAX_CONFIG_BYTES: usize = 1024 * 1024;
pub const MAX_INCLUDE_FILES: usize = 64;
pub const MAX_INCLUDE_DEPTH: usize = 16;
pub const MAX_ROTATION_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_BACKUP_INDEX: u32 = 1000;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("logging configuration exceeds {MAX_CONFIG_BYTES} bytes")]
    TooLarge,
    #[error("invalid logging configuration at line {line}: {reason}")]
    Invalid { line: usize, reason: String },
    #[error("logging configuration {}: {source}", path.display())]
    Source {
        path: PathBuf,
        source: Box<ConfigError>,
    },
}

fn invalid<T>(line: usize, reason: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError::Invalid {
        line,
        reason: reason.into(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    Environment,
    Program,
    Default,
    Debug,
    Development,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedConfig {
    pub path: PathBuf,
    pub source: ConfigSource,
}

#[derive(Debug, Clone)]
pub struct Discovery {
    pub logging_dir: PathBuf,
    pub program_name: String,
    pub current_dir: PathBuf,
    pub environment_config: Option<PathBuf>,
}

impl Discovery {
    /// Snapshot process environment inputs. Discovery does not reread them.
    pub fn from_env() -> io::Result<Self> {
        let program_name = std::env::args_os()
            .next()
            .and_then(|arg| Path::new(&arg).file_name().map(|name| name.to_owned()))
            .and_then(|name| name.into_string().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid program name"))?;
        Ok(Self {
            logging_dir: "/etc/logging/".into(),
            program_name,
            current_dir: std::env::current_dir()?,
            environment_config: std::env::var_os("C4_LOG_CONFIG").map(PathBuf::from),
        })
    }

    /// Select an existing path in native precedence order. Actual reads happen
    /// separately, so a malformed higher-priority file never silently falls back.
    pub fn discover(&self) -> Result<Option<SelectedConfig>, ConfigError> {
        let mut components = Path::new(&self.program_name).components();
        if !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || self.program_name.contains('\0')
        {
            return invalid(0, "program_name must be a single nonempty path component");
        }
        if !self.current_dir.is_absolute() {
            return invalid(0, "current_dir must be absolute");
        }
        if let Some(path) = self
            .environment_config
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty())
        {
            let path = self.resolve(path);
            if exists(&path)? {
                return Ok(Some(SelectedConfig {
                    path,
                    source: ConfigSource::Environment,
                }));
            }
        }
        let directory = self.resolve(&self.logging_dir);
        for (path, source) in [
            (
                directory.join(format!("{}.conf", self.program_name)),
                ConfigSource::Program,
            ),
            (directory.join("default.conf"), ConfigSource::Default),
        ] {
            if exists(&path)? {
                return Ok(Some(SelectedConfig { path, source }));
            }
        }

        for ancestor in self
            .current_dir
            .ancestors()
            .take_while(|p| p.parent().is_some())
        {
            let path = ancestor.join("loggerDebug.conf");
            if exists(&path)? {
                return Ok(Some(SelectedConfig {
                    path,
                    source: ConfigSource::Debug,
                }));
            }
        }
        // Stop at the nearest marker, including when its config is absent. With
        // no marker the search still probes root/c4shared/loggerDebug.conf.
        for ancestor in self.current_dir.ancestors() {
            if ancestor.parent().is_none() || exists(&ancestor.join("cmake-modules"))? {
                let path = ancestor.join("c4shared/loggerDebug.conf");
                return Ok(if exists(&path)? {
                    Some(SelectedConfig {
                        path,
                        source: ConfigSource::Development,
                    })
                } else {
                    None
                });
            }
        }
        Ok(None)
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_owned()
        } else {
            self.current_dir.join(path)
        }
    }
}

fn exists(path: &Path) -> Result<bool, ConfigError> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Stdout,
    Stderr,
    File(PathBuf),
    RollingFile { path: PathBuf, rotation: Rotation },
    Syslog(crate::syslog::SyslogConfig),
}

/// Explicit, bounded rollover policy. This is a supported log4cplus property
/// subset; these limits and the rollover timing are local implementation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rotation {
    max_file_size: u64,
    max_backup_index: u32,
    compress: bool,
}

impl Rotation {
    pub fn new(
        max_file_size: u64,
        max_backup_index: u32,
        compress: bool,
    ) -> Result<Self, ConfigError> {
        if !(1..=MAX_ROTATION_BYTES).contains(&max_file_size) {
            return invalid(
                0,
                format!("MaxFileSize must be between 1 and {MAX_ROTATION_BYTES} bytes"),
            );
        }
        if !(1..=MAX_BACKUP_INDEX).contains(&max_backup_index) {
            return invalid(
                0,
                format!("MaxBackupIndex must be between 1 and {MAX_BACKUP_INDEX}"),
            );
        }
        Ok(Self {
            max_file_size,
            max_backup_index,
            compress,
        })
    }

    pub fn max_file_size(self) -> u64 {
        self.max_file_size
    }
    pub fn max_backup_index(self) -> u32 {
        self.max_backup_index
    }
    pub fn compress(self) -> bool {
        self.compress
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppenderConfig {
    pub output: Output,
    pub layout: PatternLayout,
    pub threshold: LogLevel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggerConfig {
    pub level: Option<LogLevel>,
    pub appenders: Vec<String>,
    pub additive: bool,
}

impl Default for LoggerConfig {
    fn default() -> Self {
        Self {
            level: None,
            appenders: Vec::new(),
            additive: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuration {
    pub root_level: LogLevel,
    pub root_appenders: Vec<String>,
    pub loggers: BTreeMap<String, LoggerConfig>,
    pub appenders: BTreeMap<String, AppenderConfig>,
    pub threshold: LogLevel,
}

impl Default for Configuration {
    /// The empty Rust configuration is silent. This is local fallback policy,
    /// not a default level from the deployed controller.
    fn default() -> Self {
        Self {
            root_level: LogLevel::DEBUG,
            root_appenders: Vec::new(),
            loggers: BTreeMap::new(),
            appenders: BTreeMap::new(),
            threshold: LogLevel::ALL,
        }
    }
}

impl Configuration {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        Self::from_properties(IncludeLoader::new(None)?.load(path, 0)?)
    }

    /// Read an offline filesystem tree without following absolute include paths
    /// onto the host. All loaded canonical paths must stay below this root.
    pub fn load_with_include_root(path: &Path, root: &Path) -> Result<Self, ConfigError> {
        Self::from_properties(IncludeLoader::new(Some(root))?.load(path, 0)?)
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        Self::from_properties(Properties::parse(text)?)
    }

    fn from_properties(mut properties: Properties) -> Result<Self, ConfigError> {
        let mut config = Self::default();
        if let Some(value) = properties.take_alias("rootLogger", "rootCategory")? {
            let (level, appenders) = logger_value(&value)?;
            config.root_level = level.ok_or_else(|| ConfigError::Invalid {
                line: value.line,
                reason: "root logger cannot inherit its level".into(),
            })?;
            config.root_appenders = appenders;
        }
        if let Some(value) = properties.take("threshold") {
            config.threshold = level_value(&value)?;
        }
        let logger_names: BTreeSet<String> = properties
            .values
            .keys()
            .filter_map(|key| {
                key.strip_prefix("logger.")
                    .or_else(|| key.strip_prefix("category."))
                    .or_else(|| key.strip_prefix("additivity."))
                    .map(str::to_owned)
            })
            .collect();
        for name in logger_names {
            validate_name(&name, 0, "logger")?;
            let mut logger = LoggerConfig::default();
            if let Some(value) =
                properties.take_alias(&format!("logger.{name}"), &format!("category.{name}"))?
            {
                (logger.level, logger.appenders) = logger_value(&value)?;
            }
            if let Some(value) = properties.take(&format!("additivity.{name}")) {
                logger.additive = bool_value(&value)?;
            }
            config.loggers.insert(name, logger);
        }
        let appender_names: Vec<String> = properties
            .values
            .keys()
            .filter_map(|key| {
                key.strip_prefix("appender.")
                    .filter(|name| !name.contains('.'))
                    .map(str::to_owned)
            })
            .collect();
        for name in appender_names {
            validate_name(&name, 0, "appender")?;
            let prefix = format!("appender.{name}");
            let class = properties.take(&prefix).expect("collected property");
            let output = match class.text.as_str() {
                "log4cplus::SysLogAppender" => {
                    use crate::syslog::{SyslogConfig, SyslogEndpoint};
                    let ident = properties.take(&format!("{prefix}.ident")).ok_or_else(|| {
                        ConfigError::Invalid {
                            line: class.line,
                            reason: format!("{prefix}.ident is required"),
                        }
                    })?;
                    let facility = properties
                        .take(&format!("{prefix}.facility"))
                        .map(|value| facility_value(&value))
                        .transpose()?
                        .unwrap_or(1);
                    let host = properties
                        .take_alias(&format!("{prefix}.host"), &format!("{prefix}.SyslogHost"))?;
                    let socket = properties.take(&format!("{prefix}.Socket"));
                    let port = properties.take(&format!("{prefix}.port"));
                    if let Some(value) = properties.take(&format!("{prefix}.udp"))
                        && !bool_value(&value)?
                    {
                        return invalid(value.line, "TCP syslog is unsupported");
                    }
                    let endpoint = if let Some(host) = host.filter(|value| !value.text.is_empty()) {
                        if socket.is_some() {
                            return invalid(host.line, "syslog host and Socket conflict");
                        }
                        let ip = host.text.parse::<std::net::IpAddr>().map_err(|_| {
                            ConfigError::Invalid {
                                line: host.line,
                                reason: "syslog host must be a numeric IP address".into(),
                            }
                        })?;
                        let port = port
                            .map(|value| {
                                value.text.parse::<u16>().map_err(|_| ConfigError::Invalid {
                                    line: value.line,
                                    reason: "invalid syslog port".into(),
                                })
                            })
                            .transpose()?
                            .unwrap_or(514);
                        SyslogEndpoint::Udp(std::net::SocketAddr::new(ip, port))
                    } else {
                        if port.is_some() {
                            return invalid(class.line, "syslog port requires a host");
                        }
                        socket.map_or_else(SyslogEndpoint::default, |value| {
                            SyslogEndpoint::Local(value.text.into())
                        })
                    };
                    Output::Syslog(SyslogConfig::new(endpoint, ident.text, facility).map_err(
                        |error| ConfigError::Invalid {
                            line: class.line,
                            reason: error.to_string(),
                        },
                    )?)
                }
                "log4cplus::ConsoleAppender" => {
                    match properties.take(&format!("{prefix}.LogToStdErr")) {
                        Some(value) if bool_value(&value)? => Output::Stderr,
                        _ => Output::Stdout,
                    }
                }
                "log4cplus::FileAppender"
                | "log4cplus::RollingFileAppender"
                | "log4cplus::CompressingFileAppender" => {
                    let file = properties.take(&format!("{prefix}.File")).ok_or_else(|| {
                        ConfigError::Invalid {
                            line: class.line,
                            reason: format!("{prefix}.File is required"),
                        }
                    })?;
                    if file.text.is_empty() || file.text.contains(['\0', '\r', '\n']) {
                        return invalid(file.line, "invalid appender file path");
                    }
                    if let Some(value) = properties.take(&format!("{prefix}.Append"))
                        && !bool_value(&value)?
                    {
                        return invalid(value.line, "truncating file appenders are unsupported");
                    }
                    if class.text == "log4cplus::FileAppender" {
                        Output::File(file.text.into())
                    } else {

                        let size = properties
                            .take(&format!("{prefix}.MaxFileSize"))
                            .ok_or_else(|| ConfigError::Invalid {
                                line: class.line,
                                reason: format!("{prefix}.MaxFileSize is required"),
                            })?;
                        let count = properties
                            .take(&format!("{prefix}.MaxBackupIndex"))
                            .ok_or_else(|| ConfigError::Invalid {
                                line: class.line,
                                reason: format!("{prefix}.MaxBackupIndex is required"),
                            })?;
                        let max_file_size = size_value(&size)?;
                        let max_backup_index =
                            count
                                .text
                                .parse::<u32>()
                                .map_err(|_| ConfigError::Invalid {
                                    line: count.line,
                                    reason: "invalid MaxBackupIndex".into(),
                                })?;
                        let compress = class.text == "log4cplus::CompressingFileAppender";
                        if compress {
                            let command = properties
                                .take(&format!("{prefix}.CompressionCmd"))
                                .ok_or_else(|| ConfigError::Invalid {
                                    line: class.line,
                                    reason: format!("{prefix}.CompressionCmd=gzip is required"),
                                })?;
                            if command.text != "gzip" {
                                return invalid(
                                    command.line,
                                    "only in-process gzip compression is supported",
                                );
                            }
                        }
                        let rotation = Rotation::new(max_file_size, max_backup_index, compress)?;
                        Output::RollingFile {
                            path: file.text.into(),
                            rotation,
                        }
                    }
                }
                _ => {
                    return invalid(
                        class.line,
                        format!("unsupported appender class {}", class.text),
                    );
                }
            };
            let layout = match properties.take(&format!("{prefix}.layout")) {
                Some(value) if value.text == "log4cplus::SimpleLayout" => {
                    PatternLayout::parse("%p - %m%n").expect("supported static pattern")
                }
                value => {
                    if let Some(value) = value
                        && value.text != "log4cplus::PatternLayout"
                    {
                        return invalid(value.line, format!("unsupported layout {}", value.text));
                    }
                    let pattern = properties
                        .take(&format!("{prefix}.layout.ConversionPattern"))
                        .unwrap_or_else(|| Property {
                            text: "%m%n".into(),
                            line: class.line,
                        });
                    PatternLayout::parse(&pattern.text).map_err(|error| ConfigError::Invalid {
                        line: pattern.line,
                        reason: error.to_string(),
                    })?
                }
            };
            let threshold = properties
                .take(&format!("{prefix}.Threshold"))
                .map(|value| level_value(&value))
                .transpose()?
                .unwrap_or(LogLevel::ALL);
            config.appenders.insert(
                name,
                AppenderConfig {
                    output,
                    layout,
                    threshold,
                },
            );
        }
        if let Some((key, value)) = properties.values.first_key_value() {
            return invalid(value.line, format!("unsupported property log4cplus.{key}"));
        }
        for name in config
            .root_appenders
            .iter()
            .chain(config.loggers.values().flat_map(|logger| &logger.appenders))
        {
            if !config.appenders.contains_key(name) {
                return invalid(0, format!("undefined appender {name}"));
            }
        }
        // A cached descriptor must never be shared between different rollover
        // policies for the same path. Relative aliases/symlinks require a trusted
        // directory; we do not claim cross-process or external-rotation locking.
        let mut file_outputs = BTreeMap::new();
        for appender in config.appenders.values() {
            let path = match &appender.output {
                Output::File(path) | Output::RollingFile { path, .. } => path,
                _ => continue,
            };
            if let Some(previous) = file_outputs.insert(path, &appender.output)
                && previous != &appender.output
            {
                return invalid(
                    0,
                    "appenders sharing a file must use the same rollover policy",
                );
            }
        }
        Ok(config)
    }
}

fn validate_name(name: &str, line: usize, kind: &str) -> Result<(), ConfigError> {
    if name.len() > crate::MAX_CATEGORY_BYTES
        || name.is_empty()
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
        || name.contains(',')
    {
        return invalid(line, format!("invalid {kind} name"));
    }
    Ok(())
}

fn level_value(value: &Property) -> Result<LogLevel, ConfigError> {
    value.text.parse().map_err(|_| ConfigError::Invalid {
        line: value.line,
        reason: format!("invalid level {}", value.text),
    })
}

fn bool_value(value: &Property) -> Result<bool, ConfigError> {
    if value.text.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if value.text.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        invalid(value.line, "expected true or false")
    }
}

fn facility_value(value: &Property) -> Result<u8, ConfigError> {
    match value.text.to_ascii_lowercase().as_str() {
        "kern" => Ok(0),
        "user" => Ok(1),
        "mail" => Ok(2),
        "daemon" => Ok(3),
        "auth" => Ok(4),
        "syslog" => Ok(5),
        "lpr" => Ok(6),
        "news" => Ok(7),
        "uucp" => Ok(8),
        "cron" => Ok(9),
        "authpriv" => Ok(10),
        "ftp" => Ok(11),
        "ntp" => Ok(12),
        "security" => Ok(13),
        "console" => Ok(14),
        "local0" => Ok(16),
        "local1" => Ok(17),
        "local2" => Ok(18),
        "local3" => Ok(19),
        "local4" => Ok(20),
        "local5" => Ok(21),
        "local6" => Ok(22),
        "local7" => Ok(23),
        _ => invalid(value.line, "unsupported syslog facility"),
    }
}

fn size_value(value: &Property) -> Result<u64, ConfigError> {
    let text = value.text.trim();
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let number = text[..end]
        .parse::<u64>()
        .map_err(|_| ConfigError::Invalid {
            line: value.line,
            reason: "invalid MaxFileSize".into(),
        })?;
    let multiplier = match text[end..].trim().to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "KB" => 1024,
        "MB" => 1024 * 1024,
        _ => return invalid(value.line, "MaxFileSize accepts bytes, KB or MB"),
    };
    number
        .checked_mul(multiplier)
        .filter(|bytes| (1..=MAX_ROTATION_BYTES).contains(bytes))
        .ok_or_else(|| ConfigError::Invalid {
            line: value.line,
            reason: format!("MaxFileSize must be between 1 and {MAX_ROTATION_BYTES} bytes"),
        })
}

fn logger_value(value: &Property) -> Result<(Option<LogLevel>, Vec<String>), ConfigError> {
    let mut parts = value.text.split(',').map(str::trim);
    let level = parts.next().unwrap_or("");
    let level = if level.is_empty()
        || ["INHERITED", "NULL", "NOT_SET"]
            .iter()
            .any(|s| level.eq_ignore_ascii_case(s))
    {
        None
    } else {
        let parsed = level_value(&Property {
            text: level.into(),
            line: value.line,
        })?;
        (parsed != LogLevel::NOT_SET).then_some(parsed)
    };
    let mut appenders = Vec::new();
    for name in parts {
        validate_name(name, value.line, "appender")?;
        if appenders.iter().any(|other| other == name) {
            return invalid(value.line, "duplicate appender reference");
        }
        appenders.push(name.into());
    }
    Ok((level, appenders))
}

#[derive(Debug, Clone)]
struct Property {
    text: String,
    line: usize,
}

struct IncludeLoader {
    root: Option<PathBuf>,
    stack: BTreeSet<PathBuf>,
    files: usize,
    bytes: usize,
}

impl IncludeLoader {
    fn new(root: Option<&Path>) -> Result<Self, ConfigError> {
        Ok(Self {
            root: root.map(fs::canonicalize).transpose()?,
            stack: BTreeSet::new(),
            files: 0,
            bytes: 0,
        })
    }

    fn load(&mut self, path: &Path, depth: usize) -> Result<Properties, ConfigError> {
        let canonical = fs::canonicalize(path)?;
        if self
            .root
            .as_ref()
            .is_some_and(|root| !canonical.starts_with(root))
        {
            return invalid(0, "include escapes the configured filesystem root");
        }
        if depth > MAX_INCLUDE_DEPTH || self.files >= MAX_INCLUDE_FILES {
            return invalid(0, "configuration include depth/file limit exceeded");
        }
        if !self.stack.insert(canonical.clone()) {
            return invalid(0, "configuration include cycle");
        }
        self.files += 1;
        let result = self.load_contents(&canonical, depth);
        self.stack.remove(&canonical);
        result.map_err(|source| match source {
            ConfigError::TooLarge => ConfigError::TooLarge,
            source => ConfigError::Source {
                path: canonical,
                source: Box::new(source),
            },
        })
    }

    fn load_contents(&mut self, path: &Path, depth: usize) -> Result<Properties, ConfigError> {
        let text = read_config(path, MAX_CONFIG_BYTES.saturating_sub(self.bytes))?;
        self.bytes += text.len();
        let mut result = Properties {
            values: BTreeMap::new(),
        };
        let mut local_keys = BTreeSet::new();
        let mut chunk = String::new();
        let mut continuing = false;
        for line in text.lines() {
            let trimmed = line.trim();
            let include = if !continuing {
                trimmed
                    .strip_prefix("include")
                    .filter(|tail| tail.starts_with(char::is_whitespace))
            } else {
                None
            };
            if let Some(tail) = include {
                merge_chunk(&mut result, &mut chunk, &mut local_keys)?;
                let name = unescape(tail.trim(), 0)?;
                if name.is_empty() || name.contains(['\0', '\r', '\n']) {
                    return invalid(0, "invalid include filename");
                }
                let requested = Path::new(&name);
                let included = if requested.is_absolute() {
                    match &self.root {
                        Some(root) => root.join(requested.strip_prefix("/").map_err(|_| {
                            ConfigError::Invalid {
                                line: 0,
                                reason: "invalid absolute include filename".into(),
                            }
                        })?),
                        None => requested.to_owned(),
                    }
                } else {
                    path.parent()
                        .expect("canonical file parent")
                        .join(requested)
                };
                let properties = self.load(&included, depth + 1)?;
                merge_properties(&mut result, properties);
            } else {
                chunk.push_str(line);
                chunk.push('\n');
            }
            continuing = if continuing || !(trimmed.is_empty() || trimmed.starts_with(['#', '!'])) {
                trimmed.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
            } else {
                false
            };
        }
        merge_chunk(&mut result, &mut chunk, &mut local_keys)?;
        Ok(result)
    }
}

fn read_config(path: &Path, budget: usize) -> Result<String, ConfigError> {
    if !fs::metadata(path)?.is_file() {
        return invalid(0, "configuration path must be a regular file");
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return invalid(0, "configuration path must be a regular file");
    }
    if file.metadata()?.len() > budget as u64 {
        return Err(ConfigError::TooLarge);
    }
    let mut text = String::new();
    file.take(budget as u64 + 1).read_to_string(&mut text)?;
    if text.len() > budget {
        return Err(ConfigError::TooLarge);
    }
    Ok(text)
}

fn merge_chunk(
    result: &mut Properties,
    chunk: &mut String,
    local_keys: &mut BTreeSet<String>,
) -> Result<(), ConfigError> {
    let properties = Properties::parse(chunk)?;
    for (key, value) in &properties.values {
        if !local_keys.insert(key.clone()) {
            return invalid(value.line, "duplicate property in one file");
        }
    }
    merge_properties(result, properties);
    chunk.clear();
    Ok(())
}

fn merge_properties(result: &mut Properties, properties: Properties) {
    // Class replacement retains generic layout/threshold properties, while
    // removing options owned by the replaced appender class. This is explicit
    // subset policy for the deployed default -> application override pattern.
    for (key, value) in &properties.values {
        if key
            .strip_prefix("appender.")
            .is_some_and(|name| !name.contains('.'))
            && result
                .values
                .get(key)
                .is_some_and(|old| old.text != value.text)
        {
            for option in [
                "File",
                "Append",
                "MaxFileSize",
                "MaxBackupIndex",
                "CompressionCmd",
                "LogToStdErr",
                "ident",
                "facility",
                "host",
                "SyslogHost",
                "port",
                "udp",
                "Socket",
            ] {
                result.values.remove(&format!("{key}.{option}"));
            }
        }
    }
    result.values.extend(properties.values);
}
struct Properties {
    values: BTreeMap<String, Property>,
}

impl Properties {
    fn parse(text: &str) -> Result<Self, ConfigError> {
        if text.len() > MAX_CONFIG_BYTES {
            return Err(ConfigError::TooLarge);
        }
        if text.contains('\0') {
            return invalid(0, "NUL byte");
        }
        let mut values = BTreeMap::new();
        let mut pending = String::new();
        let mut continuing = false;
        let mut first_line = 0;
        for (index, physical) in text.lines().enumerate() {
            let line = physical.trim();
            if !continuing {
                if line.is_empty() || line.starts_with(['#', '!']) {
                    continue;
                }
                first_line = index + 1;
            }
            pending.push_str(line);
            if pending.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
                pending.pop();
                continuing = true;
                continue;
            }
            continuing = false;
            let (key, value) = pending
                .split_once('=')
                .ok_or_else(|| ConfigError::Invalid {
                    line: first_line,
                    reason: "expected key=value".into(),
                })?;
            let key =
                key.trim()
                    .strip_prefix("log4cplus.")
                    .ok_or_else(|| ConfigError::Invalid {
                        line: first_line,
                        reason: "expected log4cplus property prefix".into(),
                    })?;
            if key.is_empty() || key.contains('\\') || key.chars().any(char::is_whitespace) {
                return invalid(first_line, "invalid property key");
            }
            let value = unescape(value.trim(), first_line)?;
            if value.contains("${") {
                return invalid(first_line, "property interpolation is unsupported");
            }
            if values
                .insert(
                    key.into(),
                    Property {
                        text: value,
                        line: first_line,
                    },
                )
                .is_some()
            {
                return invalid(first_line, "duplicate property");
            }
            pending.clear();
        }
        if continuing {
            return invalid(first_line, "unterminated continuation");
        }
        Ok(Self { values })
    }

    fn take(&mut self, key: &str) -> Option<Property> {
        self.values.remove(key)
    }
    fn take_alias(&mut self, first: &str, second: &str) -> Result<Option<Property>, ConfigError> {
        match (self.take(first), self.take(second)) {
            (Some(first), Some(_)) => invalid(first.line, "conflicting property aliases"),
            (first, second) => Ok(first.or(second)),
        }
    }
}

fn unescape(text: &str, line: usize) -> Result<String, ConfigError> {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        output.push(match chars.next() {
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some(character @ ('\\' | '=' | ':' | ' ' | '#' | '!')) => character,
            _ => return invalid(line, "unsupported property escape"),
        });
    }
    Ok(output)
}
