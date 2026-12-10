use base64::{Engine, engine::general_purpose::STANDARD};
use c4_auth::{
    Session, SessionMode, SessionState,
    backend::AuthServices,
    migration::{
        CredentialMigrationError, MAX_MIGRATION_PKCS12_BYTES, MAX_PASSWORD_ENVELOPE_BYTES,
        MAX_SELECTED_EXPORT_BYTES, migrate_selected_legacy_users_json,
    },
    password::{MAX_PASSWORD_BYTES, PasswordConfigError, PasswordDatabase, PasswordUserInput},
};
use c4_protocol::{Message, Parameter, ValueType};
use openssl::{
    asn1::Asn1Time,
    bn::BigNum,
    hash::MessageDigest,
    nid::Nid,
    pkcs7::{Pkcs7, Pkcs7Flags},
    pkcs12::Pkcs12,
    pkey::PKey,
    rsa::Rsa,
    stack::Stack,
    symm::Cipher,
    x509::{X509, X509NameBuilder},
};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

struct Recipient {
    pkcs12: Vec<u8>,
    certificate: X509,
}

const RECIPIENT_PASSWORD: &[u8] = b"synthetic-pkcs12-password";

fn recipient() -> &'static Recipient {
    static RECIPIENT: OnceLock<Recipient> = OnceLock::new();
    RECIPIENT.get_or_init(|| {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_nid(Nid::COMMONNAME, "synthetic selected-export recipient")
            .unwrap();
        let name = name.build();
        let mut certificate = X509::builder().unwrap();
        certificate.set_version(2).unwrap();
        certificate
            .set_serial_number(&BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap())
            .unwrap();
        certificate.set_subject_name(&name).unwrap();
        certificate.set_issuer_name(&name).unwrap();
        certificate.set_pubkey(&key).unwrap();
        certificate
            .set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        certificate
            .set_not_after(&Asn1Time::days_from_now(1).unwrap())
            .unwrap();
        certificate.sign(&key, MessageDigest::sha256()).unwrap();
        let certificate = certificate.build();
        let mut container = Pkcs12::builder();
        container
            .name("synthetic migration")
            .pkey(&key)
            .cert(&certificate);
        let pkcs12 = container
            .build2(std::str::from_utf8(RECIPIENT_PASSWORD).unwrap())
            .unwrap()
            .to_der()
            .unwrap();
        Recipient {
            pkcs12,
            certificate,
        }
    })
}

fn envelope(password: &[u8]) -> String {
    let mut recipients = Stack::new().unwrap();
    recipients.push(recipient().certificate.clone()).unwrap();
    STANDARD.encode(
        Pkcs7::encrypt(
            &recipients,
            password,
            Cipher::aes_256_cbc(),
            Pkcs7Flags::BINARY,
        )
        .unwrap()
        .to_der()
        .unwrap(),
    )
}

fn selected_export() -> Value {
    json!({"users": [
        {"username":"Reader", "encrypted_password":envelope(b"synthetic password ")},
        {"username":"Second", "encrypted_password":envelope("pässword\0with exact bytes\n".as_bytes())}
    ]})
}

fn migrate(export: &Value) -> Result<Vec<u8>, CredentialMigrationError> {
    migrate_selected_legacy_users_json(
        &serde_json::to_vec(export).unwrap(),
        &recipient().pkcs12,
        RECIPIENT_PASSWORD,
    )
}

#[test]
fn selected_envelopes_become_private_verifiers_and_read_only_session_credentials() {
    let export = selected_export();
    let output = migrate(&export).unwrap();
    let json = std::str::from_utf8(&output).unwrap();
    assert!(!json.contains("synthetic password"));
    assert!(!json.contains("encrypted_password"));
    assert!(!json.contains("project_write"));
    let database = PasswordDatabase::from_json(&output).unwrap();
    assert!(database.verify("Reader", "synthetic password ").is_some());
    assert!(database.verify("reader", "synthetic password ").is_none());
    assert!(database.verify("Reader", "synthetic password").is_none());
    assert!(
        database
            .verify("Second", "pässword\0with exact bytes\n")
            .is_some()
    );
    let services = Arc::new(AuthServices::default().with_password_verifier(Arc::new(database)));
    let mut session = Session::with_services(SessionMode::RemoteTls, services);
    let mut request = Message::new("AuthenticatePassword");
    for (name, value) in [("username", "Reader"), ("password", "synthetic password ")] {
        request.parameters.push(Parameter {
            name: name.into(),
            value_type: ValueType::String,
            value: value.into(),
        });
    }
    assert!(
        session
            .dispatch(&request)
            .unwrap()
            .to_xml(None, 4096)
            .unwrap()
            .contains("<success/>")
    );
    assert_eq!(session.state(), SessionState::AuthenticatedTls);
    assert!(!session.project_write_allowed());
    let second = migrate(&export).unwrap();
    let first: Value = serde_json::from_slice(&output).unwrap();
    let second: Value = serde_json::from_slice(&second).unwrap();
    assert_ne!(first["users"][0]["salt"], second["users"][0]["salt"]);
    assert_ne!(first["users"][1]["salt"], second["users"][1]["salt"]);
}

#[test]
fn selected_export_rejects_implicit_account_policy_and_duplicate_or_malformed_records() {
    for field in ["active", "role", "project_write", "password"] {
        let mut export = selected_export();
        export["users"][0][field] = true.into();
        assert_eq!(
            migrate(&export),
            Err(CredentialMigrationError::InvalidExport)
        );
    }
    let mut export = selected_export();
    export["users"][1]["username"] = "Reader".into();
    assert_eq!(
        migrate(&export),
        Err(CredentialMigrationError::InvalidExport)
    );
    let mut export = selected_export();
    export["users"][0]["username"] = "bad\nname".into();
    assert_eq!(
        migrate(&export),
        Err(CredentialMigrationError::InvalidExport)
    );
    assert_eq!(
        migrate(&json!({"users":[]})),
        Err(CredentialMigrationError::InvalidExport)
    );
    assert_eq!(
        migrate(&json!({"users":[],"extra":true})),
        Err(CredentialMigrationError::InvalidExport)
    );
    assert_eq!(
        migrate_selected_legacy_users_json(
            br#"{"users":[],"users":[]}"#,
            &recipient().pkcs12,
            RECIPIENT_PASSWORD
        ),
        Err(CredentialMigrationError::InvalidExport)
    );
}

#[test]
fn bad_recipient_envelope_or_password_fails_without_partial_output() {
    let export = selected_export();
    let bytes = serde_json::to_vec(&export).unwrap();
    for (p12, password) in [
        (&recipient().pkcs12[..], &b"wrong"[..]),
        (&b"invalid pkcs12"[..], RECIPIENT_PASSWORD),
        (&recipient().pkcs12[..], &b"password\0suffix"[..]),
    ] {
        assert_eq!(
            migrate_selected_legacy_users_json(&bytes, p12, password),
            Err(CredentialMigrationError::InvalidCredentials)
        );
    }
    for bad in ["%%%".to_owned(), STANDARD.encode(b"invalid PKCS7")] {
        let mut export = export.clone();
        export["users"][1]["encrypted_password"] = bad.into();
        assert_eq!(
            migrate(&export),
            Err(CredentialMigrationError::InvalidEnvelope)
        );
    }
    for invalid in [vec![], vec![0xff], vec![b'x'; MAX_PASSWORD_BYTES + 1]] {
        let mut export = export.clone();
        export["users"][1]["encrypted_password"] = envelope(&invalid).into();
        assert_eq!(
            migrate(&export),
            Err(CredentialMigrationError::InvalidPassword)
        );
    }
}

#[test]
fn migration_input_bounds_and_multi_user_provisioning_are_explicit() {
    assert_eq!(
        migrate_selected_legacy_users_json(&vec![b' '; MAX_SELECTED_EXPORT_BYTES + 1], &[], &[]),
        Err(CredentialMigrationError::InputLimit)
    );
    assert_eq!(
        migrate_selected_legacy_users_json(b"{}", &vec![0; MAX_MIGRATION_PKCS12_BYTES + 1], &[]),
        Err(CredentialMigrationError::InputLimit)
    );
    let export = json!({"users":[{"username":"bounded", "encrypted_password":"A".repeat(MAX_PASSWORD_ENVELOPE_BYTES + 1)}]});
    assert_eq!(
        migrate(&export),
        Err(CredentialMigrationError::InvalidExport)
    );
    assert_eq!(
        PasswordDatabase::create_users_json(&[]),
        Err(PasswordConfigError::InvalidUserCount)
    );
    assert_eq!(
        PasswordDatabase::create_users_json(&[
            PasswordUserInput {
                username: "duplicate",
                password: b"one"
            },
            PasswordUserInput {
                username: "duplicate",
                password: b"two"
            },
        ]),
        Err(PasswordConfigError::DuplicateUsername)
    );
    assert_eq!(
        PasswordDatabase::create_users_json(&[
            PasswordUserInput {
                username: "first",
                password: b"one"
            },
            PasswordUserInput {
                username: "second",
                password: &[0xff]
            },
        ]),
        Err(PasswordConfigError::InvalidPassword)
    );
}

#[test]
fn migration_keeps_default_crypto_available_after_success_and_failure() {
    const CHILD: &str = "C4_MIGRATION_PROVIDER_REGRESSION_CHILD";
    if std::env::var_os(CHILD).is_none() {
        // Other test threads or earlier crypto calls can retain providers and
        // mask the unload defect. Start with a fresh OpenSSL process context.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "migration_keeps_default_crypto_available_after_success_and_failure",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "isolated provider regression failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    fn check_default_crypto() {
        let digest = openssl::hash::hash(MessageDigest::sha256(), b"abc").unwrap();
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let key = [0_u8; 32];
        let iv = [0_u8; 16];
        let plaintext = b"synthetic post-migration cipher operation";
        let encrypted =
            openssl::symm::encrypt(Cipher::aes_256_cbc(), &key, Some(&iv), plaintext).unwrap();
        assert_eq!(
            openssl::symm::decrypt(Cipher::aes_256_cbc(), &key, Some(&iv), &encrypted).unwrap(),
            plaintext
        );
    }

    // Loading providers must survive early failure before any recipient or
    // cipher object can retain an incidental lease on the default provider.
    assert_eq!(
        migrate_selected_legacy_users_json(
            br#"{"users":[{"username":"synthetic","encrypted_password":"AA=="}]}"#,
            b"invalid PKCS12",
            b"synthetic password",
        ),
        Err(CredentialMigrationError::InvalidCredentials)
    );
    check_default_crypto();
    assert!(migrate(&selected_export()).is_ok());
    check_default_crypto();
}
