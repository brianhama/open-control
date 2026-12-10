use base64::{Engine, engine::general_purpose::STANDARD};
use c4_crypto::{LegacyAesCodec, LegacyAesError};
use openssl::symm::{Cipher, decrypt, encrypt};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

// Public, synthetic test material. OpenSSL is a separate implementation from
// the RustCrypto AES/CTR code used by LegacyAesCodec.
const KEY: [u8; 32] = [
    0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae, 0xf0, 0x85, 0x7d, 0x77, 0x81,
    0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61, 0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3, 0x09, 0x14, 0xdf, 0xf4,
];

fn reference_ciphertext(input: &[u8]) -> Vec<u8> {
    let mut counter = [0u8; 16];
    counter[15] = 1;
    encrypt(Cipher::aes_256_ctr(), &KEY, Some(&counter), input).unwrap()
}

fn reference_envelope(input: &[u8]) -> String {
    let encoded = STANDARD.encode(reference_ciphertext(input));
    let mut envelope = String::new();
    for line in encoded.as_bytes().chunks(64) {
        envelope.push_str(std::str::from_utf8(line).unwrap());
        envelope.push('\n');
    }
    envelope
}

#[test]
fn replays_all_original_base64_fixtures_with_synthetic_aes_key() {
    // Its source, hashes and limitations live alongside the fixture file.
    let fixtures: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/crypto/base64-fixtures.json"
    ))
    .unwrap();
    let fixtures = fixtures.as_array().unwrap();
    assert_eq!(fixtures.len(), 49);
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    let mut successful = 0;
    let mut failed = 0;
    for (index, case) in fixtures.iter().enumerate() {
        assert_eq!(case["index"].as_u64().unwrap(), index as u64);
        let result = codec.decrypt(case["input"].as_str().unwrap().as_bytes(), 4096);
        if case["failed"].as_bool().unwrap() {
            failed += 1;
            assert!(result.is_err(), "native Base64 case {index} must fail");
        } else {
            successful += 1;
            let hex = case["decoded_hex"].as_str().unwrap();
            assert_eq!(hex.len() % 2, 0, "native Base64 case {index}");
            let decoded: Vec<_> = (0..hex.len())
                .step_by(2)
                .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
                .collect();
            let mut counter = [0u8; 16];
            counter[15] = 1;
            let expected = decrypt(Cipher::aes_256_ctr(), &KEY, Some(&counter), &decoded).unwrap();
            let actual =
                result.unwrap_or_else(|error| panic!("native Base64 case {index}: {error}"));
            assert_eq!(actual.as_slice(), expected, "native Base64 case {index}");
        }
    }
    assert_eq!(successful, 30);
    assert_eq!(failed, 19);
}

#[test]
fn matches_independent_aes_256_ctr_reference_with_counter_one() {
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    // Crossing 4,080 bytes also checks the carry from counter 255 to 256.
    for size in [1, 15, 16, 17, 47, 48, 49, 96, 97, 257, 4097] {
        let plaintext: Vec<u8> = (0..size).map(|index| index as u8).collect();
        let expected = reference_envelope(&plaintext);
        assert_eq!(codec.encrypt(&plaintext, expected.len()).unwrap(), expected);
        assert_eq!(
            codec
                .decrypt(expected.as_bytes(), plaintext.len())
                .unwrap()
                .as_slice(),
            plaintext
        );
        let compact = STANDARD.encode(reference_ciphertext(&plaintext));
        assert_eq!(
            codec
                .decrypt(compact.as_bytes(), plaintext.len())
                .unwrap()
                .as_slice(),
            plaintext
        );
    }
}

#[test]
fn retains_binary_plaintext_and_uses_exact_64_column_base64_lines() {
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    let mut plaintext: Vec<u8> = (0..=255).collect();
    plaintext.extend_from_slice(b"\0\0\xff\xfe\0");
    assert!(std::str::from_utf8(&plaintext).is_err());
    let expected = reference_envelope(&plaintext);
    let actual = codec.encrypt(&plaintext, expected.len()).unwrap();
    assert_eq!(actual, expected);
    assert!(actual.ends_with('\n'));
    assert!(!actual.ends_with("\n\n"));
    let lines: Vec<_> = actual.lines().collect();
    assert!(lines.len() > 1);
    assert!(lines[..lines.len() - 1].iter().all(|line| line.len() == 64));
    assert!((1..=64).contains(&lines.last().unwrap().len()));
    assert_eq!(
        codec
            .decrypt(actual.as_bytes(), plaintext.len())
            .unwrap()
            .as_slice(),
        plaintext
    );
}

#[test]
fn enforces_complete_envelope_and_plaintext_limits_at_boundaries() {
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    for size in [1, 2, 3, 48, 49, 96, 97] {
        let plaintext = vec![0xff; size];
        let envelope = reference_envelope(&plaintext);
        assert_eq!(codec.encrypt(&plaintext, envelope.len()).unwrap(), envelope);
        assert!(matches!(
            codec.encrypt(&plaintext, envelope.len() - 1),
            Err(LegacyAesError::ByteLimit)
        ));
        assert!(matches!(
            codec.encrypt(&plaintext, 0),
            Err(LegacyAesError::ByteLimit)
        ));
        assert_eq!(
            codec.decrypt(envelope.as_bytes(), size).unwrap().as_slice(),
            plaintext
        );
        assert!(matches!(
            codec.decrypt(envelope.as_bytes(), size - 1),
            Err(LegacyAesError::ByteLimit)
        ));
        assert!(matches!(
            codec.decrypt(envelope.as_bytes(), 0),
            Err(LegacyAesError::ByteLimit)
        ));
    }
    // An input bound also covers whitespace before decoding the envelope.
    assert!(matches!(
        codec.decrypt(&vec![b' '; 1045], 10),
        Err(LegacyAesError::ByteLimit)
    ));
}

#[test]
fn rejects_empty_inputs_and_malformed_envelopes_without_plaintext() {
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    assert!(matches!(
        codec.encrypt(b"", 0),
        Err(LegacyAesError::EmptyInput)
    ));
    assert!(matches!(
        codec.decrypt(b"", 0),
        Err(LegacyAesError::EmptyInput)
    ));
    assert!(matches!(
        codec.decrypt(b"\0YQ==", 20),
        Err(LegacyAesError::EmptyInput)
    ));
    for malformed in [
        b"%%%%".as_slice(),
        b"%%%\n",
        b"YQ\0=",
        b"Y Q==",
        b" \t\r\n",
        b"\t \0YQ==",
    ] {
        assert!(matches!(
            codec.decrypt(malformed, 100),
            Err(LegacyAesError::InvalidEnvelope)
        ));
    }
}

#[test]
fn accepts_ascii_whitespace_in_newline_envelopes() {
    let codec = LegacyAesCodec::from_key_bytes(&KEY).unwrap();
    let plaintext: Vec<u8> = (0..97).collect();
    let expected = reference_envelope(&plaintext);
    let spaced = format!(
        " \t\r\n{}",
        expected
            .lines()
            .map(|line| format!("\t{line} \r\n"))
            .collect::<String>()
    );
    assert_eq!(
        codec
            .decrypt(spaced.as_bytes(), plaintext.len())
            .unwrap()
            .as_slice(),
        plaintext
    );
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "c4-crypto-aes-{}-{timestamp}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validates_binary_key_files_and_keeps_key_material_and_paths_out_of_debug_errors() {
    let directory = TestDirectory::new();
    let key_path = directory.0.join("sensitive-owner-credential-path.bin");
    let key = [b'Z'; 32];
    fs::write(&key_path, key).unwrap();
    let codec = LegacyAesCodec::from_key_file(&key_path).unwrap();
    let direct = LegacyAesCodec::from_key_bytes(&key).unwrap();
    assert_eq!(
        codec.encrypt(b"\0\xffbinary", 100).unwrap(),
        direct.encrypt(b"\0\xffbinary", 100).unwrap()
    );
    let debug = format!("{codec:?}");
    assert!(debug.contains("LegacyAesCodec"));
    for secret in [
        "ZZZZZZZZ",
        "90, 90",
        "5a5a5a5a",
        "sensitive-owner-credential-path",
    ] {
        assert!(!debug.contains(secret));
    }
    for size in [0, 1, 31, 33, 64] {
        assert!(matches!(
            LegacyAesCodec::from_key_bytes(&vec![b'Z'; size]),
            Err(LegacyAesError::InvalidKeySize)
        ));
        fs::write(&key_path, vec![b'Z'; size]).unwrap();
        let error = LegacyAesCodec::from_key_file(&key_path).unwrap_err();
        assert!(matches!(error, LegacyAesError::InvalidKeySize));
        let diagnostic = format!("{error} {error:?}");
        assert!(!diagnostic.contains("ZZZZZZZZ"));
        assert!(!diagnostic.contains("sensitive-owner-credential-path"));
    }
    fs::remove_file(&key_path).unwrap();
    let error = LegacyAesCodec::from_key_file(&key_path).unwrap_err();
    assert!(matches!(error, LegacyAesError::KeyIo));
    assert!(!format!("{error} {error:?}").contains("sensitive-owner-credential-path"));
}
