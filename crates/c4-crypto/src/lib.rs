#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod legacy_aes;
mod primitives;

pub use legacy_aes::{LegacyAesCodec, LegacyAesError};
pub use primitives::*;
