//! Opt-in application trust watching. No network retrieval or system roots are
//! involved; immutable CA/CRL bytes are fingerprinted before installation.
use c4_auth::{
    backend::CertificateVerifier,
    certificate::{ProductCertificateVerifier, ReloadableCertificateVerifier, read_trust_file},
};
use c4_crypto::{CryptoEncoding, CryptoLimits, DigestAlgorithm, compute_hash};
use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustReloadOutcome {
    NotDue,
    Unchanged,
    Reloaded {
        generation: u64,
    },
    /// The same failed read streak or rejected bytes were already reported.
    RejectedUnchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustReloadError;
impl fmt::Display for TrustReloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("application trust reload rejected; previous trust retained")
    }
}
impl Error for TrustReloadError {}

struct TrustFiles {
    ca: Vec<u8>,
    crls: Option<Vec<u8>>,
    fingerprint: [u8; 32],
}
impl TrustFiles {
    fn read(ca: &Path, crls: Option<&Path>) -> Result<Self, TrustReloadError> {
        let ca = read_file(ca)?;
        let crls = crls.map(read_file).transpose()?;
        let mut fingerprint_input =
            Vec::with_capacity(ca.len() + crls.as_ref().map_or(0, Vec::len) + 16);
        fingerprint_input.extend_from_slice(&(ca.len() as u64).to_le_bytes());
        fingerprint_input.extend_from_slice(&ca);
        fingerprint_input
            .extend_from_slice(&(crls.as_ref().map_or(0, Vec::len) as u64).to_le_bytes());
        if let Some(crls) = &crls {
            fingerprint_input.extend_from_slice(crls);
        }
        let hash = compute_hash(
            DigestAlgorithm::Sha256,
            &fingerprint_input,
            CryptoEncoding::Raw,
            CryptoLimits::default(),
        )
        .map_err(|_| TrustReloadError)?;
        let fingerprint = hash.as_slice().try_into().map_err(|_| TrustReloadError)?;
        Ok(Self {
            ca,
            crls,
            fingerprint,
        })
    }
    fn verifier(&self) -> Result<ProductCertificateVerifier, TrustReloadError> {
        match &self.crls {
            Some(crls) => ProductCertificateVerifier::from_ca_pem_with_crl_pem(&self.ca, crls),
            None => ProductCertificateVerifier::from_ca_pem(&self.ca),
        }
        .map_err(|_| TrustReloadError)
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, TrustReloadError> {
    read_trust_file(path).map_err(|_| TrustReloadError)
}

/// The server owns one watcher; client sessions share only its provider. Every
/// successful changed snapshot invalidates opted-in certificate sessions. An
/// unchanged file, timestamp-only touch or rejected update does not advance it.
pub struct TrustReloader {
    ca: PathBuf,
    crls: Option<PathBuf>,
    interval: Duration,
    next_poll: Instant,
    accepted: [u8; 32],
    rejected: Option<[u8; 32]>,
    read_failed: bool,
    provider: Arc<ReloadableCertificateVerifier>,
}
impl TrustReloader {
    pub fn new(
        ca: PathBuf,
        crls: Option<PathBuf>,
        interval_ms: u64,
    ) -> Result<Self, TrustReloadError> {
        if !(100..=3_600_000).contains(&interval_ms) {
            return Err(TrustReloadError);
        }
        let files = TrustFiles::read(&ca, crls.as_deref())?;
        let provider = Arc::new(ReloadableCertificateVerifier::new(files.verifier()?));
        let interval = Duration::from_millis(interval_ms);
        Ok(Self {
            ca,
            crls,
            interval,
            next_poll: Instant::now() + interval,
            accepted: files.fingerprint,
            rejected: None,
            read_failed: false,
            provider,
        })
    }

    pub fn provider(&self) -> Arc<ReloadableCertificateVerifier> {
        self.provider.clone()
    }

    pub fn poll(&mut self) -> Result<TrustReloadOutcome, TrustReloadError> {
        self.poll_at(Instant::now())
    }

    fn poll_at(&mut self, now: Instant) -> Result<TrustReloadOutcome, TrustReloadError> {
        if now < self.next_poll {
            return Ok(TrustReloadOutcome::NotDue);
        }
        self.next_poll = now + self.interval;
        let files = match TrustFiles::read(&self.ca, self.crls.as_deref()) {
            Ok(files) => {
                self.read_failed = false;
                files
            }
            Err(error) => {
                let duplicate = self.read_failed;
                self.read_failed = true;
                return if duplicate {
                    Ok(TrustReloadOutcome::RejectedUnchanged)
                } else {
                    Err(error)
                };
            }
        };
        if files.fingerprint == self.accepted {
            self.rejected = None;
            return Ok(TrustReloadOutcome::Unchanged);
        }
        if self.rejected == Some(files.fingerprint) {
            return Ok(TrustReloadOutcome::RejectedUnchanged);
        }
        let next = files.verifier().and_then(|verifier| {
            self.provider
                .replace(verifier)
                .map_err(|_| TrustReloadError)
        });
        if let Err(error) = next {
            self.rejected = Some(files.fingerprint);
            return Err(error);
        }
        self.accepted = files.fingerprint;
        self.rejected = None;
        let generation = self.provider.generation().map_err(|_| TrustReloadError)?;
        Ok(TrustReloadOutcome::Reloaded { generation })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_auth::certificate::MAX_TRUST_FILE_BYTES;
    use openssl::{
        asn1::{Asn1Object, Asn1OctetString, Asn1Time},
        hash::MessageDigest,
        pkey::PKey,
        rsa::Rsa,
        x509::{
            X509, X509CrlBuilder, X509Extension, X509NameBuilder,
            extension::{AuthorityKeyIdentifier, BasicConstraints},
        },
    };
    use std::{
        fs::File,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "c4-trust-watch-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ca_identity(name: &str) -> (X509, PKey<openssl::pkey::Private>) {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut subject = X509NameBuilder::new().unwrap();
        subject.append_entry_by_text("CN", name).unwrap();
        let subject = subject.build();
        let mut certificate = X509::builder().unwrap();
        certificate.set_version(2).unwrap();
        certificate.set_subject_name(&subject).unwrap();
        certificate.set_issuer_name(&subject).unwrap();
        certificate.set_pubkey(&key).unwrap();
        certificate
            .set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        certificate
            .set_not_after(&Asn1Time::days_from_now(1).unwrap())
            .unwrap();
        certificate
            .append_extension(BasicConstraints::new().ca().build().unwrap())
            .unwrap();
        certificate.sign(&key, MessageDigest::sha256()).unwrap();
        (certificate.build(), key)
    }
    fn ca(name: &str) -> Vec<u8> {
        ca_identity(name).0.to_pem().unwrap()
    }
    fn crl(ca: &X509, key: &PKey<openssl::pkey::Private>, valid_days: u32) -> Vec<u8> {
        let mut crl = X509CrlBuilder::new().unwrap();
        crl.set_issuer_name(ca.subject_name()).unwrap();
        crl.set_last_update(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        crl.set_next_update(&Asn1Time::days_from_now(valid_days).unwrap())
            .unwrap();
        let context_certificate = X509::builder().unwrap();
        let context = context_certificate.x509v3_context(Some(ca), None);
        crl.append_extension(
            AuthorityKeyIdentifier::new()
                .issuer(true)
                .build(&context)
                .unwrap(),
        )
        .unwrap();
        crl.append_extension(
            X509Extension::new_from_der(
                &Asn1Object::from_str("2.5.29.20").unwrap(),
                false,
                &Asn1OctetString::new_from_bytes(&[0x02, 0x01, valid_days as u8]).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        crl.sign(key, MessageDigest::sha256()).unwrap();
        crl.build().unwrap().to_pem().unwrap()
    }

    #[test]
    fn only_changed_valid_bytes_advance_the_installed_generation() {
        let directory = Directory::new();
        let path = directory.0.join("ca.pem");
        let first = ca("first");
        std::fs::write(&path, &first).unwrap();
        let mut watch = TrustReloader::new(path.clone(), None, 100).unwrap();
        let generation = watch.provider.generation().unwrap();
        let mut due = watch.next_poll;
        assert_eq!(
            watch.poll_at(due - Duration::from_millis(1)).unwrap(),
            TrustReloadOutcome::NotDue
        );
        assert_eq!(watch.poll_at(due).unwrap(), TrustReloadOutcome::Unchanged);
        std::fs::write(&path, &first).unwrap();
        due += Duration::from_millis(100);
        assert_eq!(watch.poll_at(due).unwrap(), TrustReloadOutcome::Unchanged);
        std::fs::write(&path, "invalid trust").unwrap();
        due += Duration::from_millis(100);
        assert!(watch.poll_at(due).is_err());
        assert_eq!(watch.provider.generation().unwrap(), generation);
        due += Duration::from_millis(100);
        assert_eq!(
            watch.poll_at(due).unwrap(),
            TrustReloadOutcome::RejectedUnchanged
        );
        std::fs::write(&path, ca("second")).unwrap();
        due += Duration::from_millis(100);
        assert_eq!(
            watch.poll_at(due).unwrap(),
            TrustReloadOutcome::Reloaded {
                generation: generation + 1
            }
        );
        std::fs::write(&path, "another invalid trust").unwrap();
        due += Duration::from_millis(100);
        assert!(watch.poll_at(due).is_err());
        due += Duration::from_millis(100);
        assert_eq!(
            watch.poll_at(due).unwrap(),
            TrustReloadOutcome::RejectedUnchanged
        );
    }

    #[test]
    fn missing_and_oversized_sources_fail_once_per_read_failure_streak() {
        let directory = Directory::new();
        let path = directory.0.join("ca.pem");
        let valid = ca("read-failures");
        std::fs::write(&path, &valid).unwrap();
        let mut watch = TrustReloader::new(path.clone(), None, 100).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut due = watch.next_poll;
        assert!(watch.poll_at(due).is_err());
        due += Duration::from_millis(100);
        assert_eq!(
            watch.poll_at(due).unwrap(),
            TrustReloadOutcome::RejectedUnchanged
        );
        std::fs::write(&path, &valid).unwrap();
        due += Duration::from_millis(100);
        assert_eq!(watch.poll_at(due).unwrap(), TrustReloadOutcome::Unchanged);
        File::create(&path)
            .unwrap()
            .set_len(MAX_TRUST_FILE_BYTES as u64 + 1)
            .unwrap();
        due += Duration::from_millis(100);
        assert!(watch.poll_at(due).is_err());
        assert_eq!(watch.provider.generation().unwrap(), 0);
        assert!(TrustReloader::new(path.clone(), None, 99).is_err());
        assert!(TrustReloader::new(path, None, 3_600_001).is_err());
    }

    #[test]
    fn crl_only_rotation_installs_its_exact_snapshot_and_invalid_crls_preserve_generation() {
        let directory = Directory::new();
        let ca_path = directory.0.join("ca.pem");
        let crl_path = directory.0.join("revocations.pem");
        let (certificate, key) = ca_identity("crl-watch");
        std::fs::write(&ca_path, certificate.to_pem().unwrap()).unwrap();
        std::fs::write(&crl_path, crl(&certificate, &key, 1)).unwrap();
        let mut watch = TrustReloader::new(ca_path, Some(crl_path.clone()), 100).unwrap();
        let mut due = watch.next_poll;
        assert_eq!(watch.poll_at(due).unwrap(), TrustReloadOutcome::Unchanged);
        std::fs::write(&crl_path, b"invalid CRL").unwrap();
        due += Duration::from_millis(100);
        assert!(watch.poll_at(due).is_err());
        assert_eq!(watch.provider.generation().unwrap(), 0);
        std::fs::write(&crl_path, crl(&certificate, &key, 2)).unwrap();
        due += Duration::from_millis(100);
        assert_eq!(
            watch.poll_at(due).unwrap(),
            TrustReloadOutcome::Reloaded { generation: 1 }
        );
        due += Duration::from_millis(100);
        assert_eq!(watch.poll_at(due).unwrap(), TrustReloadOutcome::Unchanged);
    }

    #[cfg(unix)]
    #[test]
    fn fifo_replacements_never_block_poll_and_retain_the_previous_trust() {
        use nix::{sys::stat::Mode, unistd::mkfifo};
        use std::{sync::mpsc, thread};
        for replace_crl in [false, true] {
            let directory = Directory::new();
            let ca_path = directory.0.join("ca.pem");
            let crl_path = directory.0.join("crls.pem");
            let (certificate, key) = ca_identity("fifo-reload");
            let ca_bytes = certificate.to_pem().unwrap();
            let crl_bytes = crl(&certificate, &key, 1);
            std::fs::write(&ca_path, &ca_bytes).unwrap();
            std::fs::write(&crl_path, &crl_bytes).unwrap();
            let mut watch =
                TrustReloader::new(ca_path.clone(), Some(crl_path.clone()), 100).unwrap();
            let original_generation = watch.provider.generation().unwrap();
            let replaced = if replace_crl { &crl_path } else { &ca_path };
            std::fs::remove_file(replaced).unwrap();
            mkfifo(replaced, Mode::S_IRUSR | Mode::S_IWUSR).unwrap();
            let (send, receive) = mpsc::channel();
            let worker = thread::spawn(move || {
                let first = watch.poll_at(watch.next_poll);
                let duplicate = watch.poll_at(watch.next_poll);
                let _ = send.send((watch, first, duplicate));
            });
            // A blocking-open regression fails on this bounded receive rather
            // than hanging the whole test runner waiting for a FIFO writer.
            let (mut watch, first, duplicate) = receive
                .recv_timeout(Duration::from_secs(2))
                .expect("trust polling waited for a FIFO writer");
            worker.join().unwrap();
            assert!(first.is_err());
            assert_eq!(duplicate.unwrap(), TrustReloadOutcome::RejectedUnchanged);
            assert_eq!(watch.provider.generation().unwrap(), original_generation);
            std::fs::remove_file(replaced).unwrap();
            std::fs::write(replaced, if replace_crl { &crl_bytes } else { &ca_bytes }).unwrap();
            assert_eq!(
                watch.poll_at(watch.next_poll).unwrap(),
                TrustReloadOutcome::Unchanged
            );
            assert_eq!(watch.provider.generation().unwrap(), original_generation);
        }
    }
}
