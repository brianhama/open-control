use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use thiserror::Error;

const CHUNK_BYTES: usize = 8192;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum CompressionError {
    #[error("compression input exceeds {0} bytes")]
    InputTooLarge(usize),
    #[error("compression output exceeds {0} bytes")]
    OutputTooLarge(usize),
    #[error("invalid raw DEFLATE stream")]
    InvalidStream,
    #[error("truncated raw DEFLATE stream")]
    TruncatedStream,
    #[error("raw DEFLATE stream has {0} trailing bytes")]
    TrailingData(usize),
    #[error("raw DEFLATE encoder failed to finish")]
    EncoderFailed,
}

/// Encode one raw DEFLATE stream, without zlib/gzip headers, checksum or trailer.
/// Both sizes are byte limits. Empty input still requires a stream terminator.
pub fn deflate_raw(
    input: &[u8],
    max_input_bytes: usize,
    max_output_bytes: usize,
) -> Result<Vec<u8>, CompressionError> {
    if input.len() > max_input_bytes {
        return Err(CompressionError::InputTooLarge(max_input_bytes));
    }
    let mut encoder = Compress::new(Compression::default(), false);
    let mut output = Vec::new();
    let mut chunk = [0; CHUNK_BYTES];
    loop {
        let consumed = encoder.total_in() as usize;
        let previous_out = encoder.total_out();
        // A one-byte probe distinguishes an exact limit from a stream that
        // needs more output; that extra byte is never appended to the result.
        let remaining = max_output_bytes - output.len();
        let capacity = remaining.saturating_add(1).min(CHUNK_BYTES);
        let status = encoder
            .compress(
                &input[consumed..],
                &mut chunk[..capacity],
                FlushCompress::Finish,
            )
            .map_err(|_| CompressionError::EncoderFailed)?;
        let produced = (encoder.total_out() - previous_out) as usize;
        if produced > remaining {
            return Err(CompressionError::OutputTooLarge(max_output_bytes));
        }
        output.extend_from_slice(&chunk[..produced]);
        if status == Status::StreamEnd {
            return Ok(output);
        }
        if encoder.total_in() as usize == consumed && produced == 0 {
            return Err(CompressionError::EncoderFailed);
        }
    }
}

/// Decode exactly one complete raw DEFLATE stream with bounded expansion.
///
/// Trailing bytes, concatenated streams, malformed input and missing final
/// blocks are rejected. Zlib/gzip wrappers are not stripped or auto-detected.
pub fn inflate_raw(
    input: &[u8],
    max_input_bytes: usize,
    max_output_bytes: usize,
) -> Result<Vec<u8>, CompressionError> {
    if input.len() > max_input_bytes {
        return Err(CompressionError::InputTooLarge(max_input_bytes));
    }
    let mut decoder = Decompress::new(false);
    let mut output = Vec::new();
    let mut chunk = [0; CHUNK_BYTES];
    loop {
        let consumed = decoder.total_in() as usize;
        let previous_out = decoder.total_out();
        let remaining = max_output_bytes - output.len();
        let capacity = remaining.saturating_add(1).min(CHUNK_BYTES);
        let status = decoder
            .decompress(
                &input[consumed..],
                &mut chunk[..capacity],
                FlushDecompress::None,
            )
            .map_err(|_| CompressionError::InvalidStream)?;
        let produced = (decoder.total_out() - previous_out) as usize;
        if produced > remaining {
            return Err(CompressionError::OutputTooLarge(max_output_bytes));
        }
        output.extend_from_slice(&chunk[..produced]);
        let consumed_now = decoder.total_in() as usize;
        if status == Status::StreamEnd {
            if consumed_now != input.len() {
                return Err(CompressionError::TrailingData(input.len() - consumed_now));
            }
            return Ok(output);
        }
        if consumed_now == consumed && produced == 0 {
            return Err(if consumed_now == input.len() {
                CompressionError::TruncatedStream
            } else {
                CompressionError::InvalidStream
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_hex(value: &str) -> Vec<u8> {
        let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
        assert!(remainder.is_empty());
        pairs
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn vectors() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/fixtures/raw-deflate.json")).unwrap()
    }

    #[test]
    fn decodes_independent_zlib_stored_fixed_and_dynamic_streams() {
        let fixture = vectors();
        for case in fixture["cases"].as_array().unwrap() {
            let compressed = from_hex(case["deflate_hex"].as_str().unwrap());
            let expected = from_hex(case["pattern_hex"].as_str().unwrap())
                .repeat(case["repeats"].as_u64().unwrap() as usize);
            assert_eq!(
                inflate_raw(&compressed, compressed.len(), expected.len()).unwrap(),
                expected,
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn encoder_matches_independent_short_raw_streams_and_exact_bounds() {
        let fixture = vectors();
        // Equality for these short fixtures does not establish general native
        // byte fidelity: the pinned Rust backend may select different blocks.
        for case in fixture["cases"].as_array().unwrap().iter().take(2) {
            let expected = from_hex(case["deflate_hex"].as_str().unwrap());
            let input = from_hex(case["pattern_hex"].as_str().unwrap());
            assert_eq!(
                deflate_raw(&input, input.len(), expected.len()).unwrap(),
                expected
            );
            assert_eq!(
                deflate_raw(&input, input.len(), expected.len() - 1),
                Err(CompressionError::OutputTooLarge(expected.len() - 1))
            );
        }
        assert_eq!(inflate_raw(&[3, 0], 2, 0).unwrap(), Vec::<u8>::new());
        let greeting = from_hex(fixture["cases"][1]["deflate_hex"].as_str().unwrap());
        assert_eq!(
            inflate_raw(&greeting, greeting.len(), 0),
            Err(CompressionError::OutputTooLarge(0))
        );
        assert_eq!(
            deflate_raw(b"a", 0, 10),
            Err(CompressionError::InputTooLarge(0))
        );
        assert_eq!(
            inflate_raw(&[3, 0], 1, 0),
            Err(CompressionError::InputTooLarge(1))
        );
    }

    #[test]
    fn rejects_malformed_truncated_trailing_and_wrapped_streams() {
        // BTYPE=3 is reserved; a stored block with unequal LEN/NLEN is invalid.
        for malformed in [&[7][..], &[1, 1, 0, 0, 0, b'a'][..]] {
            assert_eq!(
                inflate_raw(malformed, 100, 100),
                Err(CompressionError::InvalidStream)
            );
        }
        let fixture = vectors();
        let valid = from_hex(fixture["cases"][1]["deflate_hex"].as_str().unwrap());
        for length in 0..valid.len() {
            assert!(
                inflate_raw(&valid[..length], 100, 100).is_err(),
                "prefix {length}"
            );
        }
        assert_eq!(
            inflate_raw(&[], 0, 0),
            Err(CompressionError::TruncatedStream)
        );
        let mut trailing = valid.clone();
        trailing.push(0);
        assert_eq!(
            inflate_raw(&trailing, 100, 100),
            Err(CompressionError::TrailingData(1))
        );
        assert_eq!(
            inflate_raw(&[3, 0, 3, 0], 100, 0),
            Err(CompressionError::TrailingData(2))
        );
        for key in ["zlib_wrapped_hex", "gzip_wrapped_hex"] {
            assert!(inflate_raw(&from_hex(fixture[key].as_str().unwrap()), 100, 100).is_err());
        }
    }

    #[test]
    fn bounds_expansion_and_handles_more_than_one_output_chunk() {
        let fixture = vectors();
        let stream = from_hex(fixture["cases"][3]["deflate_hex"].as_str().unwrap());
        assert_eq!(
            inflate_raw(&stream, stream.len(), 65535),
            Err(CompressionError::OutputTooLarge(65535))
        );
        let decoded = inflate_raw(&stream, stream.len(), 65536).unwrap();
        assert_eq!(decoded, vec![b'A'; 65536]);
        // Exercise incompressible data and multiple encoder output chunks.
        let mut state = 0x1234_5678u32;
        let input: Vec<u8> = (0..100_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let encoded = deflate_raw(&input, input.len(), input.len() + 1000).unwrap();
        assert!(encoded.len() > CHUNK_BYTES * 2);
        assert_eq!(
            inflate_raw(&encoded, encoded.len(), input.len()).unwrap(),
            input
        );
    }
}
