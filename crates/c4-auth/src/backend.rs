//! Explicit application identity providers. Transport certificate verification
//! does not call these providers or authorize a Director session by itself.
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordFailure {
    Rejected,
    Unavailable,
}

/// A provider must verify credentials before returning a principal. It must not
/// retain the supplied plaintext password or include it in errors/logs.
pub trait PasswordVerifier: Send + Sync {
    fn verify_password(&self, username: &str, password: &str)
    -> Result<Principal, PasswordFailure>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateFailure {
    InvalidCertificate,
    InvalidResponse,
    Untrusted,
    Unavailable,
}

/// Validate the application certificate, its explicit product trust, and a
/// signature bound to this connection's issued challenge before returning.
pub trait CertificateVerifier: Send + Sync {
    fn verify_certificate(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<Principal, CertificateFailure>;

    /// Immutable providers use generation zero. A replaceable provider must
    /// override this and verify_certificate_with_generation so the identity
    /// is bound to the exact trust snapshot that accepted it.
    fn generation(&self) -> Result<u64, CertificateFailure> {
        Ok(0)
    }

    fn verify_certificate_with_generation(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<(Principal, u64), CertificateFailure> {
        self.verify_certificate(certificate, response, challenge)
            .map(|principal| (principal, 0))
    }
}

#[derive(Clone, Default)]
pub struct AuthServices {
    pub(crate) passwords: Option<Arc<dyn PasswordVerifier>>,
    pub(crate) certificates: Option<Arc<dyn CertificateVerifier>>,
    pub(crate) revoke_certificate_sessions_on_trust_change: bool,
}

impl AuthServices {
    pub fn with_password_verifier(mut self, verifier: Arc<dyn PasswordVerifier>) -> Self {
        self.passwords = Some(verifier);
        self
    }

    pub fn with_certificate_verifier(mut self, verifier: Arc<dyn CertificateVerifier>) -> Self {
        self.certificates = Some(verifier);
        self
    }

    pub fn password_enabled(&self) -> bool {
        self.passwords.is_some()
    }

    pub fn certificate_enabled(&self) -> bool {
        self.certificates.is_some()
    }

    /// Explicit local session policy; it is not established native behavior.
    /// Password/local sessions are unaffected. By default a provider reload
    /// changes subsequent certificate checks only.
    pub fn with_certificate_session_revocation(mut self, enabled: bool) -> Self {
        self.revoke_certificate_sessions_on_trust_change = enabled;
        self
    }
}
