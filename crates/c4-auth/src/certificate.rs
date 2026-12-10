//! Director application challenge verification using explicitly configured
//! product trust. This trust store is independent of the TLS client CA store.
use crate::backend::{CertificateFailure, CertificateVerifier, Principal};
use base64::{Engine, engine::general_purpose::STANDARD};
use openssl::{
    hash::MessageDigest,
    pkey::Id,
    rsa::Padding,
    sign::Verifier,
    ssl::SslFiletype,
    stack::Stack,
    x509::{
        X509, X509StoreContext,
        store::{X509Lookup, X509Store, X509StoreBuilder},
        verify::X509VerifyFlags,
    },
};
use std::{
    error, fmt,
    fs::File,
    io::{Read, Write},
    path::Path,
    sync::{Arc, RwLock},
};

pub const MAX_TRUST_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CA_BYTES: usize = MAX_TRUST_FILE_BYTES;
const MAX_CA_CERTIFICATES: usize = 128;
const MAX_CERTIFICATE_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024;
pub const MAX_CRL_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CRL_COUNT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CertificateConfigError;

impl fmt::Display for CertificateConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("application CA or CRL configuration is invalid, empty or exceeds its configured bounds")
    }
}
impl error::Error for CertificateConfigError {}

/// Read a bounded regular CA/CRL file. On Unix the descriptor is opened with
/// O_NONBLOCK before checking its file type, so a FIFO replacement cannot wait
/// for a writer and stall a service's trust-reload loop. Validation uses fstat
/// on the opened descriptor, rather than a pathname check followed by open.
pub fn read_trust_file(path: impl AsRef<Path>) -> Result<Vec<u8>, CertificateConfigError> {
    #[cfg(unix)]
    let file = {
        use nix::{
            fcntl::{OFlag, open},
            sys::stat::Mode,
        };
        File::from(
            open(
                path.as_ref(),
                OFlag::O_RDONLY | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| CertificateConfigError)?,
        )
    };
    #[cfg(not(unix))]
    let file = File::open(path).map_err(|_| CertificateConfigError)?;
    let metadata = file.metadata().map_err(|_| CertificateConfigError)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_TRUST_FILE_BYTES as u64 {
        return Err(CertificateConfigError);
    }
    let mut bytes = Vec::new();
    file.take(MAX_TRUST_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| CertificateConfigError)?;
    if bytes.is_empty() || bytes.len() > MAX_TRUST_FILE_BYTES {
        return Err(CertificateConfigError);
    }
    Ok(bytes)
}

pub struct ProductCertificateVerifier {
    store: X509Store,
}

/// A shared application trust provider whose complete CA/CRL snapshot can be
/// replaced without rebuilding listeners. Already-authorized sessions are not
/// disconnected or revalidated by this provider; the caller owns that policy.
/// A verification already in progress may finish using its previous snapshot.
pub struct ReloadableCertificateVerifier {
    current: RwLock<Arc<TrustSnapshot>>,
}

struct TrustSnapshot {
    verifier: ProductCertificateVerifier,
    generation: u64,
}

impl ReloadableCertificateVerifier {
    pub fn new(initial: ProductCertificateVerifier) -> Self {
        Self {
            current: RwLock::new(Arc::new(TrustSnapshot {
                verifier: initial,
                generation: 0,
            })),
        }
    }

    /// Atomically install a fully constructed replacement verifier. Parsing or
    /// loading errors in the convenience reload methods leave trust unchanged.
    pub fn replace(&self, next: ProductCertificateVerifier) -> Result<(), CertificateConfigError> {
        let mut current = self.current.write().map_err(|_| CertificateConfigError)?;
        let generation = current
            .generation
            .checked_add(1)
            .ok_or(CertificateConfigError)?;
        *current = Arc::new(TrustSnapshot {
            verifier: next,
            generation,
        });
        Ok(())
    }

    pub fn reload_from_ca_pem(&self, pem: &[u8]) -> Result<(), CertificateConfigError> {
        self.replace(ProductCertificateVerifier::from_ca_pem(pem)?)
    }

    pub fn reload_from_ca_pem_with_crl_file(
        &self,
        pem: &[u8],
        crl_file: impl AsRef<Path>,
    ) -> Result<(), CertificateConfigError> {
        self.replace(ProductCertificateVerifier::from_ca_pem_with_crl_file(
            pem, crl_file,
        )?)
    }
}

impl CertificateVerifier for ReloadableCertificateVerifier {
    fn verify_certificate(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<Principal, CertificateFailure> {
        let snapshot = self
            .current
            .read()
            .map_err(|_| CertificateFailure::Unavailable)?
            .clone();
        snapshot
            .verifier
            .verify_certificate(certificate, response, challenge)
    }

    fn generation(&self) -> Result<u64, CertificateFailure> {
        self.current
            .read()
            .map(|snapshot| snapshot.generation)
            .map_err(|_| CertificateFailure::Unavailable)
    }

    fn verify_certificate_with_generation(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<(Principal, u64), CertificateFailure> {
        let snapshot = self
            .current
            .read()
            .map_err(|_| CertificateFailure::Unavailable)?
            .clone();
        snapshot
            .verifier
            .verify_certificate(certificate, response, challenge)
            .map(|principal| (principal, snapshot.generation))
    }
}

impl ProductCertificateVerifier {
    /// Load only explicit application CA material. System roots and the TLS
    /// peer/client CA store are never implicitly added.
    pub fn from_ca_pem(pem: &[u8]) -> Result<Self, CertificateConfigError> {
        Ok(Self {
            store: Self::ca_store(pem)?.build(),
        })
    }

    /// Enable explicit, offline CRL checking for the full verified chain.
    /// OpenSSL checks issuer/signature, validity intervals, CRL applicability
    /// and revoked serials. Missing, expired, premature or untrusted CRLs fail
    /// certificate verification. No CRL is downloaded implicitly.
    ///
    /// The regular PEM file must remain stable while it is loaded. CRLs are
    /// captured in this verifier; construct a new verifier to install an update.
    /// This is opt-in local trust policy, not established native Director parity.
    pub fn from_ca_pem_with_crl_file(
        pem: &[u8],
        crl_file: impl AsRef<Path>,
    ) -> Result<Self, CertificateConfigError> {
        let bytes = read_trust_file(crl_file)?;
        Self::from_ca_pem_with_crl_pem(pem, &bytes)
    }

    /// Capture bounded CRL bytes before invoking OpenSSL's file-only safe
    /// loader. The temporary file is private, owned and removed on every path;
    /// later mutation of the caller's original path cannot alter this snapshot.
    pub fn from_ca_pem_with_crl_pem(
        pem: &[u8],
        crls: &[u8],
    ) -> Result<Self, CertificateConfigError> {
        if crls.is_empty() || crls.len() > MAX_CRL_FILE_BYTES {
            return Err(CertificateConfigError);
        }
        let mut snapshot = tempfile::NamedTempFile::new().map_err(|_| CertificateConfigError)?;
        snapshot
            .write_all(crls)
            .map_err(|_| CertificateConfigError)?;
        let mut store = Self::ca_store(pem)?;
        let count = store
            .add_lookup(X509Lookup::file())
            .and_then(|lookup| lookup.load_crl_file(snapshot.path(), SslFiletype::PEM))
            .map_err(|_| CertificateConfigError)?;
        if count < 1 || count as usize > MAX_CRL_COUNT {
            return Err(CertificateConfigError);
        }
        store
            .set_flags(X509VerifyFlags::CRL_CHECK | X509VerifyFlags::CRL_CHECK_ALL)
            .map_err(|_| CertificateConfigError)?;
        Ok(Self {
            store: store.build(),
        })
    }

    fn ca_store(pem: &[u8]) -> Result<X509StoreBuilder, CertificateConfigError> {
        if pem.is_empty() || pem.len() > MAX_CA_BYTES {
            return Err(CertificateConfigError);
        }
        let certificates = X509::stack_from_pem(pem).map_err(|_| CertificateConfigError)?;
        if certificates.is_empty() || certificates.len() > MAX_CA_CERTIFICATES {
            return Err(CertificateConfigError);
        }
        let mut store = X509StoreBuilder::new().map_err(|_| CertificateConfigError)?;
        for certificate in certificates {
            store
                .add_cert(certificate)
                .map_err(|_| CertificateConfigError)?;
        }
        Ok(store)
    }
}

impl CertificateVerifier for ProductCertificateVerifier {
    fn verify_certificate(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<Principal, CertificateFailure> {
        if certificate.is_empty() || certificate.len() > MAX_CERTIFICATE_BYTES {
            return Err(CertificateFailure::InvalidCertificate);
        }
        if response.is_empty() || response.len() > MAX_RESPONSE_BYTES || challenge.len() != 44 {
            return Err(CertificateFailure::InvalidResponse);
        }
        // The native certificate loader consumes PEM, not Base64-wrapped PEM
        // or raw DER. Signature and challenge use Base64 independently.
        let certificate = X509::from_pem(certificate.as_bytes())
            .map_err(|_| CertificateFailure::InvalidCertificate)?;
        let chain = Stack::new().map_err(|_| CertificateFailure::Unavailable)?;
        let mut context = X509StoreContext::new().map_err(|_| CertificateFailure::Unavailable)?;
        let trusted = context
            .init(&self.store, &certificate, &chain, |context| {
                context.verify_cert()
            })
            .map_err(|_| CertificateFailure::Untrusted)?;
        if !trusted {
            return Err(CertificateFailure::Untrusted);
        }
        let challenge = STANDARD
            .decode(challenge)
            .map_err(|_| CertificateFailure::InvalidResponse)?;
        if challenge.len() != 32 {
            return Err(CertificateFailure::InvalidResponse);
        }

        let signature_text: String = response.chars().filter(|ch| *ch != '\n').collect();
        let response = STANDARD
            .decode(signature_text.trim_matches(' '))
            .map_err(|_| CertificateFailure::InvalidResponse)?;
        let key = certificate
            .public_key()
            .map_err(|_| CertificateFailure::InvalidCertificate)?;
        if key.id() != Id::RSA {
            return Err(CertificateFailure::InvalidCertificate);
        }
        let mut verifier = Verifier::new(MessageDigest::sha256(), &key)
            .map_err(|_| CertificateFailure::InvalidResponse)?;
        verifier
            .set_rsa_padding(Padding::PKCS1)
            .map_err(|_| CertificateFailure::InvalidResponse)?;
        verifier
            .update(&challenge)
            .map_err(|_| CertificateFailure::InvalidResponse)?;
        if !verifier
            .verify(&response)
            .map_err(|_| CertificateFailure::InvalidResponse)?
        {
            return Err(CertificateFailure::InvalidResponse);
        }
        let fingerprint = certificate
            .digest(MessageDigest::sha256())
            .map_err(|_| CertificateFailure::InvalidCertificate)?;
        let name = fingerprint
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Principal {
            name: format!("certificate:{name}"),
        })
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    use crate::{Session, SessionMode, SessionState, backend::AuthServices};
    use c4_protocol::Message;
    use openssl::{asn1::Asn1Time, x509::verify::X509VerifyParam};
    use serde_json::Value;
    use std::sync::Arc;

    fn fixture_verifier(ca: &[u8], leaf: &[u8]) -> ProductCertificateVerifier {
        let ca = X509::from_pem(ca).unwrap();
        let leaf = X509::from_pem(leaf).unwrap();
        // Captures use short-lived synthetic certificates. Freeze verification
        // to their observation interval only in these fixture tests; production
        // verification always uses the real clock and validates expiry.
        let since_epoch = Asn1Time::from_unix(0)
            .unwrap()
            .diff(leaf.not_before())
            .unwrap();
        let observed = i64::from(since_epoch.days) * 86400 + i64::from(since_epoch.secs) + 60;
        let mut parameters = X509VerifyParam::new().unwrap();
        parameters.set_time(observed as _);
        let mut store = X509StoreBuilder::new().unwrap();
        store.add_cert(ca).unwrap();
        store.set_param(&parameters).unwrap();
        ProductCertificateVerifier {
            store: store.build(),
        }
    }

    fn replay(report: &str, verifier: Option<ProductCertificateVerifier>) {
        let report: Value = serde_json::from_str(report).unwrap();
        let services = if let Some(verifier) = verifier {
            AuthServices::default().with_certificate_verifier(Arc::new(verifier))
        } else {
            AuthServices::default()
        };
        let services = Arc::new(services);
        let cases = report["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mut session = Session::with_services(SessionMode::RemoteTls, services.clone());
            if let Some(xml) = case["challenge"]["response"].as_str() {
                let value = xml
                    .split_once("<challenge>")
                    .unwrap()
                    .1
                    .split_once("</challenge>")
                    .unwrap()
                    .0;
                session.challenge = Some(value.to_owned());
            }
            let request = Message::parse_xml(
                case["validate"]["request"].as_str().unwrap().as_bytes(),
                2 << 20,
            )
            .unwrap();
            let response = session.dispatch(&request).unwrap();
            let actual = response.to_xml(Some(&request), 2 << 20).unwrap();
            let expected = case["validate"]["response"].as_str().unwrap();
            assert_eq!(actual, expected, "{}", case["id"]);
            let authorized = expected.contains("<success/>");
            assert_eq!(session.project_write_allowed(), authorized);
            assert_eq!(
                session.state(),
                if authorized {
                    SessionState::AuthorizedTls
                } else {
                    SessionState::AnonymousTls
                }
            );
            assert_eq!(
                session.dispatch(&Message::new("Ping")).is_none(),
                authorized
            );
            assert!(session.challenge.is_some());
        }
    }

    #[test]
    fn original_director_positive_and_negative_certificate_frames_match_exactly() {
        replay(
            include_str!(
                "../../../docs/evidence/authentication/positive-auth/runtime/native-director/report.json"
            ),
            Some(fixture_verifier(
                include_bytes!(
                    "../../../docs/evidence/authentication/positive-auth/runtime/native-director/public-certificates/ca.pem"
                ),
                include_bytes!(
                    "../../../docs/evidence/authentication/positive-auth/runtime/native-director/public-certificates/client.pem"
                ),
            )),
        );
    }

    #[test]
    fn transport_trust_without_product_trust_never_authorizes_native_cases() {
        replay(
            include_str!(
                "../../../docs/evidence/authentication/positive-auth/runtime/product-ca-absent/report.json"
            ),
            None,
        );
    }

    #[test]
    fn native_base64_signature_tolerance_matches_exact_frames() {
        replay(
            include_str!(
                "../../../docs/evidence/authentication/positive-auth/runtime/signature-base64-variants/report.json"
            ),
            Some(fixture_verifier(
                include_bytes!(
                    "../../../docs/evidence/authentication/positive-auth/runtime/signature-base64-variants/public-certificates/ca.pem"
                ),
                include_bytes!(
                    "../../../docs/evidence/authentication/positive-auth/runtime/signature-base64-variants/public-certificates/client.pem"
                ),
            )),
        );
    }
}
