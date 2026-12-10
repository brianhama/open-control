//! Native response framing: NUL-delimited envelope plus an optional sized gzip body.
//!
//! Negotiation is per request through the `compression` metadata. Only the
//! case-insensitive `gzip` value compresses, and only when the complete
//! ordinary response exceeds the configured threshold. The binary body has no
//! NUL terminator. Input requests remain ordinary NUL-delimited messages.

use crate::{
    MessageError,
    commands::{Format, Request},
    gzip::{self, GzipError},
    response::{Element, Node, Response},
    transport::{FrameError, encode_frame},
};
use thiserror::Error;

pub const NATIVE_COMPRESSION_THRESHOLD: usize = 51_200;

#[derive(Debug, Error)]
pub enum ResponseFrameError {
    #[error(transparent)]
    Message(#[from] MessageError),
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error(transparent)]
    Gzip(#[from] GzipError),
    #[error("invalid compressed response header")]
    InvalidHeader,
    #[error("unsupported response compression")]
    UnsupportedCompression,
}

/// Serialize a response and its native transport envelope within explicit bounds.
pub fn encode_response(
    request: &Request,
    response: &Response,
    threshold: usize,
    limit: usize,
) -> Result<Vec<u8>, ResponseFrameError> {
    let payload = request.encode(response, limit)?;
    let algorithm = request.message.metadata("compression").unwrap_or("");
    if !algorithm.eq_ignore_ascii_case("gzip") || payload.len() <= threshold {
        return Ok(encode_frame(payload.as_bytes(), limit)?);
    }
    let body = gzip::encode(payload.as_bytes(), limit, limit)?;
    let header = match request.format {
        Format::Xml => {
            let mut header = Response::element(Element::text("size", body.len() as u64))
                .to_xml(Some(&request.message), limit)?;
            // Accepted algorithms contain only ASCII letters. Name and seq are
            // escaped by the ordinary serializer before this attribute is added.
            let index = header.find('>').ok_or(ResponseFrameError::InvalidHeader)?;
            let attribute = format!(" compression=\"{algorithm}\"");
            if attribute.len() > limit.saturating_sub(header.len()) {
                return Err(MessageError::TooLarge(limit).into());
            }
            header.insert_str(index, &attribute);
            header
        }
        Format::Json => Response {
            body: vec![
                Node::named_text("compression", algorithm),
                Node::named_text("size", body.len() as u64),
            ],
        }
        .to_json(Some(&request.message), limit)?,
    };
    let mut frame = encode_frame(header.as_bytes(), limit)?;
    frame.extend(body);
    Ok(frame)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseFrame {
    pub header: Vec<u8>,
    pub gzip_body: Option<Vec<u8>>,
}

impl ResponseFrame {
    pub fn payload(&self, limit: usize) -> Result<Vec<u8>, ResponseFrameError> {
        match &self.gzip_body {
            Some(bytes) => Ok(gzip::decode(bytes, limit, limit)?),
            None if self.header.len() <= limit => Ok(self.header.clone()),
            None => Err(FrameError::TooLarge(limit).into()),
        }
    }
}

/// Streaming response decoder. Once malformed framing is observed, discard it.
#[derive(Debug)]
pub struct ResponseDecoder {
    pending: Vec<u8>,
    binary: Option<(Vec<u8>, usize)>,
    limit: usize,
    poisoned: bool,
}

impl ResponseDecoder {
    pub fn new(limit: usize) -> Self {
        Self {
            pending: Vec::new(),
            binary: None,
            limit,
            poisoned: false,
        }
    }

    pub fn push(&mut self, input: &[u8]) -> Result<Vec<ResponseFrame>, ResponseFrameError> {
        if self.poisoned {
            return Err(FrameError::Poisoned.into());
        }
        let result = self.push_inner(input);
        if result.is_err() {
            self.poisoned = true;
            self.pending.clear();
            self.binary = None;
        }
        result
    }

    fn push_inner(&mut self, input: &[u8]) -> Result<Vec<ResponseFrame>, ResponseFrameError> {
        let mut frames = Vec::new();
        for &byte in input {
            if let Some((_, expected)) = &self.binary {
                self.pending.push(byte);
                if self.pending.len() == *expected {
                    let (header, _) = self.binary.take().unwrap();
                    frames.push(ResponseFrame {
                        header,
                        gzip_body: Some(std::mem::take(&mut self.pending)),
                    });
                }
            } else if byte == 0 {
                let header = std::mem::take(&mut self.pending);
                match body_length(&header)? {
                    Some(size) if size > self.limit => {
                        return Err(FrameError::TooLarge(self.limit).into());
                    }
                    Some(size) => self.binary = Some((header, size)),
                    None => frames.push(ResponseFrame {
                        header,
                        gzip_body: None,
                    }),
                }
            } else if self.pending.len() >= self.limit {
                return Err(FrameError::TooLarge(self.limit).into());
            } else {
                self.pending.push(byte);
            }
        }
        Ok(frames)
    }

    pub fn finish(&self) -> Result<(), FrameError> {
        if self.poisoned {
            Err(FrameError::Poisoned)
        } else if !self.pending.is_empty() || self.binary.is_some() {
            Err(FrameError::Truncated)
        } else {
            Ok(())
        }
    }
}

fn body_length(bytes: &[u8]) -> Result<Option<usize>, ResponseFrameError> {
    let first = bytes.iter().find(|b| !b.is_ascii_whitespace());
    let (algorithm, size) = if matches!(first, Some(b'{')) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return Ok(None);
        };
        let Some(root) = value.get("c4soap") else {
            return Ok(None);
        };
        let Some(algorithm) = root.get("compression") else {
            return Ok(None);
        };
        let algorithm = algorithm
            .as_str()
            .ok_or(ResponseFrameError::InvalidHeader)?
            .to_owned();
        let size = root
            .get("size")
            .and_then(serde_json::Value::as_u64)
            .and_then(|size| usize::try_from(size).ok())
            .ok_or(ResponseFrameError::InvalidHeader)?;
        (algorithm, size)
    } else {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(None);
        };
        let Ok(doc) = roxmltree::Document::parse(text) else {
            return Ok(None);
        };
        let root = doc.root_element();
        let Some(algorithm) = root.attribute("compression") else {
            return Ok(None);
        };
        if root.tag_name().name() != "c4soap" || root.tag_name().namespace().is_some() {
            return Err(ResponseFrameError::InvalidHeader);
        }
        let mut elements = root.children().filter(|node| node.is_element());
        let element = elements.next().ok_or(ResponseFrameError::InvalidHeader)?;
        if element.tag_name().name() != "size" || elements.next().is_some() {
            return Err(ResponseFrameError::InvalidHeader);
        }
        let size = element
            .text()
            .filter(|text| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse().ok())
            .ok_or(ResponseFrameError::InvalidHeader)?;
        (algorithm.to_owned(), size)
    };
    if !algorithm.eq_ignore_ascii_case("gzip") {
        return Err(ResponseFrameError::UnsupportedCompression);
    }
    if size == 0 {
        return Err(ResponseFrameError::InvalidHeader);
    }
    Ok(Some(size))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn original_binary_frames_decode_at_every_fragment_boundary() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-negotiation.json"
        ))
        .unwrap();
        let mut stream = Vec::new();
        let mut expected = Vec::new();
        for case in report["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| !case["id"].as_str().unwrap().starts_with("threshold"))
        {
            stream.extend(case["header"].as_str().unwrap().as_bytes());
            stream.push(0);
            stream.extend(unhex(case["body_hex"].as_str().unwrap_or("")));
            expected.push(
                case["inflated"]
                    .as_str()
                    .unwrap_or(case["header"].as_str().unwrap())
                    .as_bytes()
                    .to_vec(),
            );
        }
        for chunk_size in [1, 2, 3, 7, 17, 64, 8192] {
            let mut decoder = ResponseDecoder::new(1 << 20);
            let frames: Vec<_> = stream
                .chunks(chunk_size)
                .flat_map(|chunk| decoder.push(chunk).unwrap())
                .collect();
            assert_eq!(decoder.finish(), Ok(()));
            let payloads: Vec<_> = frames
                .iter()
                .map(|frame| frame.payload(1 << 20).unwrap())
                .collect();
            assert_eq!(payloads, expected);
        }
    }

    #[test]
    fn threshold_case_and_per_request_state_follow_native_negotiation() {
        for format in [Format::Xml, Format::Json] {
            for algorithm in ["gzip", "GZIP", "none", "", "other"] {
                let mut message = crate::Message::new("Ping");
                message.metadata.insert("seq".into(), "seq&\"<>é".into());
                message
                    .metadata
                    .insert("compression".into(), algorithm.into());
                let request = Request { message, format };
                let response = Response::text("Ping");
                let ordinary = request.encode(&response, 4096).unwrap();
                for threshold in [0, ordinary.len() - 1, ordinary.len(), ordinary.len() + 1] {
                    let encoded = encode_response(&request, &response, threshold, 4096).unwrap();
                    let mut decoder = ResponseDecoder::new(4096);
                    let frames = decoder.push(&encoded).unwrap();
                    assert_eq!(frames.len(), 1);
                    assert_eq!(frames[0].payload(4096).unwrap(), ordinary.as_bytes());
                    assert_eq!(
                        frames[0].gzip_body.is_some(),
                        algorithm.eq_ignore_ascii_case("gzip") && ordinary.len() > threshold
                    );
                }
            }
        }
    }

    #[test]
    fn limits_malformed_headers_and_incomplete_binary_poison_decoder() {
        let mut decoder = ResponseDecoder::new(100);
        assert!(matches!(
            decoder.push(b"<c4soap compression=\"gzip\"><size>101</size></c4soap>\0"),
            Err(ResponseFrameError::Frame(FrameError::TooLarge(100)))
        ));
        assert!(matches!(
            decoder.push(b"\0"),
            Err(ResponseFrameError::Frame(FrameError::Poisoned))
        ));
        for header in [
            "<c4soap compression=\"gzip\"><size>0</size></c4soap>",
            "<c4soap compression=\"gzip\"><size>-1</size></c4soap>",
            "<c4soap compression=\"gzip\"><size>1</size><size>1</size></c4soap>",
            "{\"c4soap\":{\"compression\":\"gzip\",\"size\":-1}}",
            "{\"c4soap\":{\"compression\":\"gzip\",\"size\":\"1\"}}",
        ] {
            let mut decoder = ResponseDecoder::new(100);
            assert!(matches!(
                decoder.push(&[header.as_bytes(), &[0]].concat()),
                Err(ResponseFrameError::InvalidHeader)
            ));
        }
        let mut decoder = ResponseDecoder::new(100);
        assert!(
            decoder
                .push(b"<c4soap compression=\"gzip\"><size>10</size></c4soap>\0a\0b")
                .unwrap()
                .is_empty()
        );
        assert_eq!(decoder.finish(), Err(FrameError::Truncated));
        let mut decoder = ResponseDecoder::new(3);
        assert!(matches!(
            decoder.push(b"abcd"),
            Err(ResponseFrameError::Frame(FrameError::TooLarge(3)))
        ));
    }
}
