//! Legacy Control4 AES envelopes with explicit, private owner-provided keys.

use aes::cipher::{KeyIvInit, StreamCipher};
use base64::{
    Engine,
    engine::{GeneralPurpose, GeneralPurposeConfig, general_purpose::STANDARD},
};
use std::{fmt, fs::File, io::Read, path::Path};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
pub enum LegacyAesError {
    #[error("legacy AES credential I/O failed")]
    KeyIo,
    #[error("legacy AES credential must contain exactly 32 binary bytes")]
    InvalidKeySize,
    #[error("legacy AES does not accept empty input")]
    EmptyInput,
    #[error("legacy AES envelope could not be decoded")]
    InvalidEnvelope,
    #[error("legacy AES byte limit exceeded")]
    ByteLimit,
}

/// Holds an AES-256 key; neither formatting nor errors disclose its bytes/path.
pub struct LegacyAesCodec {
    key: Zeroizing<[u8; 32]>,
}

impl fmt::Debug for LegacyAesCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LegacyAesCodec").finish_non_exhaustive()
    }
}

impl LegacyAesCodec {
    pub fn from_key_file(path: impl AsRef<Path>) -> Result<Self, LegacyAesError> {
        let file = File::open(path).map_err(|_| LegacyAesError::KeyIo)?;
        if file.metadata().map_err(|_| LegacyAesError::KeyIo)?.len() != 32 {
            return Err(LegacyAesError::InvalidKeySize);
        }
        let mut key = Zeroizing::new(Vec::with_capacity(33));
        file.take(33)
            .read_to_end(&mut key)
            .map_err(|_| LegacyAesError::KeyIo)?;
        Self::from_key_bytes(&key)
    }

    pub fn from_key_bytes(key: &[u8]) -> Result<Self, LegacyAesError> {
        let mut owned = Zeroizing::new([0; 32]);
        if key.len() != owned.len() {
            return Err(LegacyAesError::InvalidKeySize);
        }
        owned.copy_from_slice(key);
        Ok(Self { key: owned })
    }

    pub fn decrypt(
        &self,
        input: &[u8],
        max_output_bytes: usize,
    ) -> Result<Zeroizing<Vec<u8>>, LegacyAesError> {
        let mut output = decode_envelope(input, max_output_bytes)?;
        self.apply_stream(&mut output)?;
        Ok(output)
    }

    pub fn encrypt(
        &self,
        plaintext: &[u8],
        max_output_bytes: usize,
    ) -> Result<String, LegacyAesError> {
        if plaintext.is_empty() {
            return Err(LegacyAesError::EmptyInput);
        }
        let chars = plaintext
            .len()
            .checked_add(2)
            .and_then(|n| (n / 3).checked_mul(4))
            .ok_or(LegacyAesError::ByteLimit)?;
        let total = chars
            .checked_add(chars.div_ceil(64))
            .ok_or(LegacyAesError::ByteLimit)?;
        if total > max_output_bytes {
            return Err(LegacyAesError::ByteLimit);
        }
        let mut encrypted = Zeroizing::new(plaintext.to_vec());
        self.apply_stream(&mut encrypted)?;
        let encoded = STANDARD.encode(&*encrypted);
        let mut output = String::with_capacity(total);
        for line in encoded.as_bytes().chunks(64) {
            // Base64 uses only ASCII characters.
            output.push_str(std::str::from_utf8(line).expect("Base64 is ASCII"));
            output.push('\n');
        }
        Ok(output)
    }

    fn apply_stream(&self, bytes: &mut [u8]) -> Result<(), LegacyAesError> {

        let mut initial = [0; 16];
        initial[15] = 1;
        let mut cipher = ctr::Ctr128BE::<aes::Aes256>::new((&*self.key).into(), &initial.into());
        cipher
            .try_apply_keystream(bytes)
            .map_err(|_| LegacyAesError::ByteLimit)
    }
}

fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn engine() -> GeneralPurpose {
    GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
    )
}

fn decode_envelope(input: &[u8], max: usize) -> Result<Zeroizing<Vec<u8>>, LegacyAesError> {
    if input.is_empty() || input[0] == 0 {
        return Err(LegacyAesError::EmptyInput);
    }
    if input.len() > max.saturating_mul(2).saturating_add(1024) {
        return Err(LegacyAesError::ByteLimit);
    }
    let input = input.trim_ascii_start();
    let mut output = Zeroizing::new(Vec::new());
    if input.contains(&b'\n') {

        let mut start = 0;
        let mut found = false;
        for line in input.split_inclusive(|b| *b == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            let candidate: Vec<_> = line.iter().copied().filter(|b| !whitespace(*b)).collect();
            // EVP_DecodeUpdate can accept a partial quartet on its first
            // line. Actual scheme1 manifests wrap at 59 characters.
            let valid_partial = !candidate.is_empty()
                && candidate
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'));
            if valid_partial || (!candidate.is_empty() && engine().decode(&candidate).is_ok()) {
                found = true;
                break;
            }
            start += line.len();
        }
        if !found {
            return Err(LegacyAesError::InvalidEnvelope);
        }
        let encoded: Vec<_> = input[start..]
            .iter()
            .copied()
            .filter(|b| !whitespace(*b))
            .collect();
        let padding = if encoded.ends_with(b"==") {
            2
        } else if encoded.ends_with(b"=") {
            1
        } else {
            0
        };
        if (encoded.len() / 4)
            .saturating_mul(3)
            .saturating_sub(padding)
            > max
        {
            return Err(LegacyAesError::ByteLimit);
        }
        output.extend(
            engine()
                .decode(encoded)
                .map_err(|_| LegacyAesError::InvalidEnvelope)?,
        );
    } else {

        for block in input.chunks(1024) {
            let block = &block[..block.len() / 4 * 4];
            let effective = block.trim_ascii();
            if effective.len() % 4 != 0 {
                return Err(LegacyAesError::InvalidEnvelope);
            }
            let padding = if block.ends_with(b"==") {
                2
            } else if block.ends_with(b"=") {
                1
            } else {
                0
            };
            let bytes = (effective.len() / 4 * 3).saturating_sub(padding);
            if output.len().saturating_add(bytes) > max {
                return Err(LegacyAesError::ByteLimit);
            }
            let mut remaining = bytes;
            for quartet in effective.as_chunks::<4>().0 {
                let mut bits = 0u32;
                for byte in quartet {
                    let digit = match byte {
                        b'A'..=b'Z' => byte - b'A',
                        b'a'..=b'z' => byte - b'a' + 26,
                        b'0'..=b'9' => byte - b'0' + 52,
                        b'+' => 62,
                        b'/' => 63,
                        b'=' => 0,
                        _ => return Err(LegacyAesError::InvalidEnvelope),
                    };
                    bits = (bits << 6) | digit as u32;
                }
                let decoded = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
                let take = remaining.min(3);
                output.extend_from_slice(&decoded[..take]);
                remaining -= take;
            }
        }
    }
    if output.is_empty() {
        return Err(LegacyAesError::InvalidEnvelope);
    }
    if output.len() > max {
        return Err(LegacyAesError::ByteLimit);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_base64_decoder_fixtures() {
        let fixtures: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/base64-original.json")).unwrap();
        let cases = fixtures.as_array().unwrap();
        assert_eq!(cases.len(), 49);
        for case in cases {
            let result = decode_envelope(case["input"].as_str().unwrap().as_bytes(), 4096);
            if case["failed"].as_bool().unwrap() {
                assert!(result.is_err(), "case {}", case["index"]);
            } else {
                let output = result.unwrap_or_else(|e| panic!("case {}: {e}", case["index"]));
                let hex: String = output.iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(
                    hex,
                    case["decoded_hex"].as_str().unwrap(),
                    "case {}",
                    case["index"]
                );
            }
        }
    }

    #[test]
    fn synthetic_key_binary_round_trips_and_exact_output_limits() {
        let codec = LegacyAesCodec::from_key_bytes(&[0x5a; 32]).unwrap();
        for size in [
            1usize, 2, 3, 15, 16, 17, 31, 32, 48, 64, 65, 96, 97, 255, 256, 768, 1024, 4096,
        ] {
            let input: Vec<_> = (0..size).map(|i| i as u8).collect();
            let required = size.div_ceil(3) * 4;
            let required = required + required.div_ceil(64);
            let encrypted = codec.encrypt(&input, required).unwrap();
            assert_eq!(encrypted.len(), required);
            assert!(encrypted.ends_with('\n'));
            assert!(encrypted.lines().all(|line| line.len() <= 64));
            assert_eq!(&*codec.decrypt(encrypted.as_bytes(), size).unwrap(), &input);

            let flat: Vec<_> = encrypted.bytes().filter(|b| *b != b'\n').collect();
            let mut wrapped = Vec::new();
            for line in flat.chunks(59) {
                wrapped.extend_from_slice(line);
                wrapped.push(b'\n');
            }
            assert_eq!(&*codec.decrypt(&wrapped, size).unwrap(), &input);
            assert!(matches!(
                codec.encrypt(&input, required - 1),
                Err(LegacyAesError::ByteLimit)
            ));
            assert!(matches!(
                codec.decrypt(encrypted.as_bytes(), size - 1),
                Err(LegacyAesError::ByteLimit)
            ));
        }
        assert!(matches!(
            codec.encrypt(b"", 100),
            Err(LegacyAesError::EmptyInput)
        ));
        assert!(matches!(
            codec.decrypt(b"", 100),
            Err(LegacyAesError::EmptyInput)
        ));
        assert!(matches!(
            codec.decrypt(&vec![b' '; 4000], 10),
            Err(LegacyAesError::ByteLimit)
        ));
        assert!(LegacyAesCodec::from_key_bytes(&[0; 31]).is_err());
        assert!(!format!("{codec:?}").contains("90"));
    }

    #[test]
    #[ignore = "requires private credentials and a metadata-only native synthetic AES oracle run"]
    fn original_encrypt_and_decrypt_bytes_match_private_native_oracle() {
        let credentials = std::path::PathBuf::from(
            std::env::var_os("C4_PRIVATE_CREDENTIALS").expect("set C4_PRIVATE_CREDENTIALS"),
        );
        let oracle = std::path::PathBuf::from(
            std::env::var_os("C4_NATIVE_AES_ORACLE_DIRECTORY")
                .expect("set C4_NATIVE_AES_ORACLE_DIRECTORY"),
        );
        let codec = LegacyAesCodec::from_key_file(credentials.join("legacy-aes.key")).unwrap();
        for size in [1, 2, 3, 15, 16, 17, 31, 32, 48, 64, 65, 96, 97, 255, 256] {
            let input: Vec<_> = (0..size).map(|i| i as u8).collect();
            let native = std::fs::read(oracle.join(format!("encoded-{size}.bin"))).unwrap();
            let modern = codec.encrypt(&input, 4096).unwrap();
            // Avoid assert_eq!'s byte dump if a proprietary-key comparison fails.
            assert!(
                modern.as_bytes() == native,
                "native encoder mismatch at size {size}"
            );
            let decrypted = codec.decrypt(&native, size).unwrap();
            assert!(
                *decrypted == input,
                "native decoder mismatch at size {size}"
            );
        }
    }
}
