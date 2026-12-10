//! Versioned deployment configuration. Loading and validation never start a VM
//! or bind a socket. Native configuration formats remain a separate boundary.
use crate::{Command, Result, authorization::AuthOptions};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    pub schema_version: u32,
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    #[serde(default = "default_clients")]
    pub max_clients: usize,
    #[serde(default = "default_message_bytes")]
    pub max_message_bytes: usize,
    #[serde(default = "default_compression_threshold")]
    pub compression_threshold: usize,
    pub unix_socket: Option<PathBuf>,
    pub working_project: Option<PathBuf>,
    #[serde(default)]
    pub reference_version: bool,
    pub composer_config: Option<PathBuf>,
    pub tls: Option<TlsConfig>,
    pub password_db: Option<PathBuf>,
    pub auth_ca: Option<PathBuf>,
    pub auth_crl: Option<PathBuf>,
    pub auth_reload_interval_ms: Option<u64>,
    pub driver_config: Option<PathBuf>,
    pub driver_worker: Option<PathBuf>,
    pub driver_effects: Option<PathBuf>,
    /// Allocate a fresh effects journal for each service start.
    pub driver_effects_directory: Option<PathBuf>,
    pub program_config: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    pub listen: SocketAddr,
    pub certificate: PathBuf,
    pub private_key: PathBuf,
    pub client_ca: PathBuf,
}

fn default_listen() -> SocketAddr {
    "127.0.0.1:15020".parse().expect("literal address")
}
fn default_clients() -> usize {
    32
}
fn default_message_bytes() -> usize {
    2 * 1024 * 1024
}
fn default_compression_threshold() -> usize {
    51_200
}

fn resolve(path: &mut Option<PathBuf>, base: &Path) -> Result<()> {
    if let Some(path) = path {
        if path.as_os_str().is_empty() {
            return Err("configuration paths cannot be empty".into());
        }
        if path.is_relative() {
            *path = base.join(&*path);
        }
    }
    Ok(())
}

impl ServiceConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let path = fs::canonicalize(path)?;
        if !fs::metadata(&path)?.is_file() {
            return Err("service configuration must be a regular file".into());
        }
        let mut config: Self = serde_json::from_slice(&crate::read_bounded(&path, 1024 * 1024)?)?;
        if config.schema_version != 1 {
            return Err("unsupported service configuration schema_version (expected 1)".into());
        }
        crate::server::ServerLimits {
            max_clients: config.max_clients,
            max_message_bytes: config.max_message_bytes,
            compression_threshold: config.compression_threshold,
        }
        .validate()?;
        if config.tls.is_none()
            && (config.password_db.is_some()
                || config.auth_ca.is_some()
                || config.auth_crl.is_some())
        {
            return Err("password_db and auth_ca require a TLS listener".into());
        }
        if config.auth_crl.is_some() && config.auth_ca.is_none() {
            return Err("auth_crl requires auth_ca".into());
        }
        if config.auth_reload_interval_ms.is_some() && config.auth_ca.is_none() {
            return Err("auth_reload_interval_ms requires auth_ca".into());
        }
        if config.driver_config.is_none()
            && (config.driver_worker.is_some()
                || config.driver_effects.is_some()
                || config.driver_effects_directory.is_some())
        {
            return Err("driver_worker and driver_effects require driver_config".into());
        }
        if config.driver_effects.is_some() && config.driver_effects_directory.is_some() {
            return Err("select driver_effects or driver_effects_directory, not both".into());
        }
        if config
            .tls
            .as_ref()
            .is_some_and(|tls| tls.listen == config.listen && tls.listen.port() != 0)
        {
            return Err("plain and TLS listeners must have different addresses".into());
        }
        let base = path.parent().expect("canonical file parent");
        for field in [
            &mut config.unix_socket,
            &mut config.working_project,
            &mut config.composer_config,
            &mut config.password_db,
            &mut config.auth_ca,
            &mut config.auth_crl,
            &mut config.driver_config,
            &mut config.driver_worker,
            &mut config.driver_effects,
            &mut config.driver_effects_directory,
            &mut config.program_config,
        ] {
            resolve(field, base)?;
        }
        config.working_project = Some(crate::startup_project::resolve(
            config.working_project.as_deref(),
        )?);
        if let Some(tls) = &mut config.tls {
            for field in [
                &mut tls.certificate,
                &mut tls.private_key,
                &mut tls.client_ca,
            ] {
                if field.as_os_str().is_empty() {
                    return Err("TLS paths cannot be empty".into());
                }
                if field.is_relative() {
                    *field = base.join(&*field);
                }
            }
        }
        Ok(config)
    }

    pub fn validate_files(&self) -> Result<()> {
        let mut inputs = BTreeSet::new();
        if let Some(project) = &self.working_project {
            crate::startup_project::validate(project)?;
            // Reserve missing projects too, so sockets/journals cannot claim
            // the path that startup will initialize.
            inputs.insert(crate::startup_project::resolve(Some(project))?);
        }
        for path in [
            &self.composer_config,
            &self.password_db,
            &self.auth_ca,
            &self.auth_crl,
            &self.driver_config,
            &self.driver_worker,
            &self.program_config,
        ]
        .into_iter()
        .flatten()
        {
            if !fs::metadata(path)?.is_file() {
                return Err("configured input must be a regular file".into());
            }
            inputs.insert(fs::canonicalize(path)?);
        }
        if let Some(path) = &self.composer_config {
            let composer = crate::composer_connectivity::ComposerConfig::load(path)?;
            composer.validate_listeners(self.listen, self.tls.as_ref().map(|tls| tls.listen))?;
        }
        if let Some(path) = &self.program_config {
            crate::program_config::load(path)?;
        }
        if let Some(path) = &self.driver_config {
            let specs = crate::driver_manager::read_specs(path)?;
            let worker = self
                .driver_worker
                .clone()
                .unwrap_or(std::env::current_exe()?.with_file_name("c4-driver-worker"));
            crate::driver_manager::validate_specs(&specs, &worker)?;
        }
        if let Some(tls) = &self.tls {
            let certificate = crate::read_bounded(&tls.certificate, 4 << 20)?;
            let key_metadata = fs::metadata(&tls.private_key)?;
            if !key_metadata.is_file() || key_metadata.permissions().mode() & 0o077 != 0 {
                return Err(
                    "TLS private key must be a private regular file (mode 0600 or 0400)".into(),
                );
            }
            let key = zeroize::Zeroizing::new(crate::read_bounded(&tls.private_key, 4 << 20)?);
            let ca = crate::read_bounded(&tls.client_ca, 4 << 20)?;
            c4_tls::TlsAcceptor::from_pem(&certificate, &key, &ca, c4_tls::TlsLimits::default())?;
            for path in [&tls.certificate, &tls.private_key, &tls.client_ca] {
                inputs.insert(fs::canonicalize(path)?);
            }
        }
        AuthOptions::new(self.password_db.clone(), self.auth_ca.clone())
            .with_crl_file(self.auth_crl.clone())
            .with_reload_interval(self.auth_reload_interval_ms)
            .load()?;
        if let Some(directory) = &self.driver_effects_directory {
            let metadata = fs::metadata(directory)?;
            if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
                return Err(
                    "driver_effects_directory must be an existing private directory (mode 0700)"
                        .into(),
                );
            }
        }
        let mut outputs = BTreeSet::new();
        for path in [&self.unix_socket, &self.driver_effects]
            .into_iter()
            .flatten()
        {
            if fs::symlink_metadata(path).is_ok() {
                return Err("socket and effects outputs must not already exist".into());
            }
            let parent = path.parent().ok_or("output path requires a parent")?;
            let parent = fs::canonicalize(parent)?;
            if !fs::metadata(&parent)?.is_dir() {
                return Err("output parent must be a directory".into());
            }
            if fs::metadata(&parent)?.permissions().mode() & 0o077 != 0 {
                return Err(
                    "socket and effects parent directories must be private (mode 0700)".into(),
                );
            }
            let identity = parent.join(path.file_name().ok_or("output requires a file name")?);
            if inputs.contains(&identity) || !outputs.insert(identity) {
                return Err(
                    "configured output paths must be distinct from inputs and each other".into(),
                );
            }
        }
        Ok(())
    }

    pub fn into_command(self) -> Command {
        let driver_effects = self.driver_effects.or_else(|| {
            self.driver_effects_directory.map(|directory| {
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                directory.join(format!("effects-{}-{timestamp}.jsonl", std::process::id()))
            })
        });
        let (tls_listen, tls_cert, tls_key, tls_client_ca) = self
            .tls
            .map(|tls| {
                (
                    Some(tls.listen),
                    Some(tls.certificate),
                    Some(tls.private_key),
                    Some(tls.client_ca),
                )
            })
            .unwrap_or_default();
        Command::Serve {
            auth: AuthOptions::new(self.password_db, self.auth_ca)
                .with_crl_file(self.auth_crl)
                .with_reload_interval(self.auth_reload_interval_ms),
            listen: self.listen,
            max_clients: self.max_clients,
            max_message_bytes: self.max_message_bytes,
            compression_threshold: self.compression_threshold,
            unix_socket: self.unix_socket,
            working_project: self.working_project,
            reference_version: self.reference_version,
            composer_config: self.composer_config,
            tls_listen,
            tls_cert,
            tls_key,
            tls_client_ca,
            driver_config: self.driver_config,
            driver_worker: self.driver_worker,
            driver_effects,
            program_config: self.program_config,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "c4-service-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Self(path)
        }
        fn write(&self, value: &str) -> PathBuf {
            let path = self.0.join("service.json");
            fs::write(&path, value).unwrap();
            path
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn minimal_config_validates_without_creating_outputs() {
        let scratch = Scratch::new();
        let path = scratch.write(r#"{"schema_version":1,"unix_socket":"director.sock"}"#);
        let config = ServiceConfig::load(&path).unwrap();
        assert_eq!(
            config.working_project.as_ref().unwrap(),
            &std::env::current_dir()
                .unwrap()
                .canonicalize()
                .unwrap()
                .join("project.db")
        );
        assert_eq!(
            config.unix_socket.as_ref().unwrap(),
            &scratch.0.canonicalize().unwrap().join("director.sock")
        );
        config.validate_files().unwrap();
        assert!(!scratch.0.join("director.sock").exists());
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    }
    #[test]
    fn missing_project_validates_without_creation_but_conflicting_outputs_fail() {
        let scratch = Scratch::new();
        let path = scratch.write(r#"{"schema_version":1,"working_project":"new.db"}"#);
        let config = ServiceConfig::load(&path).unwrap();
        assert_eq!(
            config.working_project.as_ref().unwrap(),
            &scratch.0.canonicalize().unwrap().join("new.db")
        );
        config.validate_files().unwrap();
        assert!(!scratch.0.join("new.db").exists());
        let path = scratch
            .write(r#"{"schema_version":1,"working_project":"new.db","unix_socket":"new.db"}"#);
        assert!(
            ServiceConfig::load(&path)
                .unwrap()
                .validate_files()
                .is_err()
        );
        assert!(!scratch.0.join("new.db").exists());
    }
    #[test]
    fn composer_configuration_resolves_and_validates_before_listening() {
        let scratch = Scratch::new();
        fs::write(
            scratch.0.join("composer.json"),
            r#"{"name":"Test","uuid":"synthetic"}"#,
        )
        .unwrap();
        let path = scratch.write(r#"{"schema_version":1,"composer_config":"composer.json"}"#);
        let config = ServiceConfig::load(&path).unwrap();
        assert_eq!(
            config.composer_config.as_ref().unwrap(),
            &scratch.0.canonicalize().unwrap().join("composer.json")
        );
        config.validate_files().unwrap();
        fs::write(scratch.0.join("composer.json"), r#"{"name":"Test","uuid":"synthetic","discovery":{"interface":"127.0.0.1","usn":"c4:director:test"}}"#).unwrap();
        assert!(
            config
                .validate_files()
                .unwrap_err()
                .to_string()
                .contains("port 5020")
        );
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
    }
    #[test]
    fn rejects_typos_invalid_bounds_and_auth_without_tls() {
        let scratch = Scratch::new();
        for value in [
            r#"{"schema_version":2}"#,
            r#"{"schema_version":1,"listne":"127.0.0.1:1"}"#,
            r#"{"schema_version":1,"max_clients":0}"#,
            r#"{"schema_version":1,"max_message_bytes":16777217}"#,
            r#"{"schema_version":1,"auth_ca":"ca.pem"}"#,
            r#"{"schema_version":1,"driver_effects":"effects"}"#,
            r#"{"schema_version":1,"working_project":""}"#,
        ] {
            assert!(
                ServiceConfig::load(&scratch.write(value)).is_err(),
                "{value}"
            );
        }
    }
    #[test]
    fn refuses_existing_output_and_public_parent() {
        let scratch = Scratch::new();
        let path = scratch.write(r#"{"schema_version":1,"unix_socket":"director.sock"}"#);
        let config = ServiceConfig::load(&path).unwrap();
        fs::write(scratch.0.join("director.sock"), "retain").unwrap();
        assert!(config.validate_files().is_err());
        fs::remove_file(scratch.0.join("director.sock")).unwrap();
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(config.validate_files().is_err());
    }
}
