use crate::Result;
use c4_auth::{
    backend::AuthServices,
    certificate::{ProductCertificateVerifier, read_trust_file},
    migration::{
        MAX_MIGRATION_PKCS12_BYTES, MAX_MIGRATION_PKCS12_PASSWORD_BYTES, MAX_SELECTED_EXPORT_BYTES,
        migrate_selected_legacy_users_json,
    },
    password::{MAX_PASSWORD_BYTES, MAX_PASSWORD_DATABASE_BYTES, PasswordDatabase},
};
use clap::Args;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

mod trust_reload;
pub use trust_reload::{TrustReloadOutcome, TrustReloader};

pub struct LoadedAuth {
    pub services: Arc<AuthServices>,
    pub trust_reload: Option<TrustReloader>,
}

#[derive(Args)]
pub struct AuthOptions {
    /// Private JSON password-verifier database for TLS application logins.
    #[arg(long, requires = "tls_listen")]
    password_db: Option<PathBuf>,
    /// Application/product CA PEM for signed challenges, separate from TLS client CA.
    #[arg(long, requires = "tls_listen")]
    auth_ca: Option<PathBuf>,
    /// Explicit offline PEM CRLs required for the full application-certificate chain.
    #[arg(long, requires = "auth_ca")]
    auth_crl: Option<PathBuf>,
    /// Opt-in local policy: reload changed product trust and close certificate-authorized sessions.
    #[arg(long, requires = "auth_ca", value_parser = clap::value_parser!(u64).range(100..=3_600_000))]
    auth_reload_interval_ms: Option<u64>,
}

impl AuthOptions {
    pub fn new(password_db: Option<PathBuf>, auth_ca: Option<PathBuf>) -> Self {
        Self {
            password_db,
            auth_ca,
            auth_crl: None,
            auth_reload_interval_ms: None,
        }
    }
    pub fn with_crl_file(mut self, auth_crl: Option<PathBuf>) -> Self {
        self.auth_crl = auth_crl;
        self
    }

    pub fn with_reload_interval(mut self, interval_ms: Option<u64>) -> Self {
        self.auth_reload_interval_ms = interval_ms;
        self
    }

    pub fn load(self) -> Result<Arc<AuthServices>> {
        self.load_inner(false).map(|loaded| loaded.services)
    }

    pub fn load_runtime(self) -> Result<LoadedAuth> {
        self.load_inner(true)
    }

    fn load_inner(self, runtime: bool) -> Result<LoadedAuth> {
        if self.auth_crl.is_some() && self.auth_ca.is_none() {
            return Err("application CRL configuration requires an explicit application CA".into());
        }
        if let Some(interval) = self.auth_reload_interval_ms
            && (self.auth_ca.is_none() || !(100..=3_600_000).contains(&interval))
        {
            return Err("auth reload requires an application CA and an interval of 100..3600000 milliseconds".into());
        }
        let mut services = AuthServices::default();
        let mut trust_reload = None;
        if let Some(path) = self.password_db {
            let bytes = read_private_file(&path, MAX_PASSWORD_DATABASE_BYTES)?;
            let database = PasswordDatabase::from_json(&bytes)?;
            services = services.with_password_verifier(Arc::new(database));
        }
        if let Some(path) = self.auth_ca {
            if runtime && let Some(interval) = self.auth_reload_interval_ms {
                let reload = TrustReloader::new(path, self.auth_crl, interval)?;
                services = services
                    .with_certificate_verifier(reload.provider())
                    .with_certificate_session_revocation(true);
                trust_reload = Some(reload);
            } else {
                let ca = read_trust_file(&path)?;
                let verifier = if let Some(crl) = self.auth_crl {
                    ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, crl)?
                } else {
                    ProductCertificateVerifier::from_ca_pem(&ca)?
                };
                services = services.with_certificate_verifier(Arc::new(verifier));
            }
        }
        Ok(LoadedAuth {
            services: Arc::new(services),
            trust_reload,
        })
    }
}

fn read_private_file(path: &Path, limit: usize) -> Result<Zeroizing<Vec<u8>>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    let mode = metadata.permissions().mode() & 0o777;
    if !metadata.is_file() || !matches!(mode, 0o600 | 0o400) {
        return Err("credential input must be a private regular file (mode 0600 or 0400)".into());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("credential input exceeds its byte limit".into());
    }
    Ok(bytes)
}

#[derive(Args)]
pub struct CreatePasswordDatabase {
    username: String,
    output: PathBuf,
    /// Exact UTF-8 password bytes; '-' reads stdin. No whitespace is trimmed.
    #[arg(long)]
    password_file: PathBuf,
}

pub fn create_password_database(args: CreatePasswordDatabase) -> Result<()> {
    let input: Box<dyn Read> = if args.password_file == Path::new("-") {
        Box::new(std::io::stdin())
    } else {
        Box::new(File::open(&args.password_file)?)
    };
    let mut password = Zeroizing::new(Vec::new());
    input
        .take(MAX_PASSWORD_BYTES as u64 + 1)
        .read_to_end(&mut password)?;
    if password.len() > MAX_PASSWORD_BYTES {
        return Err("password exceeds its byte limit".into());
    }
    let bytes = PasswordDatabase::create_user_json(&args.username, &password)?;
    write_private_verifiers(&args.output, &bytes)?;
    eprintln!("created private password-verifier database");
    Ok(())
}

#[derive(Args)]
pub struct MigratePasswordDatabase {
    /// Private JSON export of explicitly selected usernames and PKCS7 password envelopes.
    selected_export: PathBuf,
    /// New password-verifier JSON file. Existing paths are never replaced.
    output: PathBuf,
    /// Private DER PKCS12 recipient file; not the native identity.db path.
    #[arg(long)]
    pkcs12: PathBuf,
    /// Private file containing the exact UTF-8 PKCS12 password. No whitespace is trimmed.
    #[arg(long)]
    pkcs12_password_file: PathBuf,
}

pub fn migrate_password_database(args: MigratePasswordDatabase) -> Result<()> {

    let selected = read_private_file(&args.selected_export, MAX_SELECTED_EXPORT_BYTES)?;
    let recipient = read_private_file(&args.pkcs12, MAX_MIGRATION_PKCS12_BYTES)?;
    let password = read_private_file(
        &args.pkcs12_password_file,
        MAX_MIGRATION_PKCS12_PASSWORD_BYTES,
    )?;
    let bytes = migrate_selected_legacy_users_json(&selected, &recipient, &password)?;
    write_private_verifiers(&args.output, &bytes)?;
    eprintln!("migrated selected credentials to a private password-verifier database");
    Ok(())
}

fn write_private_verifiers(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "c4-auth-private-io-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn private_credentials_reject_public_files_bounds_and_existing_outputs() {
        let scratch = Scratch::new();
        let path = scratch.0.join("credentials.json");
        write_private_verifiers(&path, b"synthetic verifier document").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            read_private_file(&path, 128).unwrap().as_slice(),
            b"synthetic verifier document"
        );
        assert!(write_private_verifiers(&path, b"replacement").is_err());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"synthetic verifier document"
        );
        assert!(read_private_file(&path, 1).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_private_file(&path, 128).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(
            read_private_file(&path, 128).unwrap().as_slice(),
            b"synthetic verifier document"
        );
        assert!(read_private_file(&scratch.0, 128).is_err());
    }
}
