//! Common-name based second-phase authentication.

//!
//! Message bounds, optional peer-name pinning and default terminal failures are
//! explicit local policies. Select `FailurePolicy::Retry` to allow correcting
//! messages in the same handshake. The protocol has no nonce and provides no
//! cross-session replay resistance. Transport framing and peer identity binding are external.

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::digest::{Context, SHA256};
use std::{error, fmt};
use subtle::ConstantTimeEq;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommonName(String);

impl CommonName {
    /// Match the validator: nonempty, without ASCII space, colon,
    /// carriage return or newline. Other whitespace is not silently rejected.
    pub fn new(name: impl Into<String>) -> Result<Self, Error> {
        let name = name.into();
        if name.is_empty()
            || name
                .bytes()
                .any(|byte| matches!(byte, b' ' | b':' | b'\r' | b'\n'))
        {
            return Err(Error::InvalidCommonName);
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Local byte bound, not a native protocol constant.
    pub max_message_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_message_bytes: 4096,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FailurePolicy {
    /// Local default: invalid input terminates the instance.
    #[default]
    Terminal,
    /// Keep the current awaiting state after an invalid message or proof.
    /// A corrected message must pass every check again. Out-of-order API calls
    /// still terminate the instance; a completed instance cannot consume
    /// handshake messages again.
    Retry,
}

/// The proof stays opaque at the wire boundary so callers can select a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireMessage {
    Challenge { server: CommonName },
    Response { client: CommonName, proof: String },
    Authenticated,
}

impl WireMessage {
    pub fn parse(input: &str, limits: Limits) -> Result<Self, Error> {
        bound(input.len(), limits)?;
        if input == "authenticated" {
            return Ok(Self::Authenticated);
        }
        // Native splitStr compresses adjacent delimiters, while retaining
        // empty leading/trailing fields. Neither endpoint can be empty in
        // these message shapes; don't silently accept an extra endpoint colon.
        if input.starts_with(':') || input.ends_with(':') {
            return Err(Error::InvalidArity);
        }
        let mut parts = input.split(':').filter(|part| !part.is_empty());
        if parts.next() != Some("auth") {
            return Err(Error::InvalidToken);
        }
        let name = parts.next().ok_or(Error::InvalidArity)?;
        let proof = parts.next();
        if parts.next().is_some() {
            return Err(Error::InvalidArity);
        }
        let name = CommonName::new(name)?;
        match proof {
            None => Ok(Self::Challenge { server: name }),
            Some(proof) => {
                proof_field(proof)?;
                Ok(Self::Response {
                    client: name,
                    proof: proof.into(),
                })
            }
        }
    }

    pub fn encode(&self, limits: Limits) -> Result<String, Error> {
        // Bound before allocation, including caller-supplied opaque proof text.
        let length = match self {
            Self::Challenge { server } => 5_usize.checked_add(server.as_str().len()),
            Self::Response { client, proof } => {
                proof_field(proof)?;
                6_usize
                    .checked_add(client.as_str().len())
                    .and_then(|size| size.checked_add(proof.len()))
            }
            Self::Authenticated => Some("authenticated".len()),
        }
        .ok_or(Error::MessageTooLarge)?;
        bound(length, limits)?;
        Ok(match self {
            Self::Challenge { server } => format!("auth:{}", server.as_str()),
            Self::Response { client, proof } => format!("auth:{}:{proof}", client.as_str()),
            Self::Authenticated => "authenticated".into(),
        })
    }
}

fn bound(length: usize, limits: Limits) -> Result<(), Error> {
    if length > limits.max_message_bytes {
        Err(Error::MessageTooLarge)
    } else {
        Ok(())
    }
}

fn proof_field(proof: &str) -> Result<(), Error> {
    // A framing policy for an opaque proof, not a guessed SHA/Base64 validator.
    if proof.is_empty()
        || proof
            .bytes()
            .any(|byte| matches!(byte, b':' | b'\r' | b'\n'))
    {
        return Err(Error::InvalidProofField);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct ProofContext<'a> {
    pub server: &'a CommonName,
    pub client: &'a CommonName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    Unavailable,
    Failed,
}

/// Caller-defined proof policy. Verification must bind the actual names in
/// context and perform the policy's own cryptographic comparison. These methods
/// have no default success path and do not perform transport authentication.
pub trait ProofProvider {
    fn generate(&mut self, _context: ProofContext<'_>) -> Result<String, ProofError> {
        Err(ProofError::Unavailable)
    }

    fn verify(&mut self, _context: ProofContext<'_>, _proof: &str) -> Result<bool, ProofError> {
        Err(ProofError::Unavailable)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableProofProvider;

impl ProofProvider for UnavailableProofProvider {}

/// Deterministic common-name proof. This has no secret or
/// nonce and does not verify certificate trust, key possession or permissions.
/// Bind the names to the authenticated transport separately.
///
/// ```
/// use c4_auth::two_phase::{CommonName, NativeProofProvider, ProofContext};
/// let server = CommonName::new("server.example").unwrap();
/// let client = CommonName::new("client.example").unwrap();
/// let proof = NativeProofProvider::proof(ProofContext {
///     server: &server,
///     client: &client,
/// });
/// assert_eq!(proof, "t4fLcOAzMhX+y3iwl3bsbsWny7bzVW1zHBv/rnqkY7Y=");
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeProofProvider;

impl NativeProofProvider {
    /// Base64(SHA256(server || native separator || client)), over exact UTF-8
    /// bytes without terminators or name normalization. The initializer at ELF
    /// 0x30c0 constructs the separator from file offset 0x65da; `base64Hash` at
    /// ELF 0x34d0 appends it between object fields +0 and +4.
    pub fn proof(context: ProofContext<'_>) -> String {
        const SEPARATOR: &[u8; 11] = b"\x1e\xf1\x12\x11\x20\xd8\xbe\xcd\xcd\xab\xd9";
        let mut digest = Context::new(&SHA256);
        digest.update(context.server.as_str().as_bytes());
        digest.update(SEPARATOR);
        digest.update(context.client.as_str().as_bytes());
        STANDARD.encode(digest.finish().as_ref())
    }
}

impl ProofProvider for NativeProofProvider {
    fn generate(&mut self, context: ProofContext<'_>) -> Result<String, ProofError> {
        Ok(Self::proof(context))
    }

    fn verify(&mut self, context: ProofContext<'_>, proof: &str) -> Result<bool, ProofError> {
        let expected = Self::proof(context);
        // Match native encoded-text equality (including padding and case) with
        // a constant-time comparison for equal-length inputs.
        Ok(bool::from(expected.as_bytes().ct_eq(proof.as_bytes())))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidCommonName,
    MessageTooLarge,
    InvalidToken,
    InvalidArity,
    InvalidProofField,
    InvalidState,
    UnexpectedMessage,
    UnexpectedCommonName,
    ProofUnavailable,
    ProofProviderFailed,
    ProofRejected,
}

impl From<ProofError> for Error {
    fn from(error: ProofError) -> Self {
        match error {
            ProofError::Unavailable => Self::ProofUnavailable,
            ProofError::Failed => Self::ProofProviderFailed,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidCommonName => "invalid two-phase common name",
            Self::MessageTooLarge => "two-phase message exceeds its configured byte limit",
            Self::InvalidToken => "invalid two-phase message token",
            Self::InvalidArity => "invalid two-phase message field count",
            Self::InvalidProofField => "invalid two-phase proof field",
            Self::InvalidState => "two-phase message arrived in an invalid state",
            Self::UnexpectedMessage => "unexpected two-phase message kind",
            Self::UnexpectedCommonName => {
                "two-phase peer common name does not match the configured identity"
            }
            Self::ProofUnavailable => "two-phase proof generation or verification is unavailable",
            Self::ProofProviderFailed => "two-phase proof provider failed",
            Self::ProofRejected => "two-phase proof was rejected",
        })
    }
}

impl error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerState {
    Ready,
    AwaitingResponse,
    Authenticated,
    Failed,
}

pub struct Server {
    name: CommonName,
    expected_client: Option<CommonName>,
    peer: Option<CommonName>,
    limits: Limits,
    failure_policy: FailurePolicy,
    state: ServerState,
}

impl Server {
    pub fn new(name: CommonName, expected_client: Option<CommonName>) -> Self {
        Self::with_limits(name, expected_client, Limits::default())
    }

    pub fn with_limits(
        name: CommonName,
        expected_client: Option<CommonName>,
        limits: Limits,
    ) -> Self {
        Self {
            name,
            expected_client,
            peer: None,
            limits,
            failure_policy: FailurePolicy::Terminal,
            state: ServerState::Ready,
        }
    }

    pub fn state(&self) -> ServerState {
        self.state
    }
    pub fn is_authenticated(&self) -> bool {
        self.state == ServerState::Authenticated
    }
    pub fn peer(&self) -> Option<&CommonName> {
        self.peer.as_ref()
    }

    /// Choose handling of subsequent invalid messages. Changing policy does
    /// not revive an instance that has already entered `Failed`.
    pub fn with_failure_policy(mut self, policy: FailurePolicy) -> Self {
        self.failure_policy = policy;
        self
    }

    pub fn start(&mut self) -> Result<String, Error> {
        let result = if self.state != ServerState::Ready {
            Err(Error::InvalidState)
        } else {
            WireMessage::Challenge {
                server: self.name.clone(),
            }
            .encode(self.limits)
        };
        self.state = if result.is_ok() {
            ServerState::AwaitingResponse
        } else {
            self.peer = None;
            ServerState::Failed
        };
        result
    }

    pub fn receive_response(
        &mut self,
        input: &str,
        provider: &mut (impl ProofProvider + ?Sized),
    ) -> Result<String, Error> {
        let result = (|| {
            if self.state != ServerState::AwaitingResponse {
                return Err(Error::InvalidState);
            }
            let WireMessage::Response { client, proof } = WireMessage::parse(input, self.limits)?
            else {
                return Err(Error::UnexpectedMessage);
            };
            if self
                .expected_client
                .as_ref()
                .is_some_and(|expected| expected != &client)
            {
                return Err(Error::UnexpectedCommonName);
            }
            let reply = WireMessage::Authenticated.encode(self.limits)?;
            if !provider.verify(
                ProofContext {
                    server: &self.name,
                    client: &client,
                },
                &proof,
            )? {
                return Err(Error::ProofRejected);
            }
            Ok((client, reply))
        })();
        match result {
            Ok((peer, reply)) => {
                self.peer = Some(peer);
                self.state = ServerState::Authenticated;
                Ok(reply)
            }
            Err(error) => {
                self.peer = None;
                if self.failure_policy != FailurePolicy::Retry
                    || self.state != ServerState::AwaitingResponse
                {
                    self.state = ServerState::Failed;
                }
                Err(error)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientState {
    AwaitingChallenge,
    AwaitingAcknowledgement,
    Completed,
    Failed,
}

pub struct Client {
    name: CommonName,
    expected_server: Option<CommonName>,
    peer: Option<CommonName>,
    limits: Limits,
    failure_policy: FailurePolicy,
    state: ClientState,
}

impl Client {
    pub fn new(name: CommonName, expected_server: Option<CommonName>) -> Self {
        Self::with_limits(name, expected_server, Limits::default())
    }

    pub fn with_limits(
        name: CommonName,
        expected_server: Option<CommonName>,
        limits: Limits,
    ) -> Self {
        Self {
            name,
            expected_server,
            peer: None,
            limits,
            failure_policy: FailurePolicy::Terminal,
            state: ClientState::AwaitingChallenge,
        }
    }

    pub fn state(&self) -> ClientState {
        self.state
    }
    /// The peer acknowledged a generated response. This is not a local proof
    /// verification, certificate validation or Director application permission.
    pub fn is_complete(&self) -> bool {
        self.state == ClientState::Completed
    }
    pub fn peer(&self) -> Option<&CommonName> {
        self.peer.as_ref()
    }

    /// Choose handling of subsequent invalid messages. Changing policy does
    /// not revive an instance that has already entered `Failed`.
    pub fn with_failure_policy(mut self, policy: FailurePolicy) -> Self {
        self.failure_policy = policy;
        self
    }

    pub fn respond(
        &mut self,
        input: &str,
        provider: &mut (impl ProofProvider + ?Sized),
    ) -> Result<String, Error> {
        let result = (|| {
            if self.state != ClientState::AwaitingChallenge {
                return Err(Error::InvalidState);
            }
            let WireMessage::Challenge { server } = WireMessage::parse(input, self.limits)? else {
                return Err(Error::UnexpectedMessage);
            };
            if self
                .expected_server
                .as_ref()
                .is_some_and(|expected| expected != &server)
            {
                return Err(Error::UnexpectedCommonName);
            }
            let proof = provider.generate(ProofContext {
                server: &server,
                client: &self.name,
            })?;
            let response = WireMessage::Response {
                client: self.name.clone(),
                proof,
            }
            .encode(self.limits)?;
            Ok((server, response))
        })();
        match result {
            Ok((peer, response)) => {
                self.peer = Some(peer);
                self.state = ClientState::AwaitingAcknowledgement;
                Ok(response)
            }
            Err(error) => {
                self.peer = None;
                if self.failure_policy != FailurePolicy::Retry
                    || self.state != ClientState::AwaitingChallenge
                {
                    self.state = ClientState::Failed;
                }
                Err(error)
            }
        }
    }

    pub fn finish(&mut self, input: &str) -> Result<(), Error> {
        let result = (|| {
            if self.state != ClientState::AwaitingAcknowledgement {
                return Err(Error::InvalidState);
            }
            if WireMessage::parse(input, self.limits)? != WireMessage::Authenticated {
                return Err(Error::UnexpectedMessage);
            }
            Ok(())
        })();
        if result.is_ok() {
            self.state = ClientState::Completed;
        } else if self.failure_policy != FailurePolicy::Retry
            || self.state != ClientState::AwaitingAcknowledgement
        {
            self.peer = None;
            self.state = ClientState::Failed;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(value: &str) -> CommonName {
        CommonName::new(value).unwrap()
    }

    #[derive(Default)]
    struct SyntheticProof {
        generated: usize,
        verified: usize,
    }
    impl ProofProvider for SyntheticProof {
        fn generate(&mut self, context: ProofContext<'_>) -> Result<String, ProofError> {
            assert_eq!(context.server.as_str(), "server.example");
            assert_eq!(context.client.as_str(), "client.example");
            self.generated += 1;
            Ok("externally-supplied-proof".into())
        }
        fn verify(&mut self, context: ProofContext<'_>, proof: &str) -> Result<bool, ProofError> {
            assert_eq!(context.server.as_str(), "server.example");
            assert_eq!(context.client.as_str(), "client.example");
            self.verified += 1;
            Ok(proof == "externally-supplied-proof")
        }
    }

    #[test]
    fn native_proof_matches_recovered_vectors_and_binds_both_exact_names() {
        for (server, client, expected) in [
            (
                "server.example",
                "client.example",
                "t4fLcOAzMhX+y3iwl3bsbsWny7bzVW1zHBv/rnqkY7Y=",
            ),
            ("a", "b", "CSq02MzzOXIKl2gS+zrtZszdrEerYaTR58Y07mWYLOk="),
            ("b", "a", "AJww+VFzQuregyKEYaSzYIeu0wPUxB84nII6RPN071I="),
        ] {
            let server = name(server);
            let client = name(client);
            let context = ProofContext {
                server: &server,
                client: &client,
            };
            let mut provider = NativeProofProvider;
            assert_eq!(provider.generate(context).unwrap(), expected);
            assert!(provider.verify(context, expected).unwrap());
            for invalid in [
                String::new(),
                expected.trim_end_matches('=').to_owned(),
                expected.to_lowercase(),
                format!("{expected}="),
            ] {
                assert!(!provider.verify(context, &invalid).unwrap());
            }
            let different_client = name("another-client");
            assert!(
                !provider
                    .verify(
                        ProofContext {
                            client: &different_client,
                            ..context
                        },
                        expected
                    )
                    .unwrap()
            );
            let different_server = name("another-server");
            assert!(
                !provider
                    .verify(
                        ProofContext {
                            server: &different_server,
                            ..context
                        },
                        expected
                    )
                    .unwrap()
            );
        }
    }

    #[test]
    fn native_provider_completes_handshake_and_failed_restart_clears_peer() {
        let mut server = Server::new(name("server.example"), Some(name("client.example")));
        let mut client = Client::new(name("client.example"), Some(name("server.example")));
        let mut native = NativeProofProvider;
        let provider: &mut dyn ProofProvider = &mut native;
        let challenge = server.start().unwrap();
        let response = client.respond(&challenge, provider).unwrap();
        assert_eq!(
            response,
            "auth:client.example:t4fLcOAzMhX+y3iwl3bsbsWny7bzVW1zHBv/rnqkY7Y="
        );
        let acknowledgement = server.receive_response(&response, provider).unwrap();
        client.finish(&acknowledgement).unwrap();
        assert!(server.is_authenticated());
        assert!(client.is_complete());
        assert_eq!(server.peer(), Some(&name("client.example")));
        assert_eq!(client.peer(), Some(&name("server.example")));
        assert_eq!(server.start(), Err(Error::InvalidState));
        assert!(!server.is_authenticated());
        assert_eq!(server.peer(), None);
    }

    #[test]
    fn literal_wire_vectors_and_native_name_checks() {
        let limits = Limits::default();
        for (wire, expected) in [
            (
                "auth:server.example",
                WireMessage::Challenge {
                    server: name("server.example"),
                },
            ),
            (
                "auth:client.example:YXNkZA==",
                WireMessage::Response {
                    client: name("client.example"),
                    proof: "YXNkZA==".into(),
                },
            ),
            ("authenticated", WireMessage::Authenticated),
        ] {
            assert_eq!(WireMessage::parse(wire, limits).unwrap(), expected);
            assert_eq!(expected.encode(limits).unwrap(), wire);
        }
        for invalid in [
            "",
            "has space",
            "has:colon",
            "has\rcarriage",
            "has\nnewline",
        ] {
            assert_eq!(CommonName::new(invalid), Err(Error::InvalidCommonName));
        }
        for valid in [
            "lower-UPPER.42",
            "café",
            "tab\tname",
            "nonbreaking\u{a0}space",
        ] {
            assert_eq!(name(valid).as_str(), valid);
        }
    }

    #[test]
    fn parser_rejects_wrong_token_arity_empty_proof_and_oversized_bytes() {
        let limits = Limits::default();
        for invalid in [
            "Auth:name",
            "auth",
            "auth:",
            "auth:name:",
            "auth:name:proof:extra",
            " auth:name",
            "authenticated\n",
            "auth:name:proof\r\n",
        ] {
            assert!(WireMessage::parse(invalid, limits).is_err(), "{invalid:?}");
        }
        let wire = "auth:café";
        assert!(
            WireMessage::parse(
                wire,
                Limits {
                    max_message_bytes: wire.len() - 1
                }
            )
            .is_err()
        );
        assert!(
            WireMessage::parse(
                wire,
                Limits {
                    max_message_bytes: wire.len()
                }
            )
            .is_ok()
        );
        assert!(
            WireMessage::Response {
                client: name("client"),
                proof: "bad:field".into()
            }
            .encode(limits)
            .is_err()
        );
        assert!(
            WireMessage::Challenge {
                server: name("server")
            }
            .encode(Limits {
                max_message_bytes: 3
            })
            .is_err()
        );
    }

    #[test]
    fn explicit_external_provider_drives_handshake_without_director_authorization() {
        let mut server = Server::new(name("server.example"), Some(name("client.example")));
        let mut client = Client::new(name("client.example"), Some(name("server.example")));
        let mut provider = SyntheticProof::default();
        assert!(!server.is_authenticated());
        assert!(!client.is_complete());
        let challenge = server.start().unwrap();
        assert_eq!(challenge, "auth:server.example");
        let response = client.respond(&challenge, &mut provider).unwrap();
        assert_eq!(response, "auth:client.example:externally-supplied-proof");
        assert_eq!(client.state(), ClientState::AwaitingAcknowledgement);
        assert!(!server.is_authenticated());
        let acknowledgement = server.receive_response(&response, &mut provider).unwrap();
        assert_eq!(acknowledgement, "authenticated");
        assert!(server.is_authenticated());
        assert_eq!(server.peer(), Some(&name("client.example")));
        client.finish(&acknowledgement).unwrap();
        assert!(client.is_complete());
        assert_eq!(provider.generated, 1);
        assert_eq!(provider.verified, 1);
        let director = crate::Session::new(crate::SessionMode::RemoteTls);
        assert_eq!(director.state(), crate::SessionState::AnonymousTls);
        assert!(!director.project_write_allowed());
        // A completed instance cannot consume the response twice. This does
        // not claim that a deterministic provider prevents cross-session replay.
        assert_eq!(
            server.receive_response(&response, &mut provider),
            Err(Error::InvalidState)
        );
        assert!(!server.is_authenticated());
        assert_eq!(provider.verified, 1);
    }

    #[test]
    fn unavailable_provider_never_fabricates_positive_authentication() {
        let mut unavailable = UnavailableProofProvider;
        let mut server = Server::new(name("server.example"), None);
        server.start().unwrap();
        assert_eq!(
            server.receive_response("auth:client.example:proof", &mut unavailable),
            Err(Error::ProofUnavailable)
        );
        assert_eq!(server.state(), ServerState::Failed);
        assert!(!server.is_authenticated());
        let mut client = Client::new(name("client.example"), None);
        assert_eq!(
            client.respond("auth:server.example", &mut unavailable),
            Err(Error::ProofUnavailable)
        );
        assert_eq!(client.state(), ClientState::Failed);
        assert!(!client.is_complete());
    }

    #[test]
    fn early_data_wrong_names_and_bad_proofs_remain_unauthenticated() {
        let mut proof = SyntheticProof::default();
        let mut early = Server::new(name("server.example"), None);
        assert_eq!(
            early.receive_response("auth:client.example:externally-supplied-proof", &mut proof),
            Err(Error::InvalidState)
        );
        assert!(!early.is_authenticated());
        assert_eq!(proof.verified, 0);
        let mut wrong_name = Server::new(name("server.example"), Some(name("client.example")));
        wrong_name.start().unwrap();
        assert_eq!(
            wrong_name.receive_response(
                "auth:intruder.example:externally-supplied-proof",
                &mut proof
            ),
            Err(Error::UnexpectedCommonName)
        );
        assert_eq!(proof.verified, 0);
        let mut rejected = Server::new(name("server.example"), None);
        rejected.start().unwrap();
        assert_eq!(
            rejected.receive_response("auth:client.example:wrong-proof", &mut proof),
            Err(Error::ProofRejected)
        );
        assert!(!rejected.is_authenticated());
        assert_eq!(rejected.peer(), None);
        assert_eq!(proof.verified, 1);
        let mut wrong_server = Client::new(name("client.example"), Some(name("server.example")));
        assert_eq!(
            wrong_server.respond("auth:intruder.example", &mut proof),
            Err(Error::UnexpectedCommonName)
        );
        assert_eq!(proof.generated, 0);
    }

    #[test]
    fn malformed_messages_and_premature_acknowledgement_are_terminal() {
        for invalid in [
            "authenticated",
            "auth:only-name",
            "auth:client.example:proof:extra",
            "auth:bad name:proof",
        ] {
            let mut server = Server::new(name("server.example"), None);
            let mut proof = SyntheticProof::default();
            server.start().unwrap();
            assert!(server.receive_response(invalid, &mut proof).is_err());
            assert_eq!(server.state(), ServerState::Failed);
            assert!(!server.is_authenticated());
            assert_eq!(proof.verified, 0);
        }
        let mut client = Client::new(name("client.example"), None);
        assert_eq!(client.finish("authenticated"), Err(Error::InvalidState));
        assert!(!client.is_complete());
        let mut client = Client::new(name("client.example"), None);
        client
            .respond("auth:server.example", &mut SyntheticProof::default())
            .unwrap();
        assert_eq!(
            client.finish("auth:server.example"),
            Err(Error::UnexpectedMessage)
        );
        assert!(!client.is_complete());
    }

    #[test]
    fn provider_failure_and_generated_invalid_or_oversized_proof_fail_closed() {
        struct Failed;
        impl ProofProvider for Failed {
            fn verify(&mut self, _: ProofContext<'_>, _: &str) -> Result<bool, ProofError> {
                Err(ProofError::Failed)
            }
        }
        let mut server = Server::new(name("server.example"), None);
        server.start().unwrap();
        assert_eq!(
            server.receive_response("auth:client.example:proof", &mut Failed),
            Err(Error::ProofProviderFailed)
        );
        assert!(!server.is_authenticated());
        struct Generated(&'static str);
        impl ProofProvider for Generated {
            fn generate(&mut self, _: ProofContext<'_>) -> Result<String, ProofError> {
                Ok(self.0.into())
            }
        }
        for invalid in ["", "contains:separator", "contains\nnewline"] {
            let mut client = Client::new(name("client.example"), None);
            assert_eq!(
                client.respond("auth:server.example", &mut Generated(invalid)),
                Err(Error::InvalidProofField)
            );
            assert_eq!(client.state(), ClientState::Failed);
        }
        let mut client = Client::with_limits(
            name("client.example"),
            None,
            Limits {
                max_message_bytes: 20,
            },
        );
        assert_eq!(
            client.respond(
                "auth:server.example",
                &mut Generated("proof-that-makes-the-response-too-long")
            ),
            Err(Error::MessageTooLarge)
        );
        assert!(!client.is_complete());
    }
}
