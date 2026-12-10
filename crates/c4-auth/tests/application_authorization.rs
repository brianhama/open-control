//! Security boundaries exercised through the public Director session API.
//! Every certificate/key is created in memory for this test process. These
//! tests do not read controller credentials or claim native account migration.
use base64::{Engine, engine::general_purpose::STANDARD};
use c4_auth::{
    ACCESS_DENIED, INVALID_CERTIFICATE, INVALID_CREDENTIALS, MISSING_RESPONSE, Session,
    SessionMode, SessionState,
    backend::{AuthServices, CertificateFailure, CertificateVerifier, Principal},
    certificate::{ProductCertificateVerifier, ReloadableCertificateVerifier},
    password::PasswordDatabase,
};
use c4_protocol::{
    Message, Parameter, ValueType,
    response::{Element, Response},
};
use openssl::{
    asn1::{Asn1Object, Asn1OctetString, Asn1Time},
    bn::BigNum,
    ec::{EcGroup, EcKey},
    hash::MessageDigest,
    nid::Nid,
    pkey::{Id, PKey, Private},
    rsa::{Padding, Rsa},
    sign::Signer,
    x509::{
        X509, X509CrlBuilder, X509Extension, X509NameBuilder, X509RevokedBuilder,
        extension::{AuthorityKeyIdentifier, BasicConstraints, ExtendedKeyUsage, KeyUsage},
    },
};
use std::{
    sync::{Arc, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

struct Identity {
    certificate: X509,
    key: PKey<Private>,
}

struct Pki {
    ca: Identity,
    other_ca: Identity,
    leaf: Identity,
    untrusted: Identity,
    expired: X509,
    ec_leaf: Identity,
}

fn rsa_key() -> PKey<Private> {
    PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap()
}

fn certificate(
    key: &PKey<Private>,
    name: &str,
    serial: u32,
    issuer: Option<&Identity>,
    expired: bool,
) -> X509 {
    certificate_with_kind(key, name, serial, issuer, expired, issuer.is_none())
}

fn certificate_with_kind(
    key: &PKey<Private>,
    name: &str,
    serial: u32,
    issuer: Option<&Identity>,
    expired: bool,
    is_ca: bool,
) -> X509 {
    let now: i64 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap();
    let mut subject = X509NameBuilder::new().unwrap();
    subject.append_entry_by_nid(Nid::COMMONNAME, name).unwrap();
    let subject = subject.build();
    let mut builder = X509::builder().unwrap();
    builder.set_version(2).unwrap();
    builder
        .set_serial_number(&BigNum::from_u32(serial).unwrap().to_asn1_integer().unwrap())
        .unwrap();
    builder.set_subject_name(&subject).unwrap();
    builder
        .set_issuer_name(issuer.map_or(subject.as_ref(), |ca| ca.certificate.subject_name()))
        .unwrap();
    builder.set_pubkey(key).unwrap();
    builder
        .set_not_before(&Asn1Time::from_unix(now - 3600).unwrap())
        .unwrap();
    builder
        .set_not_after(&Asn1Time::from_unix(if expired { now - 60 } else { now + 86400 }).unwrap())
        .unwrap();
    if is_ca {
        builder
            .append_extension(BasicConstraints::new().critical().ca().build().unwrap())
            .unwrap();
        builder
            .append_extension(
                KeyUsage::new()
                    .critical()
                    .key_cert_sign()
                    .crl_sign()
                    .build()
                    .unwrap(),
            )
            .unwrap();
    } else {
        builder
            .append_extension(BasicConstraints::new().critical().build().unwrap())
            .unwrap();
        builder
            .append_extension(
                KeyUsage::new()
                    .critical()
                    .digital_signature()
                    .build()
                    .unwrap(),
            )
            .unwrap();
        builder
            .append_extension(ExtendedKeyUsage::new().client_auth().build().unwrap())
            .unwrap();
    }
    builder
        .sign(issuer.map_or(key, |ca| &ca.key), MessageDigest::sha256())
        .unwrap();
    builder.build()
}

fn pki() -> &'static Pki {
    static PKI: OnceLock<Pki> = OnceLock::new();
    PKI.get_or_init(|| {
        let key = rsa_key();
        let ca = Identity {
            certificate: certificate(&key, "synthetic product CA", 1, None, false),
            key,
        };
        let key = rsa_key();
        let leaf = Identity {
            certificate: certificate(&key, "synthetic authorized client", 2, Some(&ca), false),
            key,
        };
        let key = rsa_key();
        let other_ca = Identity {
            certificate: certificate(&key, "different synthetic CA", 3, None, false),
            key,
        };
        let key = rsa_key();
        let untrusted = Identity {
            certificate: certificate(
                &key,
                "untrusted synthetic client",
                4,
                Some(&other_ca),
                false,
            ),
            key,
        };
        let expired = certificate(&leaf.key, "expired synthetic client", 5, Some(&ca), true);
        let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
        let key = PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap();
        let ec_leaf = Identity {
            certificate: certificate(&key, "synthetic EC client", 6, Some(&ca), false),
            key,
        };
        Pki {
            ca,
            other_ca,
            leaf,
            untrusted,
            expired,
            ec_leaf,
        }
    })
}

fn services(with_password: bool) -> Arc<AuthServices> {
    let verifier =
        ProductCertificateVerifier::from_ca_pem(&pki().ca.certificate.to_pem().unwrap()).unwrap();
    let mut services = AuthServices::default().with_certificate_verifier(Arc::new(verifier));
    if with_password {
        // Python hashlib.pbkdf2_hmac SHA-256, salt bytes(range(16)), 600000
        // iterations, dklen=32. The account is local synthetic test data.
        let database = PasswordDatabase::from_json(
            br#"{"users":[{"username":"reader","salt":"AAECAwQFBgcICQoLDA0ODw==","iterations":600000,"password_hash":"uC3QPX4/nOoAAc6oePTl/GKzoPRbZXpseSNi2Qg7Vio="}]}"#,
        )
        .unwrap();
        services = services.with_password_verifier(Arc::new(database));
    }
    Arc::new(services)
}

fn request(method: &str, parameters: &[(&str, &str)]) -> Message {
    let mut message = Message::new(method);
    message.parameters = parameters
        .iter()
        .map(|(name, value)| Parameter {
            name: (*name).into(),
            value_type: ValueType::String,
            value: (*value).into(),
        })
        .collect();
    message
}

fn sign(key: &PKey<Private>, bytes: &[u8]) -> String {
    let mut signer = Signer::new(MessageDigest::sha256(), key).unwrap();
    if key.id() == Id::RSA {
        signer.set_rsa_padding(Padding::PKCS1).unwrap();
    }
    signer.update(bytes).unwrap();
    STANDARD.encode(signer.sign_to_vec().unwrap())
}

fn response_for(session: &mut Session, identity: &Identity) -> Message {
    let challenge = STANDARD.decode(session.challenge().unwrap()).unwrap();
    let signature = sign(&identity.key, &challenge);
    let pem = String::from_utf8(identity.certificate.to_pem().unwrap()).unwrap();
    request(
        "ValidateAuthResponse",
        &[("cert", &pem), ("response", &signature)],
    )
}

fn assert_success(session: &mut Session, message: &Message) {
    assert_eq!(
        session.dispatch(message),
        Some(Response::element(Element::new("success")))
    );
}

fn assert_failure(session: &mut Session, message: &Message) {
    let response = session
        .dispatch(message)
        .expect("session auth command handled");
    let xml = response.to_xml(Some(message), 2 << 20).unwrap();
    assert!(xml.contains("<fail>"), "unexpected auth response: {xml}");
}

fn assert_anonymous(session: &mut Session) {
    assert_eq!(session.state(), SessionState::AnonymousTls);
    assert!(session.principal().is_none());
    assert!(!session.project_write_allowed());
    assert_eq!(
        session.dispatch(&Message::new("Ping")),
        Some(Response::text(ACCESS_DENIED))
    );
}

#[test]
fn password_authentication_allows_commands_keeps_project_lock_and_can_upgrade_by_certificate() {
    let mut session = Session::with_services(SessionMode::RemoteTls, services(true));
    assert_anonymous(&mut session);
    for (username, password) in [
        ("reader", "incorrect"),
        ("unknown", "synthetic-known-password"),
    ] {
        let message = request(
            "AuthenticatePassword",
            &[("username", username), ("password", password)],
        );
        assert_eq!(
            session.dispatch(&message),
            Some(Response::element(Element::text(
                "fail",
                INVALID_CREDENTIALS
            )))
        );
        assert_anonymous(&mut session);
    }
    assert_success(
        &mut session,
        &request(
            "AuthenticatePassword",
            &[
                ("username", "reader"),
                ("password", "synthetic-known-password"),
            ],
        ),
    );
    assert_eq!(session.state(), SessionState::AuthenticatedTls);
    assert_eq!(session.principal().unwrap().name, "reader");
    assert!(session.dispatch(&Message::new("Ping")).is_none());
    assert!(!session.project_write_allowed());

    // A rejected certificate cannot erase or elevate the verified password
    // identity. A separately verified product certificate can elevate it.
    let bad_certificate = response_for(&mut session, &pki().untrusted);
    assert_failure(&mut session, &bad_certificate);
    assert_eq!(session.state(), SessionState::AuthenticatedTls);
    assert_eq!(session.principal().unwrap().name, "reader");
    assert!(!session.project_write_allowed());
    assert!(session.dispatch(&Message::new("Ping")).is_none());
    let valid_certificate = response_for(&mut session, &pki().leaf);
    assert_success(&mut session, &valid_certificate);
    assert_eq!(session.state(), SessionState::AuthorizedTls);
    assert!(session.project_write_allowed());
}

#[test]
fn trusted_certificate_and_matching_key_authorize_only_the_issuing_connection() {
    let services = services(false);
    let mut first = Session::with_services(SessionMode::RemoteTls, services.clone());
    let valid = response_for(&mut first, &pki().leaf);
    assert_success(&mut first, &valid);
    assert_eq!(first.state(), SessionState::AuthorizedTls);
    assert!(first.project_write_allowed());
    assert!(first.dispatch(&Message::new("Ping")).is_none());
    let first_challenge = first.challenge().unwrap().to_owned();

    let mut second = Session::with_services(SessionMode::RemoteTls, services);
    assert_ne!(second.challenge().unwrap(), first_challenge);
    assert_failure(&mut second, &valid);
    assert_anonymous(&mut second);
    let second_response = response_for(&mut second, &pki().leaf);
    assert_success(&mut second, &second_response);
    assert!(second.project_write_allowed());
    assert!(first.project_write_allowed());
}

#[test]
fn signatures_require_product_trust_matching_rsa_key_and_raw_connection_challenge() {
    let services = services(false);
    let pem = String::from_utf8(pki().leaf.certificate.to_pem().unwrap()).unwrap();
    for kind in [
        "wrong CA",
        "wrong key",
        "wrong challenge",
        "encoded challenge",
    ] {
        let mut session = Session::with_services(SessionMode::RemoteTls, services.clone());
        let challenge_text = session.challenge().unwrap().to_owned();
        let mut challenge = STANDARD.decode(&challenge_text).unwrap();
        let message = match kind {
            "wrong CA" => response_for(&mut session, &pki().untrusted),
            "wrong key" => request(
                "ValidateAuthResponse",
                &[
                    ("cert", &pem),
                    ("response", &sign(&pki().untrusted.key, &challenge)),
                ],
            ),
            "wrong challenge" => {
                challenge[0] ^= 1;
                request(
                    "ValidateAuthResponse",
                    &[
                        ("cert", &pem),
                        ("response", &sign(&pki().leaf.key, &challenge)),
                    ],
                )
            }
            "encoded challenge" => request(
                "ValidateAuthResponse",
                &[
                    ("cert", &pem),
                    (
                        "response",
                        &sign(&pki().leaf.key, challenge_text.as_bytes()),
                    ),
                ],
            ),
            _ => unreachable!(),
        };
        assert_failure(&mut session, &message);
        assert_anonymous(&mut session);
    }
}

#[test]
fn expired_certificates_and_ec_signatures_do_not_authorize() {
    let services = services(false);
    let expired_pem = String::from_utf8(pki().expired.to_pem().unwrap()).unwrap();
    let mut expired_session = Session::with_services(SessionMode::RemoteTls, services.clone());
    let challenge = STANDARD
        .decode(expired_session.challenge().unwrap())
        .unwrap();
    let expired_request = request(
        "ValidateAuthResponse",
        &[
            ("cert", &expired_pem),
            ("response", &sign(&pki().leaf.key, &challenge)),
        ],
    );
    assert_failure(&mut expired_session, &expired_request);
    assert_anonymous(&mut expired_session);

    // This leaf chains to the correct CA and has a valid ECDSA signature.
    // The Director application proof profile specifically requires RSA.
    let mut ec_session = Session::with_services(SessionMode::RemoteTls, services);
    let ec_request = response_for(&mut ec_session, &pki().ec_leaf);
    assert_failure(&mut ec_session, &ec_request);
    assert_anonymous(&mut ec_session);
}

fn crl_pem(
    issuer: &Identity,
    signing_key: &PKey<Private>,
    revoked: Option<&X509>,
    last_update: i64,
    next_update: i64,
) -> Vec<u8> {
    let mut builder = X509CrlBuilder::new().unwrap();
    builder
        .set_issuer_name(issuer.certificate.subject_name())
        .unwrap();
    builder
        .set_last_update(&Asn1Time::from_unix(last_update).unwrap())
        .unwrap();
    builder
        .set_next_update(&Asn1Time::from_unix(next_update).unwrap())
        .unwrap();
    let context_certificate = X509::builder().unwrap();
    let context = context_certificate.x509v3_context(Some(&issuer.certificate), None);
    builder
        .append_extension(
            AuthorityKeyIdentifier::new()
                .issuer(true)
                .build(&context)
                .unwrap(),
        )
        .unwrap();
    // DER INTEGER 1, the CRL sequence number, wrapped as an extension value.
    builder
        .append_extension(
            X509Extension::new_from_der(
                &Asn1Object::from_str("2.5.29.20").unwrap(),
                false,
                &Asn1OctetString::new_from_bytes(&[0x02, 0x01, 0x01]).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    if let Some(certificate) = revoked {
        let mut entry = X509RevokedBuilder::new().unwrap();
        entry
            .set_serial_number(certificate.serial_number())
            .unwrap();
        entry
            .set_revocation_date(&Asn1Time::from_unix(last_update).unwrap())
            .unwrap();
        builder.add_revoked(entry.build()).unwrap();
    }
    builder.sort().unwrap();
    builder.sign(signing_key, MessageDigest::sha256()).unwrap();
    builder.build().unwrap().to_pem().unwrap()
}

struct CrlFile(std::path::PathBuf);

impl CrlFile {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-product-crl-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        Self(path)
    }

    fn verifier(&self) -> ProductCertificateVerifier {
        ProductCertificateVerifier::from_ca_pem_with_crl_file(
            &pki().ca.certificate.to_pem().unwrap(),
            &self.0,
        )
        .unwrap()
    }
}

impl Drop for CrlFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn opt_in_current_signed_crl_authorizes_clear_leaf_and_denies_revoked_leaf() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for revoked in [false, true] {
        let file = CrlFile::new(&crl_pem(
            &pki().ca,
            &pki().ca.key,
            revoked.then_some(&pki().leaf.certificate),
            now - 60,
            now + 3600,
        ));
        let services =
            Arc::new(AuthServices::default().with_certificate_verifier(Arc::new(file.verifier())));
        let mut session = Session::with_services(SessionMode::RemoteTls, services);
        let response = response_for(&mut session, &pki().leaf);
        if revoked {
            assert_failure(&mut session, &response);
            assert_anonymous(&mut session);
        } else {
            assert_success(&mut session, &response);
            assert!(session.project_write_allowed());
        }
    }
}

#[test]
fn stale_future_untrusted_or_wrong_issuer_crls_fail_without_session_upgrade() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let crls = [
        crl_pem(&pki().ca, &pki().ca.key, None, now - 3600, now - 60),
        crl_pem(&pki().ca, &pki().ca.key, None, now + 60, now + 3600),
        crl_pem(&pki().ca, &pki().untrusted.key, None, now - 60, now + 3600),
        crl_pem(
            &pki().untrusted,
            &pki().untrusted.key,
            None,
            now - 60,
            now + 3600,
        ),
    ];
    for crl in crls {
        let file = CrlFile::new(&crl);
        let services =
            Arc::new(AuthServices::default().with_certificate_verifier(Arc::new(file.verifier())));
        let mut session = Session::with_services(SessionMode::RemoteTls, services);
        let response = response_for(&mut session, &pki().leaf);
        assert_failure(&mut session, &response);
        assert_anonymous(&mut session);
    }
}

#[test]
fn crl_configuration_rejects_missing_empty_oversized_and_non_crl_files() {
    let ca = pki().ca.certificate.to_pem().unwrap();
    let file = CrlFile::new(b"");
    assert!(ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, &file.0).is_err());
    std::fs::write(&file.0, &ca).unwrap();
    assert!(ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, &file.0).is_err());
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file.0)
        .unwrap()
        .set_len(c4_auth::certificate::MAX_CRL_FILE_BYTES as u64 + 1)
        .unwrap();
    assert!(ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, &file.0).is_err());
    std::fs::remove_file(&file.0).unwrap();
    assert!(ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, &file.0).is_err());
    assert!(
        ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, std::env::temp_dir()).is_err()
    );
}

#[test]
fn explicit_trust_renewal_swaps_complete_snapshots_and_failed_reload_retains_previous_trust() {
    let verifier = Arc::new(ReloadableCertificateVerifier::new(
        ProductCertificateVerifier::from_ca_pem(&pki().ca.certificate.to_pem().unwrap()).unwrap(),
    ));
    let services = Arc::new(AuthServices::default().with_certificate_verifier(verifier.clone()));
    let mut first = Session::with_services(SessionMode::RemoteTls, services.clone());
    let response = response_for(&mut first, &pki().leaf);
    assert_success(&mut first, &response);

    assert!(verifier.reload_from_ca_pem(b"invalid replacement").is_err());
    let mut after_failed_reload = Session::with_services(SessionMode::RemoteTls, services.clone());
    let response = response_for(&mut after_failed_reload, &pki().leaf);
    assert_success(&mut after_failed_reload, &response);

    verifier
        .reload_from_ca_pem(&pki().other_ca.certificate.to_pem().unwrap())
        .unwrap();
    let mut renewed = Session::with_services(SessionMode::RemoteTls, services.clone());
    let old_response = response_for(&mut renewed, &pki().leaf);
    assert_failure(&mut renewed, &old_response);
    assert_anonymous(&mut renewed);
    let new_response = response_for(&mut renewed, &pki().untrusted);
    assert_success(&mut renewed, &new_response);
    // A provider reload changes subsequent verifications. Session expiry and
    // active connection revocation require an explicit listener/session policy.
    assert!(first.project_write_allowed());
}

#[test]
fn explicit_crl_reload_changes_subsequent_verifications() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let clear = CrlFile::new(&crl_pem(
        &pki().ca,
        &pki().ca.key,
        None,
        now - 60,
        now + 3600,
    ));
    let revoked = CrlFile::new(&crl_pem(
        &pki().ca,
        &pki().ca.key,
        Some(&pki().leaf.certificate),
        now - 60,
        now + 3600,
    ));
    let verifier = Arc::new(ReloadableCertificateVerifier::new(clear.verifier()));
    let services = Arc::new(AuthServices::default().with_certificate_verifier(verifier.clone()));
    let mut first = Session::with_services(SessionMode::RemoteTls, services.clone());
    let response = response_for(&mut first, &pki().leaf);
    assert_success(&mut first, &response);
    let ca = pki().ca.certificate.to_pem().unwrap();
    assert!(
        verifier
            .reload_from_ca_pem_with_crl_file(&ca, clear.0.with_extension("absent"))
            .is_err()
    );
    verifier
        .reload_from_ca_pem_with_crl_file(&ca, &revoked.0)
        .unwrap();
    let mut next = Session::with_services(SessionMode::RemoteTls, services);
    let response = response_for(&mut next, &pki().leaf);
    assert_failure(&mut next, &response);
    assert_anonymous(&mut next);
}

#[test]
fn opted_in_trust_replacement_revokes_an_existing_certificate_session() {
    let verifier = Arc::new(ReloadableCertificateVerifier::new(
        ProductCertificateVerifier::from_ca_pem(&pki().ca.certificate.to_pem().unwrap()).unwrap(),
    ));
    let services = Arc::new(
        AuthServices::default()
            .with_certificate_verifier(verifier.clone())
            .with_certificate_session_revocation(true),
    );
    let mut session = Session::with_services(SessionMode::RemoteTls, services.clone());
    let response = response_for(&mut session, &pki().leaf);
    assert_success(&mut session, &response);
    assert!(session.certificate_authorization_is_current());
    assert!(session.project_write_allowed());
    let generation = verifier.generation().unwrap();
    assert!(verifier.reload_from_ca_pem(b"invalid replacement").is_err());
    assert_eq!(verifier.generation().unwrap(), generation);
    assert!(session.certificate_authorization_is_current());

    verifier
        .reload_from_ca_pem(&pki().other_ca.certificate.to_pem().unwrap())
        .unwrap();
    assert!(!session.certificate_authorization_is_current());
    assert_eq!(session.state(), SessionState::AnonymousTls);
    assert!(session.principal().is_none());
    assert!(!session.project_write_allowed());
    assert_anonymous(&mut session);
    let stale_response = response_for(&mut session, &pki().leaf);
    assert_failure(&mut session, &stale_response);
    let new_response = response_for(&mut session, &pki().untrusted);
    assert_success(&mut session, &new_response);
    assert!(session.certificate_authorization_is_current());
}

#[test]
fn trust_generations_do_not_revoke_password_or_local_sessions() {
    let verifier = Arc::new(ReloadableCertificateVerifier::new(
        ProductCertificateVerifier::from_ca_pem(&pki().ca.certificate.to_pem().unwrap()).unwrap(),
    ));
    let database = PasswordDatabase::from_json(
        br#"{"users":[{"username":"reader","salt":"AAECAwQFBgcICQoLDA0ODw==","iterations":600000,"password_hash":"uC3QPX4/nOoAAc6oePTl/GKzoPRbZXpseSNi2Qg7Vio="}]}"#,
    ).unwrap();
    let services = Arc::new(
        AuthServices::default()
            .with_certificate_verifier(verifier.clone())
            .with_password_verifier(Arc::new(database))
            .with_certificate_session_revocation(true),
    );
    let mut password = Session::with_services(SessionMode::RemoteTls, services.clone());
    assert_success(
        &mut password,
        &request(
            "AuthenticatePassword",
            &[
                ("username", "reader"),
                ("password", "synthetic-known-password"),
            ],
        ),
    );
    let local = Session::with_services(SessionMode::LocalUnix, services);
    verifier
        .reload_from_ca_pem(&pki().other_ca.certificate.to_pem().unwrap())
        .unwrap();
    assert!(password.certificate_authorization_is_current());
    assert_eq!(password.state(), SessionState::AuthenticatedTls);
    assert_eq!(password.principal().unwrap().name, "reader");
    assert!(password.dispatch(&Message::new("Ping")).is_none());
    assert!(!password.project_write_allowed());
    assert!(local.certificate_authorization_is_current());
    assert!(local.project_write_allowed());
}

#[test]
fn verification_cannot_tag_an_old_trust_result_with_a_new_generation() {
    use std::sync::atomic::{AtomicU64, Ordering};
    struct ReplacedDuringVerification(AtomicU64);
    impl CertificateVerifier for ReplacedDuringVerification {
        fn verify_certificate(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<Principal, CertificateFailure> {
            unreachable!("session must request the verified trust generation");
        }
        fn generation(&self) -> Result<u64, CertificateFailure> {
            Ok(self.0.load(Ordering::SeqCst))
        }
        fn verify_certificate_with_generation(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(Principal, u64), CertificateFailure> {
            let accepted_under = self.0.load(Ordering::SeqCst);
            self.0.store(accepted_under + 1, Ordering::SeqCst);
            Ok((
                Principal {
                    name: "synthetic-certificate".into(),
                },
                accepted_under,
            ))
        }
    }
    let services = Arc::new(
        AuthServices::default()
            .with_certificate_verifier(Arc::new(ReplacedDuringVerification(AtomicU64::new(0))))
            .with_certificate_session_revocation(true),
    );
    let mut session = Session::with_services(SessionMode::RemoteTls, services);
    assert_failure(
        &mut session,
        &request(
            "ValidateAuthResponse",
            &[("cert", "synthetic"), ("response", "synthetic")],
        ),
    );
    assert_anonymous(&mut session);
}

#[test]
fn full_chain_revocation_requires_current_crls_for_each_issuer() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = rsa_key();
    let intermediate = Identity {
        certificate: certificate_with_kind(
            &key,
            "synthetic intermediate CA",
            20,
            Some(&pki().ca),
            false,
            true,
        ),
        key,
    };
    let key = rsa_key();
    let leaf = Identity {
        certificate: certificate(
            &key,
            "synthetic intermediate client",
            21,
            Some(&intermediate),
            false,
        ),
        key,
    };
    let mut ca = pki().ca.certificate.to_pem().unwrap();
    ca.extend(intermediate.certificate.to_pem().unwrap());
    let root_crl = crl_pem(&pki().ca, &pki().ca.key, None, now - 60, now + 3600);
    let intermediate_crl = crl_pem(&intermediate, &intermediate.key, None, now - 60, now + 3600);
    let mut complete = root_crl.clone();
    complete.extend(&intermediate_crl);
    for (crls, accepted) in [
        (root_crl, false),
        (intermediate_crl, false),
        (complete, true),
    ] {
        let file = CrlFile::new(&crls);
        let verifier = ProductCertificateVerifier::from_ca_pem_with_crl_file(&ca, &file.0).unwrap();
        let services =
            Arc::new(AuthServices::default().with_certificate_verifier(Arc::new(verifier)));
        let mut session = Session::with_services(SessionMode::RemoteTls, services);
        let response = response_for(&mut session, &leaf);
        if accepted {
            assert_success(&mut session, &response);
        } else {
            assert_failure(&mut session, &response);
            assert_anonymous(&mut session);
        }
    }
}

#[test]
fn malformed_and_missing_fields_fail_without_changing_authorization() {
    let services = services(false);
    let pem = String::from_utf8(pki().leaf.certificate.to_pem().unwrap()).unwrap();
    let cases = [
        request("ValidateAuthResponse", &[]),
        request("ValidateAuthResponse", &[("response", "signature")]),
        request("ValidateAuthResponse", &[("cert", &pem)]),
        request(
            "ValidateAuthResponse",
            &[("cert", ""), ("response", "signature")],
        ),
        request("ValidateAuthResponse", &[("cert", &pem), ("response", "")]),
        request(
            "ValidateAuthResponse",
            &[("cert", "malformed certificate"), ("response", "signature")],
        ),
        request(
            "ValidateAuthResponse",
            &[("cert", &pem), ("response", "not base64!")],
        ),
        request(
            "ValidateAuthResponse",
            &[
                ("cert", &"x".repeat(64 * 1024 + 1)),
                ("response", "signature"),
            ],
        ),
        request(
            "ValidateAuthResponse",
            &[("cert", &pem), ("response", &"A".repeat(16 * 1024 + 1))],
        ),
    ];
    for (index, message) in cases.iter().enumerate() {
        let mut session = Session::with_services(SessionMode::RemoteTls, services.clone());
        if index == 0 || index == 1 || index == 3 {
            assert_eq!(
                session.dispatch(message),
                Some(Response::element(Element::text(
                    "fail",
                    INVALID_CERTIFICATE
                )))
            );
        } else if index == 2 || index == 4 {
            assert_eq!(
                session.dispatch(message),
                Some(Response::element(Element::text("fail", MISSING_RESPONSE)))
            );
        } else {
            assert_failure(&mut session, message);
        }
        assert_anonymous(&mut session);
    }
    for parameters in [
        vec![],
        vec![("username", "reader")],
        vec![("password", "synthetic-known-password")],
    ] {
        let mut session = Session::with_services(SessionMode::RemoteTls, services.clone());
        assert_eq!(
            session.dispatch(&request("AuthenticatePassword", &parameters)),
            Some(Response::element(Element::text(
                "fail",
                INVALID_CREDENTIALS
            )))
        );
        assert_anonymous(&mut session);
    }
}

#[test]
fn certificate_material_is_not_an_authorization_provider() {
    let mut session = Session::new(SessionMode::RemoteTls);
    let valid_signature = response_for(&mut session, &pki().leaf);
    assert_failure(&mut session, &valid_signature);
    assert_anonymous(&mut session);
    assert!(ProductCertificateVerifier::from_ca_pem(&[]).is_err());
    assert!(ProductCertificateVerifier::from_ca_pem(b"not a certificate").is_err());
}
