use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("message exceeds configured limit of {0} bytes")]
    TooLarge(usize),
    #[error("message contains an embedded NUL byte")]
    EmbeddedNul,
    #[error("connection ended in the middle of a message")]
    Truncated,
    #[error("decoder is unusable after a framing error")]
    Poisoned,
}

/// A streaming NUL-delimited TCP decoder. A failed decoder must be discarded.
#[derive(Debug)]
pub struct FrameDecoder {
    pending: Vec<u8>,
    limit: usize,
    poisoned: bool,
}

impl FrameDecoder {
    pub fn new(max_message_bytes: usize) -> Self {
        Self {
            pending: Vec::new(),
            limit: max_message_bytes,
            poisoned: false,
        }
    }

    /// Returns complete frames in arrival order; keeps the incomplete suffix.
    /// The caller should bound read sizes to bound the number of returned frames.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
        if self.poisoned {
            return Err(FrameError::Poisoned);
        }
        let mut frames = Vec::new();
        for &byte in bytes {
            if byte == 0 {
                frames.push(std::mem::take(&mut self.pending));
            } else if self.pending.len() >= self.limit {
                self.poisoned = true;
                self.pending.clear();
                return Err(FrameError::TooLarge(self.limit));
            } else {
                self.pending.push(byte);
            }
        }
        Ok(frames)
    }

    pub fn finish(&self) -> Result<(), FrameError> {
        if self.poisoned {
            Err(FrameError::Poisoned)
        } else if self.pending.is_empty() {
            Ok(())
        } else {
            Err(FrameError::Truncated)
        }
    }
}

pub fn encode_frame(payload: &[u8], max_message_bytes: usize) -> Result<Vec<u8>, FrameError> {
    if payload.len() > max_message_bytes {
        return Err(FrameError::TooLarge(max_message_bytes));
    }
    if payload.contains(&0) {
        return Err(FrameError::EmbeddedNul);
    }
    let mut frame = Vec::with_capacity(payload.len() + 1);
    frame.extend_from_slice(payload);
    frame.push(0);
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_two_chunk_boundary_and_bytewise_fragmentation() {
        let wire = b"<c4soap name=\"Ping\"/>\0second\0tail";
        for split in 0..=wire.len() {
            let mut d = FrameDecoder::new(100);
            let mut got = d.push(&wire[..split]).unwrap();
            got.extend(d.push(&wire[split..]).unwrap());
            assert_eq!(
                got,
                vec![b"<c4soap name=\"Ping\"/>".to_vec(), b"second".to_vec()]
            );
            assert_eq!(d.finish(), Err(FrameError::Truncated));
            assert_eq!(d.push(b"\0").unwrap(), vec![b"tail".to_vec()]);
            assert_eq!(d.finish(), Ok(()));
        }
        let mut d = FrameDecoder::new(100);
        let got: Vec<_> = wire.iter().flat_map(|b| d.push(&[*b]).unwrap()).collect();
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn precise_limit_empty_frames_and_failure_are_explicit() {
        let mut d = FrameDecoder::new(3);
        assert_eq!(d.push(b"abc\0\0").unwrap(), vec![b"abc".to_vec(), vec![]]);
        assert_eq!(d.push(b"abcd"), Err(FrameError::TooLarge(3)));
        assert_eq!(d.push(b"\0"), Err(FrameError::Poisoned));
        assert_eq!(encode_frame(b"a\0b", 3), Err(FrameError::EmbeddedNul));
        assert_eq!(encode_frame(b"abcd", 3), Err(FrameError::TooLarge(3)));
    }
}
