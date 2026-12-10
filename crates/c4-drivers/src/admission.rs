//! Read-only validation of driver packages and provisioned host capabilities.
//!
//! This is deliberately independent of a Lua VM and of the selected worker
//! executable. Package execution, callbacks, socket binds, persistence opens,
//! and per-device directory creation belong to worker startup.
use crate::{DriverPackage, RuntimeConfig, Script};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::Path,
};
use thiserror::Error;

/// Admission diagnostics contain fixed reasons, never credential paths,
/// passwords, decrypted source, or upstream parser error strings.
#[derive(Debug, Error)]
pub enum DriverAdmissionError {
    #[error("driver has no Lua script")]
    NoScript,
    #[error("invalid driver admission configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("driver credential files could not be validated")]
    Credentials,
    #[error("encrypted driver entry could not be decrypted with the configured credentials")]
    EncryptedScript,
}

fn invalid(reason: &'static str) -> DriverAdmissionError {
    DriverAdmissionError::InvalidConfig(reason)
}

fn open_regular(path: &Path, no_follow: bool) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            libc::O_NONBLOCK | libc::O_CLOEXEC | if no_follow { libc::O_NOFOLLOW } else { 0 },
        );
    }
    #[cfg(not(unix))]
    let _ = no_follow;
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("ordinary file required"));
    }
    Ok(file)
}

fn persistence_target(path: &Path, must_exist: bool) -> Result<(), DriverAdmissionError> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") || path.file_name().is_none() {
        return Err(invalid(
            "persistence requires an explicit database file path",
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(invalid(
                    "persistence target must be an ordinary non-symlink file",
                ));
            }
            open_regular(path, true).map_err(|_| invalid("persistence target is unreadable"))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !must_exist => {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            // Opening a directory is read-only. A probe file would introduce
            // precisely the side effect this admission pass must avoid.
            fs::read_dir(parent)
                .map_err(|_| invalid("persistence parent directory is unavailable"))?;
        }
        Err(_) => return Err(invalid("persistence target is unavailable")),
    }
    Ok(())
}

fn tls_anchors(path: &Path) -> Result<(), DriverAdmissionError> {
    const MAX_BYTES: u64 = 4 << 20;
    let file =
        open_regular(path, false).map_err(|_| invalid("network TLS CA file is unavailable"))?;
    if file
        .metadata()
        .map_err(|_| invalid("network TLS CA file is unavailable"))?
        .len()
        > MAX_BYTES
    {
        return Err(invalid("network TLS CA file exceeds the byte limit"));
    }
    let mut pem = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut pem)
        .map_err(|_| invalid("network TLS CA file is unreadable"))?;
    if pem.len() > MAX_BYTES as usize {
        return Err(invalid("network TLS CA file exceeds the byte limit"));
    }
    let certificates = openssl::x509::X509::stack_from_pem(&pem)
        .map_err(|_| invalid("network TLS CA file contains invalid certificates"))?;
    if certificates.is_empty() {
        return Err(invalid("network TLS CA file contains no certificates"));
    }
    Ok(())
}

/// Validate the known package/runtime requirements before starting any driver.
///
/// This reads configured directories, regular capability files, and encrypted
/// entry bytes, then discards any decrypted bytes using the encryption layer's
/// zeroizing buffer. It does not create a VM, run Lua, bind/connect a socket,
/// create files/directories, or open SQLite. Both Lua 5.1 and LuaJIT manifests
/// are accepted; the caller must select and validate the appropriate worker
/// and provide the routing channel for synchronous device routing.
///
/// Persistence target checks cover file type, existence and read access only;
/// database schema/locks/write access remain worker checks. Admission cannot
/// predict script errors or changes to files/configuration after this call.
pub fn validate_driver_admission(
    package: &DriverPackage,
    config: &RuntimeConfig,
) -> Result<(), DriverAdmissionError> {
    if config.device_id == 0 {
        return Err(invalid("device ID must be nonzero"));
    }
    if config.instruction_limit < 1000 {
        return Err(invalid("instruction limit must be at least 1000"));
    }
    if config.memory_limit_bytes < (1 << 20) {
        return Err(invalid("memory limit must be at least 1 MiB"));
    }
    if matches!(package.script, Script::None) {
        return Err(DriverAdmissionError::NoScript);
    }
    if config.property_overrides.keys().any(|name| {
        !package
            .metadata
            .properties
            .iter()
            .any(|property| &property.name == name)
    }) {
        return Err(invalid(
            "initial property is absent from the driver manifest",
        ));
    }
    if config.persistence_path.is_some() && config.persistence_database.is_some() {
        return Err(invalid("select only one persistence backend"));
    }
    if let Some(path) = &config.persistence_path {
        persistence_target(path, false)?;
    }
    if let Some(path) = &config.persistence_database {
        persistence_target(path, true)?;
    }
    crate::builtin_modules::BuiltinLibraries::new(
        &config.builtin_module_directories,
        config.memory_limit_bytes,
    )
    .map_err(|_| invalid("builtin Lua module directory configuration is invalid"))?;
    if let Some(filesystem) = &config.filesystem {
        crate::filesystem::validate(filesystem, config.device_id)
            .map_err(|_| invalid("driver filesystem configuration is invalid"))?;
    }
    if let Some(network) = &config.network {
        network
            .validate()
            .map_err(|_| invalid("driver network configuration is invalid"))?;
        if let Some(path) = &network.tls_ca_file {
            tls_anchors(path)?;
        }
    }
    if let Some(credentials) = &config.encryption {
        crate::encryption::validate_credentials(credentials)
            .map_err(|_| DriverAdmissionError::Credentials)?;
    }
    if matches!(package.script, Script::Encrypted { .. }) {
        let credentials = config
            .encryption
            .as_ref()
            .ok_or(DriverAdmissionError::EncryptedScript)?;
        let _ = crate::encryption::decrypt(package, credentials, config.memory_limit_bytes)
            .map_err(|_| DriverAdmissionError::EncryptedScript)?;
    }
    Ok(())
}
