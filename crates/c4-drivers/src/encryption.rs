use crate::{DriverPackage, Script};
use c4_crypto::{LegacyAesCodec, LegacyAesError};
use openssl::{
    pkcs7::{Pkcs7, Pkcs7Flags},
    pkcs12::Pkcs12,
    provider::Provider,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EncryptedDriverCredentials {

    pub legacy_aes_key_path: Option<PathBuf>,

    pub pkcs12_path: Option<PathBuf>,
    /// Exact UTF-8 PKCS12 password bytes; no implicit newline trimming.
    pub pkcs12_password_path: Option<PathBuf>,
}

/// Safe inspection output: hashes and format metadata, never decrypted source.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EncryptedScriptInfo {
    pub decrypted_bytes: usize,
    pub sha256: String,
    pub payload_format: String,
}

impl DriverPackage {
    pub fn inspect_encrypted_script(
        &self,
        credentials: &EncryptedDriverCredentials,
        max_bytes: usize,
    ) -> Result<EncryptedScriptInfo, DecryptionError> {
        let source = decrypt(self, credentials, max_bytes)?;
        let format = if source.starts_with(b"\x1bLua") {
            "lua51_bytecode"
        } else if source.starts_with(b"\x1bLJ") {
            "luajit_bytecode"
        } else if std::str::from_utf8(&source).is_ok() {
            "utf8_text"
        } else {
            "binary"
        };
        Ok(EncryptedScriptInfo {
            decrypted_bytes: source.len(),
            sha256: openssl::sha::sha256(&source)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            payload_format: format.into(),
        })
    }
}

#[derive(Debug, Error)]
pub enum DecryptionError {
    #[error("encrypted driver requires private credential file: {0}")]
    MissingCredential(&'static str),
    #[error("encrypted driver credential I/O failed")]
    CredentialIo,
    #[error("encrypted driver credential has invalid size or encoding: {0}")]
    InvalidCredential(&'static str),
    #[error("unsupported driver encryption scheme: {0}")]
    UnsupportedScheme(String),
    #[error("encrypted driver payload is missing")]
    MissingPayload,
    #[error("encrypted driver byte limit exceeded")]
    ByteLimit,
    #[error("encrypted driver payload could not be decoded")]
    InvalidEnvelope,
    #[error("PKCS12 credentials could not be opened")]
    InvalidPkcs12,
    #[error("PKCS7 driver decryption failed")]
    Pkcs7,
}

fn private_file(
    path: Option<&Path>,
    name: &'static str,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, DecryptionError> {
    let path = path.ok_or(DecryptionError::MissingCredential(name))?;
    let mut options = OpenOptions::new();
    options.read(true);
    // Opening a FIFO before checking descriptor metadata would let a bad
    // credential path block service admission indefinitely.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    let file = options
        .open(path)
        .map_err(|_| DecryptionError::CredentialIo)?;
    let metadata = file.metadata().map_err(|_| DecryptionError::CredentialIo)?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(DecryptionError::InvalidCredential(name));
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DecryptionError::CredentialIo)?;
    if bytes.len() > max {
        return Err(DecryptionError::InvalidCredential(name));
    }
    Ok(bytes)
}

/// Validate explicitly provisioned credentials even when the entry is plain
/// Lua and a later `require` may use the encrypted module fallback.
pub(crate) fn validate_credentials(
    credentials: &EncryptedDriverCredentials,
) -> Result<(), DecryptionError> {
    if credentials.legacy_aes_key_path.is_some()
        && private_file(
            credentials.legacy_aes_key_path.as_deref(),
            "legacy_aes_key_path",
            32,
        )?
        .len()
            != 32
    {
        return Err(DecryptionError::InvalidCredential("legacy_aes_key_path"));
    }
    if credentials.pkcs12_path.is_some() || credentials.pkcs12_password_path.is_some() {
        let _ = recipient(credentials)?;
    }
    Ok(())
}

struct Recipient {
    key: openssl::pkey::PKey<openssl::pkey::Private>,
    certificate: openssl::x509::X509,
}

fn ensure_recipient_providers() -> Result<(), DecryptionError> {
    // Loading a provider disables OpenSSL's automatic default-provider load.
    // Unloading an operation-scoped lease can therefore disable SHA/AES and
    // other unrelated operations in the process, including concurrent users.
    // Static leases are never dropped; separate slots retain the default even
    // if loading the legacy provider fails. No TLS policy is changed here.
    static DEFAULT: OnceLock<Result<Provider, ()>> = OnceLock::new();
    static LEGACY: OnceLock<Result<Provider, ()>> = OnceLock::new();
    for (slot, name) in [(&DEFAULT, "default"), (&LEGACY, "legacy")] {
        slot.get_or_init(|| Provider::load(None, name).map_err(|_| ()))
            .as_ref()
            .map_err(|_| DecryptionError::InvalidPkcs12)?;
    }
    Ok(())
}

fn recipient(credentials: &EncryptedDriverCredentials) -> Result<Recipient, DecryptionError> {
    let p12 = private_file(credentials.pkcs12_path.as_deref(), "pkcs12_path", 1 << 20)?;
    let password = private_file(
        credentials.pkcs12_password_path.as_deref(),
        "pkcs12_password_path",
        4096,
    )?;
    let password = std::str::from_utf8(&password)
        .map_err(|_| DecryptionError::InvalidCredential("pkcs12_password_path"))?;

    ensure_recipient_providers()?;
    let parsed = Pkcs12::from_der(&p12)
        .and_then(|p| p.parse2(password))
        .map_err(|_| DecryptionError::InvalidPkcs12)?;
    let key = parsed.pkey.ok_or(DecryptionError::InvalidPkcs12)?;
    let certificate = parsed.cert.ok_or(DecryptionError::InvalidPkcs12)?;
    if !certificate
        .public_key()
        .map_err(|_| DecryptionError::InvalidPkcs12)?
        .public_eq(&key)
    {
        return Err(DecryptionError::InvalidPkcs12);
    }
    Ok(Recipient { key, certificate })
}

fn legacy_aes(input: &[u8], key: &[u8], max: usize) -> Result<Zeroizing<Vec<u8>>, DecryptionError> {
    let map_error = |error| match error {
        LegacyAesError::KeyIo => DecryptionError::CredentialIo,
        LegacyAesError::InvalidKeySize => DecryptionError::InvalidCredential("legacy_aes_key_path"),
        LegacyAesError::EmptyInput | LegacyAesError::InvalidEnvelope => {
            DecryptionError::InvalidEnvelope
        }
        LegacyAesError::ByteLimit => DecryptionError::ByteLimit,
    };
    LegacyAesCodec::from_key_bytes(key)
        .map_err(map_error)?
        .decrypt(input, max)
        .map_err(map_error)
}

pub(crate) fn decrypt(
    package: &DriverPackage,
    credentials: &EncryptedDriverCredentials,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, DecryptionError> {
    let Script::Encrypted { path, scheme } = &package.script else {
        return Err(DecryptionError::MissingPayload);
    };
    let inline;
    let payload = if let Some(path) = path {
        package
            .resources
            .get(&format!("{path}.encrypted"))
            .or_else(|| package.resources.get(path))
            .map(Vec::as_slice)
            .ok_or(DecryptionError::MissingPayload)?
    } else {
        let doc = roxmltree::Document::parse(&package.manifest_xml)
            .map_err(|_| DecryptionError::MissingPayload)?;
        let node = doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("config"))
            .and_then(|n| n.children().find(|n| n.has_tag_name("script")))
            .ok_or(DecryptionError::MissingPayload)?;
        inline = node
            .children()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>();
        inline.as_bytes()
    };
    match scheme.as_str() {
        "1" => {
            let key = private_file(
                credentials.legacy_aes_key_path.as_deref(),
                "legacy_aes_key_path",
                32,
            )?;
            legacy_aes(payload, &key, max)
        }
        "2" => decrypt_module(payload, credentials, max),
        _ => Err(DecryptionError::UnsupportedScheme(scheme.clone())),
    }
}

pub(crate) fn decrypt_module(
    payload: &[u8],
    credentials: &EncryptedDriverCredentials,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, DecryptionError> {
    if payload.len() > max {
        return Err(DecryptionError::ByteLimit);
    }
    let recipient = recipient(credentials)?;
    let output = Zeroizing::new(
        Pkcs7::from_der(payload)
            .and_then(|p| p.decrypt(&recipient.key, &recipient.certificate, Pkcs7Flags::BINARY))
            .map_err(|_| DecryptionError::Pkcs7)?,
    );
    if output.len() > max {
        return Err(DecryptionError::ByteLimit);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::legacy_aes;
    use aes::cipher::{KeyIvInit, StreamCipher};
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn recipient_drop_preserves_default_provider_algorithms() {
        const CHILD: &str = "C4_RECIPIENT_PROVIDER_LIFETIME_TEST";
        if std::env::var_os(CHILD).is_none() {
            // A separate process prevents an unrelated test's provider lease
            // from hiding the last-recipient-drop regression.
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "encryption::tests::recipient_drop_preserves_default_provider_algorithms",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(
                status.success(),
                "isolated provider lifetime regression failed"
            );
            return;
        }

        use openssl::{
            asn1::Asn1Time,
            hash::{MessageDigest, hash},
            pkcs12::Pkcs12,
            pkey::PKey,
            rsa::Rsa,
            symm::{Cipher, decrypt, encrypt},
            x509::{X509, X509NameBuilder},
        };
        let scratch = tempfile::tempdir().unwrap();
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", "synthetic provider lifetime test")
            .unwrap();
        let name = name.build();
        let mut certificate = X509::builder().unwrap();
        certificate.set_version(2).unwrap();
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
        let container = Pkcs12::builder()
            .name("synthetic")
            .pkey(&key)
            .cert(&certificate)
            .build2("synthetic password")
            .unwrap()
            .to_der()
            .unwrap();
        let pkcs12_path = scratch.path().join("recipient.p12");
        let password_path = scratch.path().join("password.bin");
        std::fs::write(&pkcs12_path, container).unwrap();
        std::fs::write(&password_path, b"synthetic password").unwrap();
        let credentials = super::EncryptedDriverCredentials {
            pkcs12_path: Some(pkcs12_path),
            pkcs12_password_path: Some(password_path),
            ..Default::default()
        };

        fn assert_default_algorithms() {
            // Fallible EVP hashing reports provider unavailability safely.
            assert_eq!(
                hash(MessageDigest::sha256(), b"abc").unwrap().as_ref(),
                &[
                    0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d,
                    0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10,
                    0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
                ]
            );
            // NIST SP800-38A AES-256-CBC first-block vector. encrypt also
            // appends a PKCS7 block, which is checked by the round trip.
            let key = [
                0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae, 0xf0, 0x85, 0x7d,
                0x77, 0x81, 0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61, 0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3,
                0x09, 0x14, 0xdf, 0xf4,
            ];
            let iv = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
            let plaintext = [
                0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93,
                0x17, 0x2a,
            ];
            let ciphertext = encrypt(Cipher::aes_256_cbc(), &key, Some(&iv), &plaintext).unwrap();
            assert_eq!(
                &ciphertext[..16],
                &[
                    0xf5, 0x8c, 0x4c, 0x04, 0xd6, 0xe5, 0xf1, 0xba, 0x77, 0x9e, 0xab, 0xfb, 0x5f,
                    0x7b, 0xfb, 0xd6
                ]
            );
            assert_eq!(
                decrypt(Cipher::aes_256_cbc(), &key, Some(&iv), &ciphertext).unwrap(),
                plaintext
            );
        }

        // The algorithm checks must still succeed after the very last local
        // recipient has dropped, and while other threads create/drop more.
        drop(super::recipient(&credentials).unwrap());
        assert_default_algorithms();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..16 {
                    drop(super::recipient(&credentials).unwrap());
                }
            });
            scope.spawn(|| {
                for _ in 0..64 {
                    assert_default_algorithms();
                }
            });
        });
        assert_default_algorithms();
    }

    #[test]
    fn legacy_stream_handles_partial_blocks_and_bounds() {
        let key = [0x5a; 32];
        let mut iv = [0; 16];
        iv[15] = 1;
        let original = b"print('synthetic encrypted driver')\n";
        let mut encrypted = original.to_vec();
        ctr::Ctr128BE::<aes::Aes256>::new(&key.into(), &iv.into()).apply_keystream(&mut encrypted);
        let encoded = STANDARD.encode(encrypted);
        assert_eq!(
            legacy_aes(encoded.as_bytes(), &key, original.len())
                .unwrap()
                .as_slice(),
            original
        );
        assert!(legacy_aes(encoded.as_bytes(), &key, original.len() - 1).is_err());
        assert!(legacy_aes(b"%%%", &key, 100).is_err());
        assert!(legacy_aes(encoded.as_bytes(), &key[..31], 100).is_err());
    }

    #[test]
    #[ignore = "requires original backup and C4_PRIVATE_CREDENTIALS directory; emits no plaintext"]
    fn decrypted_original_bytes_match_original_native_crypto_hashes() {
        use crate::{DriverPackage, EncryptedDriverCredentials, PackageLimits};
        use std::path::PathBuf;
        let backup = PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"));
        let private = PathBuf::from(
            std::env::var_os("C4_PRIVATE_CREDENTIALS").expect("set C4_PRIVATE_CREDENTIALS"),
        );
        let credentials = EncryptedDriverCredentials {
            legacy_aes_key_path: Some(private.join("legacy-aes.key")),
            pkcs12_path: Some(private.join("drivers.p12")),
            pkcs12_password_path: Some(private.join("drivers-password.bin")),
        };
        let cases = [
            (
                "deb/opt/control4/var/drivers/c4i/blind_cardaccess_two_wire.c4i",
                11524,
                "314f7450c92d6f16d0994c4cfbc06f29c074532f2f09de9530c810cfbe20f1dc",
            ),
            (
                "device/www/c4z/augustlock.c4z",
                22815,
                "5d02085a6421964e567344fdcc3db5692d1306f81f16e390b61368a6788df560",
            ),
            (
                "device/www/c4z/Rhapsody.c4z",
                8165,
                "9fa63c42995969676e3bcadf6a669c4bb9f3400c56c783f3a5c0586723f599ef",
            ),
        ];
        for (path, length, hash) in cases {
            let package = DriverPackage::load(backup.join(path), PackageLimits::default()).unwrap();
            let output = super::decrypt(&package, &credentials, 16 << 20).unwrap();
            assert_eq!(output.len(), length);
            let actual: String = openssl::sha::sha256(&output)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(actual, hash, "decrypted bytes for {path}");
            assert!(std::str::from_utf8(&output).is_ok());
            assert!(!output.starts_with(b"\x1bLua") && !output.starts_with(b"\x1bLJ"));
        }
    }

    #[test]
    #[ignore = "requires explicit private recipient and original saved-property oracle outputs"]
    fn saved_property_bytes_match_original_pkcs7_decoder() {
        let private = std::path::PathBuf::from(
            std::env::var_os("C4_PRIVATE_CREDENTIALS").expect("set C4_PRIVATE_CREDENTIALS"),
        );
        let oracle = std::path::PathBuf::from(
            std::env::var_os("C4_PRIVATE_PROPERTY_ORACLE").expect("set C4_PRIVATE_PROPERTY_ORACLE"),
        );
        let credentials = super::EncryptedDriverCredentials {
            pkcs12_path: Some(private.join("drivers.p12")),
            pkcs12_password_path: Some(private.join("drivers-password.bin")),
            ..Default::default()
        };
        for (index, expected_bytes) in [(1, 8), (2, 220), (3, 40), (4, 8)] {
            let der = std::fs::read(oracle.join(format!("property-{index}.der"))).unwrap();
            let original = zeroize::Zeroizing::new(
                std::fs::read(oracle.join(format!("original-{index}.bin"))).unwrap(),
            );
            let modern = super::decrypt_module(&der, &credentials, 65536).unwrap();
            assert_eq!(modern.len(), expected_bytes);
            // Boolean assertion deliberately avoids printing private values or
            // low-entropy plaintext hashes on a mismatch.
            assert!(
                modern.as_slice() == original.as_slice(),
                "saved property byte mismatch at fixture {index}"
            );
        }
    }
}
