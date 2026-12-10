//! Director session gates/challenges and a separate native two-phase
//! common-name handshake. Positive application identities require explicitly
//! provisioned password/certificate providers, separate from TLS peer trust.
#![forbid(unsafe_code)]

pub mod backend;
pub mod certificate;
pub mod migration;
pub mod password;
pub mod two_phase;

use backend::{AuthServices, PasswordFailure, Principal};
use base64::{Engine, engine::general_purpose::STANDARD};
use c4_protocol::Message;
use c4_protocol::response::{Element, Response};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
};

pub const SESSION_COMMANDS: &[&str] = &[
    "GetAuthChallenge",
    "AuthenticatePassword",
    "ValidateAuthResponse",
];

pub const ACCESS_DENIED: &str = "Access denied";
pub const INVALID_CREDENTIALS: &str = "Invalid username/password";
pub const IDENTITY_UNAVAILABLE: &str = "Identity Agent Not Loaded";
pub const INVALID_CERTIFICATE: &str = "The request contains an invalid (or missing) certificate";
pub const MISSING_RESPONSE: &str = "The request does not contain a challenge response";
pub const MISSING_CHALLENGE: &str = "The challenge has not been created";
pub const BAD_CHALLENGE_RESPONSE: &str = "Bad challenge response";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    PlainTcp,
    LocalUnix,
    LocalTls,
    /// Explicit host policy: TLS proved possession of a trusted certificate
    /// whose leaf SHA-256 fingerprint is also pinned in Composer configuration.
    PinnedTls,
    RemoteTls,
}

impl SessionMode {
    /// The IPv4 policy compares exact 127.0.0.1 or an actual local
    /// interface IPv4 address. It does not trust the complete 127/8 range.
    /// The caller supplies addresses from its own interface inventory.
    pub fn tls_for_peer(peer: IpAddr, local_ipv4: &[Ipv4Addr]) -> Self {
        match peer {
            IpAddr::V4(address)
                if address == Ipv4Addr::LOCALHOST || local_ipv4.contains(&address) =>
            {
                Self::LocalTls
            }
            _ => Self::RemoteTls,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    LegacyTcp,
    AuthorizedLocal,
    AnonymousTls,
    AuthenticatedTls,
    AuthorizedTls,
}

pub struct Session {
    mode: SessionMode,
    challenge: Option<String>,
    remote_state: SessionState,
    principal: Option<Principal>,
    certificate_generation: Option<u64>,
    services: Arc<AuthServices>,
}

impl Session {
    pub fn new(mode: SessionMode) -> Self {
        Self::with_services(mode, Arc::new(AuthServices::default()))
    }
    pub fn with_services(mode: SessionMode, services: Arc<AuthServices>) -> Self {
        Self {
            mode,
            challenge: None,
            remote_state: SessionState::AnonymousTls,
            principal: None,
            certificate_generation: None,
            services,
        }
    }
    pub fn mode(&self) -> SessionMode {
        self.mode
    }
    pub fn state(&self) -> SessionState {
        match self.mode {
            SessionMode::PlainTcp => SessionState::LegacyTcp,
            SessionMode::LocalUnix | SessionMode::LocalTls => SessionState::AuthorizedLocal,
            SessionMode::PinnedTls => SessionState::AuthorizedTls,
            SessionMode::RemoteTls if !self.certificate_authorization_is_current() => {
                SessionState::AnonymousTls
            }
            SessionMode::RemoteTls => self.remote_state,
        }
    }
    pub fn principal(&self) -> Option<&Principal> {
        self.certificate_authorization_is_current()
            .then_some(self.principal.as_ref())
            .flatten()
    }

    /// Hosts selecting live trust revocation should close this connection when
    /// false, before dispatch and before flushing queued asynchronous events.
    /// No certificate or signed response is retained in the session.
    pub fn certificate_authorization_is_current(&self) -> bool {
        if !self.services.revoke_certificate_sessions_on_trust_change
            || self.mode != SessionMode::RemoteTls
            || self.remote_state != SessionState::AuthorizedTls
        {
            return true;
        }
        self.certificate_generation.is_some_and(|generation| {
            self.services
                .certificates
                .as_ref()
                .and_then(|provider| provider.generation().ok())
                == Some(generation)
        })
    }

    pub fn project_write_allowed(&self) -> bool {
        matches!(self.mode, SessionMode::LocalUnix | SessionMode::LocalTls | SessionMode::PinnedTls)
            || (self.mode == SessionMode::RemoteTls && self.state() == SessionState::AuthorizedTls)
    }

    /// Lazily issue and retain a 32-byte OS-random challenge, standard base64
    /// with padding and no line breaks. This is not a digest of other data.
    pub fn challenge(&mut self) -> Result<&str, getrandom::Error> {
        if self.challenge.is_none() {
            let mut bytes = [0; 32];
            getrandom::getrandom(&mut bytes)?;
            self.challenge = Some(STANDARD.encode(bytes));
        }
        Ok(self
            .challenge
            .as_deref()
            .expect("challenge initialized above"))
    }

    /// Return session-specific command behavior, or delegate to the ordinary
    /// dispatcher. For anonymous RemoteTls, every ordinary method is denied,
    /// including Ping and unknown/missing names. Authentication failures never
    /// change state or unlock a project. No user credentials are retained.
    pub fn dispatch(&mut self, message: &Message) -> Option<Response> {
        if !self.certificate_authorization_is_current() {
            self.remote_state = SessionState::AnonymousTls;
            self.principal = None;
            self.certificate_generation = None;
            self.challenge = None;
        }
        if self.mode == SessionMode::PlainTcp {
            return None;
        }
        let method = message.method().unwrap_or("");
        match method.to_ascii_lowercase().as_str() {
            "getauthchallenge" => Some(match self.challenge() {
                Ok(challenge) => {
                    Response::element(Element::text("challenge", challenge.to_owned()))
                }
                Err(_) => failure("Internal error"),
            }),
            "authenticatepassword" => {
                if self.mode != SessionMode::RemoteTls || self.principal.is_some() {

                    return Some(Response::element(Element::new("success")));
                }
                let nonempty = |name| {
                    message
                        .parameter(name)
                        .is_some_and(|parameter| !parameter.value.is_empty())
                };
                Some(if !nonempty("password") || !nonempty("username") {
                    failure(INVALID_CREDENTIALS)
                } else {
                    match self.services.passwords.as_ref().map(|provider| {
                        provider.verify_password(
                            &message.parameter("username").expect("checked above").value,
                            &message.parameter("password").expect("checked above").value,
                        )
                    }) {
                        Some(Ok(principal)) => {
                            // Native password success enters Authenticated,
                            // whose ordinary dispatcher retains project lock.
                            self.principal = Some(principal);
                            self.remote_state = SessionState::AuthenticatedTls;
                            self.certificate_generation = None;
                            Response::element(Element::new("success"))
                        }
                        Some(Err(PasswordFailure::Rejected)) => failure(INVALID_CREDENTIALS),
                        None | Some(Err(PasswordFailure::Unavailable)) => {
                            failure(IDENTITY_UNAVAILABLE)
                        }
                    }
                })
            }
            "validateauthresponse" => Some(self.validate_auth_response(message)),
            _ if self.mode == SessionMode::RemoteTls && self.principal.is_none() => {
                Some(Response::text(ACCESS_DENIED))
            }
            _ => None,
        }
    }

    fn validate_auth_response(&mut self, message: &Message) -> Response {
        // The native handler issues/caches the challenge before checking the
        // parameters, even when this request ultimately fails.
        let challenge = match self.challenge() {
            Ok(challenge) => challenge.to_owned(),
            Err(_) => return failure(MISSING_CHALLENGE),
        };
        let Some(cert) = message.parameter("cert").filter(|p| !p.value.is_empty()) else {
            return failure(INVALID_CERTIFICATE);
        };
        let Some(response) = message
            .parameter("response")
            .filter(|p| !p.value.is_empty())
        else {
            return failure(MISSING_RESPONSE);
        };
        let Some(provider) = self.services.certificates.as_ref() else {
            return failure(BAD_CHALLENGE_RESPONSE);
        };
        match provider.verify_certificate_with_generation(&cert.value, &response.value, &challenge)
        {
            Ok((principal, generation)) => {
                if self.services.revoke_certificate_sessions_on_trust_change
                    && provider.generation().ok() != Some(generation)
                {
                    return failure(BAD_CHALLENGE_RESPONSE);
                }
                if self.mode == SessionMode::RemoteTls {
                    self.principal = Some(principal);
                    self.remote_state = SessionState::AuthorizedTls;
                    self.certificate_generation = Some(generation);
                }
                Response::element(Element::new("success"))
            }
            Err(_) => failure(BAD_CHALLENGE_RESPONSE),
        }
    }
}

fn failure(message: &str) -> Response {
    Response::element(Element::text("fail", message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_protocol::{Parameter, ValueType};

    macro_rules! fixture {
        ($profile:literal, $case:literal) => {
            (
                include_bytes!(concat!(
                    "../../../docs/evidence/authentication/20261209T074018Z-7f4ccb64/",
                    $profile,
                    ".",
                    $case,
                    ".request.bin"
                ))
                .as_slice(),
                include_bytes!(concat!(
                    "../../../docs/evidence/authentication/20261209T074018Z-7f4ccb64/",
                    $profile,
                    ".",
                    $case,
                    ".response.bin"
                ))
                .as_slice(),
            )
        };
    }

    fn compare(session: &mut Session, fixture: (&[u8], &[u8])) {
        let (request, expected) = fixture;
        let request = Message::parse_xml(&request[..request.len() - 1], 8192).unwrap();
        let response = session.dispatch(&request).unwrap();
        let xml = response.to_xml(Some(&request), 8192).unwrap();
        assert_eq!(
            c4_protocol::encode_frame(xml.as_bytes(), 8192).unwrap(),
            expected
        );
    }

    #[test]
    fn remote_failures_and_access_denial_match_original_and_preserve_state() {
        let mut session = Session::new(SessionMode::RemoteTls);
        for fixture in [
            fixture!("no-client-cert", "Ping"),
            fixture!("no-client-cert", "GetVersionInfo"),
            fixture!("no-client-cert", "GetProjectVersion"),
            fixture!("no-client-cert", "IsProjectLocked"),
            fixture!("no-client-cert", "Unknown"),
            fixture!("no-client-cert", "AuthenticatePassword-missing"),
            fixture!("no-client-cert", "AuthenticatePassword-password-only"),
            fixture!("no-client-cert", "AuthenticatePassword-synthetic-pair"),
            fixture!("no-client-cert", "ValidateAuthResponse-missing"),
        ] {
            compare(&mut session, fixture);
            assert_eq!(session.state(), SessionState::AnonymousTls);
            assert!(!session.project_write_allowed());
        }
        let mut verified_transport = Session::new(SessionMode::RemoteTls);
        compare(
            &mut verified_transport,
            fixture!("trusted-client-cert", "Ping"),
        );
        assert!(!verified_transport.project_write_allowed());
    }

    #[test]
    fn authorized_local_authentication_is_a_noop_and_ordinary_methods_delegate() {
        let mut session = Session::new(SessionMode::LocalUnix);
        for fixture in [
            fixture!("local-uds", "AuthenticatePassword-missing"),
            fixture!("local-uds", "AuthenticatePassword-password-only"),
            fixture!("local-uds", "AuthenticatePassword-synthetic-pair"),
            fixture!("local-uds", "ValidateAuthResponse-missing"),
        ] {
            compare(&mut session, fixture);
        }
        assert_eq!(session.state(), SessionState::AuthorizedLocal);
        assert!(session.project_write_allowed());
        assert!(session.dispatch(&Message::new("Ping")).is_none());
        let mut tls = Session::new(SessionMode::LocalTls);
        let request = Message::new("AuthenticatePassword");
        assert_eq!(session.dispatch(&request), tls.dispatch(&request));
    }

    #[test]
    fn challenge_uses_raw_random_bytes_caches_per_session_and_matches_fixture_shape() {
        let mut session = Session::new(SessionMode::RemoteTls);
        let first = session.challenge().unwrap().to_owned();
        assert_eq!(first.len(), 44);
        assert_eq!(STANDARD.decode(&first).unwrap().len(), 32);
        assert_eq!(session.challenge().unwrap(), first);
        assert_ne!(
            Session::new(SessionMode::RemoteTls).challenge().unwrap(),
            first
        );
        let (request, response) = fixture!("no-client-cert", "GetAuthChallenge-missing");
        let text = std::str::from_utf8(&response[..response.len() - 1]).unwrap();
        let challenge = text
            .split("<challenge>")
            .nth(1)
            .unwrap()
            .split("</challenge>")
            .next()
            .unwrap();
        session.challenge = Some(challenge.into());
        compare(&mut session, (request, response));
        assert!(!session.project_write_allowed());
    }

    #[test]
    fn transport_mode_matches_exact_ipv4_local_policy_and_plain_tcp_registration() {
        assert_eq!(
            SessionMode::tls_for_peer("127.0.0.1".parse().unwrap(), &[]),
            SessionMode::LocalTls
        );
        for remote in ["127.0.0.2", "127.0.0.3", "::1", "192.0.2.1"] {
            assert_eq!(
                SessionMode::tls_for_peer(remote.parse().unwrap(), &[]),
                SessionMode::RemoteTls
            );
        }
        let local = "192.0.2.1".parse::<Ipv4Addr>().unwrap();
        assert_eq!(
            SessionMode::tls_for_peer(local.into(), &[local]),
            SessionMode::LocalTls
        );
        let mut plain = Session::new(SessionMode::PlainTcp);
        for method in [
            "GetAuthChallenge",
            "AuthenticatePassword",
            "ValidateAuthResponse",
            "Ping",
        ] {
            assert!(plain.dispatch(&Message::new(method)).is_none());
        }
        assert_eq!(plain.state(), SessionState::LegacyTcp);
        assert!(!plain.project_write_allowed());
    }

    #[test]
    fn nonempty_certificate_requires_response_and_never_grants_access_alone() {
        let mut session = Session::new(SessionMode::RemoteTls);
        let mut request = Message::new("ValidateAuthResponse");
        request.parameters.push(Parameter {
            name: "cert".into(),
            value_type: ValueType::String,
            value: "unverified certificate".into(),
        });
        assert_eq!(session.dispatch(&request), Some(failure(MISSING_RESPONSE)));
        assert_eq!(session.state(), SessionState::AnonymousTls);
        assert!(!session.project_write_allowed());
    }
}
