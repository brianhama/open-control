use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const DEFAULT_MAX_FRAME_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: u32,
    pub mib: String,
    #[serde(default)]
    pub data: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Response,
    Trap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub kind: MessageKind,
    pub id: u32,
    pub mib: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProtocolError {
    #[error("MIB frame exceeds configured limit of {0} bytes")]
    TooLarge(usize),
    #[error("MIB framing requires CRLF; bare CR/LF is invalid")]
    InvalidLineEnding,
    #[error("MIB fields cannot contain NUL, CR, or LF")]
    EmbeddedControl,
    #[error("MIB frame is not UTF-8")]
    InvalidUtf8,
    #[error("unsupported MIB header; expected version 0, a letter type, and a hexadecimal ID")]
    InvalidHeader,
    #[error("invalid or overflowing hexadecimal MIB ID")]
    InvalidId,
    #[error("MIB name must be a nonempty ASCII token of at least four bytes")]
    InvalidMib,
    #[error("connection ended during an MIB frame")]
    Truncated,
    #[error("MIB decoder must be discarded after a framing error")]
    Poisoned,
}

fn field(text: &str) -> Result<(), ProtocolError> {
    if text.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
        Err(ProtocolError::EmbeddedControl)
    } else {
        Ok(())
    }
}

pub(crate) fn validate_mib(mib: &str) -> Result<(), ProtocolError> {
    if mib.len() < 4 || !mib.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ProtocolError::InvalidMib);
    }
    Ok(())
}

impl Request {
    pub fn validate(&self, max_frame_bytes: usize) -> Result<(), ProtocolError> {
        validate_mib(&self.mib)?;
        field(&self.data)?;
        // Bound structured requests too, without assuming a particular wire type.
        let bytes = 2usize
            .saturating_add(format!("{:x}", self.id).len())
            .saturating_add(1)
            .saturating_add(self.mib.len())
            .saturating_add(1)
            .saturating_add(self.data.len());
        if bytes > max_frame_bytes {
            return Err(ProtocolError::TooLarge(max_frame_bytes));
        }
        Ok(())
    }
}

/// Parse the raw version-0 subset used by c4server, excluding the CRLF delimiter.
/// The native packet type is an opaque letter: c4server's selected handler does
/// not consult it. CTL/MAC wrappers and native malformed-input permissiveness
/// are deliberately unsupported. IDs are hexadecimal, with optional 0x prefix.
pub fn parse_request(payload: &[u8], max_frame_bytes: usize) -> Result<Request, ProtocolError> {
    if payload.len() > max_frame_bytes {
        return Err(ProtocolError::TooLarge(max_frame_bytes));
    }
    let text = std::str::from_utf8(payload).map_err(|_| ProtocolError::InvalidUtf8)?;
    field(text)?;
    let (header, tail) = text.split_once(' ').ok_or(ProtocolError::InvalidHeader)?;
    let bytes = header.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'0' || !bytes[1].is_ascii_alphabetic() {
        return Err(ProtocolError::InvalidHeader);
    }
    let id_text = &header[2..];
    let digits = id_text
        .strip_prefix("0x")
        .or_else(|| id_text.strip_prefix("0X"))
        .unwrap_or(id_text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProtocolError::InvalidId);
    }
    let id = u32::from_str_radix(digits, 16).map_err(|_| ProtocolError::InvalidId)?;
    let tail = tail.trim_start_matches(' ');
    let (mib, data) = tail.split_once(' ').unwrap_or((tail, ""));
    validate_mib(mib)?;
    // Native splitting discards all ASCII separator spaces before data.
    Ok(Request {
        id,
        mib: mib.into(),
        data: data.trim_start_matches(' ').into(),
    })
}

impl Message {
    /// Native itoax(uint32) emits four lower-case digits from the low 16 bits.
    pub fn encode(&self, max_frame_bytes: usize) -> Result<Vec<u8>, ProtocolError> {
        validate_mib(&self.mib)?;
        field(&self.data)?;
        let kind = match self.kind {
            MessageKind::Response => 'r',
            MessageKind::Trap => 't',
        };
        let size = 2usize
            .saturating_add(4)
            .saturating_add(1)
            .saturating_add(self.mib.len())
            .saturating_add(1)
            .saturating_add(self.data.len());
        if size > max_frame_bytes {
            return Err(ProtocolError::TooLarge(max_frame_bytes));
        }
        Ok(format!(
            "0{kind}{:04x} {} {}\r\n",
            self.id & 0xffff,
            self.mib,
            self.data
        )
        .into_bytes())
    }
}

/// Streaming CRLF framing with a strict payload bound. Any error poisons the
/// decoder and discards that push's frames; close the connection on error.
#[derive(Debug)]
pub struct FrameDecoder {
    pending: Vec<u8>,
    max: usize,
    saw_cr: bool,
    poisoned: bool,
}

impl FrameDecoder {
    pub fn new(max_frame_bytes: usize) -> Self {
        Self {
            pending: Vec::new(),
            max: max_frame_bytes,
            saw_cr: false,
            poisoned: false,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, ProtocolError> {
        if self.poisoned {
            return Err(ProtocolError::Poisoned);
        }
        let mut result = Vec::new();
        for &byte in bytes {
            let failure = if self.saw_cr {
                if byte == b'\n' {
                    self.saw_cr = false;
                    result.push(std::mem::take(&mut self.pending));
                    None
                } else {
                    Some(ProtocolError::InvalidLineEnding)
                }
            } else {
                match byte {
                    0 => Some(ProtocolError::EmbeddedControl),
                    b'\n' => Some(ProtocolError::InvalidLineEnding),
                    b'\r' => {
                        self.saw_cr = true;
                        None
                    }
                    _ if self.pending.len() == self.max => Some(ProtocolError::TooLarge(self.max)),
                    _ => {
                        self.pending.push(byte);
                        None
                    }
                }
            };
            if let Some(error) = failure {
                self.pending.clear();
                self.poisoned = true;
                return Err(error);
            }
        }
        Ok(result)
    }

    pub fn finish(&self) -> Result<(), ProtocolError> {
        if self.poisoned {
            Err(ProtocolError::Poisoned)
        } else if self.saw_cr || !self.pending.is_empty() {
            Err(ProtocolError::Truncated)
        } else {
            Ok(())
        }
    }
}
