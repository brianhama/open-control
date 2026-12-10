//! Bounded gzip transport codec.
//!
//! This wrapper is distinct from the raw-DEFLATE utility. Responses contain a standard gzip header, CRC32 and uncompressed-size trailer.
//! The Linux header metadata is reproduced; block-for-block compression parity
//! across zlib versions is not implied. Strict single-member decoding is local
//! resource/framing policy.

use flate2::{Compression, GzBuilder, bufread::GzDecoder};
use std::io::{self, Read, Write};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GzipError {
    #[error("gzip input exceeds {0} bytes")]
    InputTooLarge(usize),
    #[error("gzip output exceeds {0} bytes")]
    OutputTooLarge(usize),
    #[error("invalid or truncated gzip stream")]
    InvalidStream,
    #[error("gzip stream has {0} trailing bytes")]
    TrailingData(usize),
    #[error("gzip encoding failed")]
    EncoderFailed,
}

struct LimitedWriter {
    output: Vec<u8>,
    limit: usize,
}

impl Write for LimitedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.output.len()) {
            return Err(io::Error::other("gzip output limit exceeded"));
        }
        self.output.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Encode one gzip member with deterministic Linux header fields.
pub fn encode(input: &[u8], max_input: usize, max_output: usize) -> Result<Vec<u8>, GzipError> {
    if input.len() > max_input {
        return Err(GzipError::InputTooLarge(max_input));
    }
    let mut encoder = GzBuilder::new().mtime(0).operating_system(3).write(
        LimitedWriter {
            output: Vec::new(),
            limit: max_output,
        },
        Compression::default(),
    );
    encoder
        .write_all(input)
        .map_err(|_| GzipError::OutputTooLarge(max_output))?;
    encoder
        .finish()
        .map(|writer| writer.output)
        .map_err(|_| GzipError::OutputTooLarge(max_output))
}

/// Decode one member, validate CRC/size and reject trailing bytes or members.
pub fn decode(input: &[u8], max_input: usize, max_output: usize) -> Result<Vec<u8>, GzipError> {
    if input.len() > max_input {
        return Err(GzipError::InputTooLarge(max_input));
    }
    let mut decoder = GzDecoder::new(input);
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let remaining = max_output.saturating_sub(output.len());
        let capacity = remaining.saturating_add(1).min(chunk.len());
        let count = decoder
            .read(&mut chunk[..capacity])
            .map_err(|_| GzipError::InvalidStream)?;
        if count == 0 {
            break;
        }
        if count > remaining {
            return Err(GzipError::OutputTooLarge(max_output));
        }
        output.extend_from_slice(&chunk[..count]);
    }
    if !decoder.get_ref().is_empty() {
        return Err(GzipError::TrailingData(decoder.get_ref().len()));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_original_director_gzip_members() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-negotiation.json"
        ))
        .unwrap();
        let mut checked = 0;
        for case in report["cases"].as_array().unwrap() {
            let Some(hex) = case["body_hex"].as_str() else {
                continue;
            };
            let wire = crate::transport_response::tests::unhex(hex);
            let expected = case["inflated"].as_str().unwrap().as_bytes();
            assert_eq!(decode(&wire, wire.len(), expected.len()).unwrap(), expected);
            let encoded = encode(expected, expected.len(), expected.len() + 100).unwrap();
            assert_eq!(&encoded[..10], &wire[..10]);
            assert_eq!(
                decode(&encoded, encoded.len(), expected.len()).unwrap(),
                expected
            );
            checked += 1;
        }
        assert!(checked >= 10);
    }

    #[test]
    fn rejects_corruption_truncation_expansion_and_extra_members() {
        let data = vec![b'a'; 65536];
        let encoded = encode(&data, data.len(), 1024).unwrap();
        assert_eq!(
            decode(&encoded, encoded.len(), data.len() - 1),
            Err(GzipError::OutputTooLarge(data.len() - 1))
        );
        assert_eq!(
            encode(&data, data.len() - 1, 1024),
            Err(GzipError::InputTooLarge(data.len() - 1))
        );
        assert_eq!(
            encode(&data, data.len(), 10),
            Err(GzipError::OutputTooLarge(10))
        );
        for length in 0..encoded.len() {
            assert_eq!(
                decode(&encoded[..length], encoded.len(), data.len()),
                Err(GzipError::InvalidStream)
            );
        }
        let mut corrupt = encoded.clone();
        let index = corrupt.len() - 8;
        corrupt[index] ^= 1;
        assert_eq!(
            decode(&corrupt, corrupt.len(), data.len()),
            Err(GzipError::InvalidStream)
        );
        let doubled = [encoded.clone(), encoded.clone()].concat();
        assert_eq!(
            decode(&doubled, doubled.len(), data.len()),
            Err(GzipError::TrailingData(encoded.len()))
        );
        let empty = encode(b"", 0, 64).unwrap();
        assert_eq!(decode(&empty, empty.len(), 0).unwrap(), b"");
    }
}
