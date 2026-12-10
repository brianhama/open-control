use base64::{Engine, engine::general_purpose::STANDARD};
use openssl::{
    hash::{Hasher, MessageDigest},
    pkey::PKey,
    sign::Signer,
};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestAlgorithm {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl DigestAlgorithm {
    /// Accept conventional names case-insensitively, with an optional SHA dash.
    pub fn from_name(name: &str) -> Result<Self, CryptoError> {
        // Longest supported spelling is seven bytes; bound normalization too.
        if name.len() > 7 {
            return Err(CryptoError::UnsupportedDigest);
        }
        match name.to_ascii_lowercase().as_str() {
            "md5" => Ok(Self::Md5),
            "sha1" | "sha-1" => Ok(Self::Sha1),
            "sha224" | "sha-224" => Ok(Self::Sha224),
            "sha256" | "sha-256" => Ok(Self::Sha256),
            "sha384" | "sha-384" => Ok(Self::Sha384),
            "sha512" | "sha-512" => Ok(Self::Sha512),
            _ => Err(CryptoError::UnsupportedDigest),
        }
    }

    pub fn output_bytes(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha224 => 28,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    fn message_digest(self) -> MessageDigest {
        match self {
            Self::Md5 => MessageDigest::md5(),
            Self::Sha1 => MessageDigest::sha1(),
            Self::Sha224 => MessageDigest::sha224(),
            Self::Sha256 => MessageDigest::sha256(),
            Self::Sha384 => MessageDigest::sha384(),
            Self::Sha512 => MessageDigest::sha512(),
        }
    }
}

/// Native `CryptoEncoding` values. Base64 has padding and no line breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CryptoEncoding {
    Raw = 0,
    Base64 = 1,
    Hex = 2,
}

impl TryFrom<u32> for CryptoEncoding {
    type Error = CryptoError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Base64),
            2 => Ok(Self::Hex),
            _ => Err(CryptoError::UnsupportedEncoding),
        }
    }
}

/// Local resource policy; these values are not implemented native constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoLimits {
    /// Aggregate input bytes, including HMAC key bytes and response separators.
    pub max_input_bytes: usize,
    /// Complete encoded output length, or raw length for `Raw`.
    pub max_output_bytes: usize,
    /// Maximum iterations times digest-output blocks for key derivation.
    pub max_kdf_work: u64,
}

impl Default for CryptoLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 32 * 1024 * 1024,
            max_output_bytes: 32 * 1024 * 1024,
            max_kdf_work: 1_000_000,
        }
    }
}

/// Errors never include input data, keys, salts or backend error stacks.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("unsupported digest algorithm")]
    UnsupportedDigest,
    #[error("unsupported crypto encoding")]
    UnsupportedEncoding,
    #[error("HMAC requires a nonempty key")]
    EmptyKey,
    #[error("crypto requires nonempty data")]
    EmptyData,
    #[error("key derivation requires a nonempty salt")]
    EmptySalt,
    #[error("key derivation requires a positive iteration count")]
    InvalidIterations,
    #[error("key derivation requires a positive output length")]
    InvalidOutputLength,
    #[error("crypto byte limit exceeded")]
    ByteLimit,
    #[error("key derivation work limit exceeded")]
    WorkLimit,
    #[error("crypto operation failed")]
    Backend,
}

fn check_input(
    parts: &[&[u8]],
    separators: usize,
    limits: CryptoLimits,
) -> Result<(), CryptoError> {
    let length = parts
        .iter()
        .try_fold(separators, |size, part| size.checked_add(part.len()))
        .ok_or(CryptoError::ByteLimit)?;
    if length > limits.max_input_bytes {
        return Err(CryptoError::ByteLimit);
    }
    Ok(())
}

fn encoded_length(length: usize, encoding: CryptoEncoding) -> Result<usize, CryptoError> {
    match encoding {
        CryptoEncoding::Raw => Some(length),
        CryptoEncoding::Base64 => length.checked_add(2).and_then(|n| (n / 3).checked_mul(4)),
        CryptoEncoding::Hex => length.checked_mul(2),
    }
    .ok_or(CryptoError::ByteLimit)
}

fn check_output(
    length: usize,
    encoding: CryptoEncoding,
    limits: CryptoLimits,
) -> Result<usize, CryptoError> {
    let size = encoded_length(length, encoding)?;
    if size > limits.max_output_bytes || size > isize::MAX as usize {
        return Err(CryptoError::ByteLimit);
    }
    Ok(size)
}

fn encode(bytes: &[u8], encoding: CryptoEncoding) -> Zeroizing<Vec<u8>> {
    match encoding {
        CryptoEncoding::Raw => Zeroizing::new(bytes.to_vec()),
        CryptoEncoding::Base64 => Zeroizing::new(STANDARD.encode(bytes).into_bytes()),
        CryptoEncoding::Hex => {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut output = Zeroizing::new(Vec::with_capacity(bytes.len() * 2));
            for byte in bytes {
                output.push(HEX[(byte >> 4) as usize]);
                output.push(HEX[(byte & 15) as usize]);
            }
            output
        }
    }
}

/// Hash exact bytes with an explicitly selected digest and encoding.
pub fn compute_hash(
    digest: DigestAlgorithm,
    data: &[u8],
    encoding: CryptoEncoding,
    limits: CryptoLimits,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    check_input(&[data], 0, limits)?;
    check_output(digest.output_bytes(), encoding, limits)?;
    let mut hasher = Hasher::new(digest.message_digest()).map_err(|_| CryptoError::Backend)?;
    hasher.update(data).map_err(|_| CryptoError::Backend)?;
    let mut bytes = hasher.finish().map_err(|_| CryptoError::Backend)?;
    let output = encode(bytes.as_ref(), encoding);
    bytes[..].zeroize();
    Ok(output)
}

/// Native argument order is digest, data, key, then encoding. Empty keys fail.
pub fn compute_hmac(
    digest: DigestAlgorithm,
    data: &[u8],
    key: &[u8],
    encoding: CryptoEncoding,
    limits: CryptoLimits,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if key.is_empty() {
        return Err(CryptoError::EmptyKey);
    }
    if data.is_empty() {
        return Err(CryptoError::EmptyData);
    }
    check_input(&[data, key], 0, limits)?;
    check_output(digest.output_bytes(), encoding, limits)?;
    // PKey::hmac's binding asserts this signed C-ABI length bound.
    if key.len() > i32::MAX as usize {
        return Err(CryptoError::ByteLimit);
    }
    let key = PKey::hmac(key).map_err(|_| CryptoError::Backend)?;
    let mut signer =
        Signer::new(digest.message_digest(), &key).map_err(|_| CryptoError::Backend)?;
    signer.update(data).map_err(|_| CryptoError::Backend)?;
    let bytes = Zeroizing::new(signer.sign_to_vec().map_err(|_| CryptoError::Backend)?);
    Ok(encode(&bytes, encoding))
}

/// Native `deriveKey`: PBKDF2-HMAC over exact password/data and salt bytes.
/// `output_bytes` is the raw derived length, before the selected encoding.
/// The work bound counts iterations times ceil(output_bytes / digest size).
pub fn derive_key(
    digest: DigestAlgorithm,
    data: &[u8],
    salt: &[u8],
    iterations: u32,
    output_bytes: usize,
    encoding: CryptoEncoding,
    limits: CryptoLimits,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if data.is_empty() {
        return Err(CryptoError::EmptyData);
    }
    if salt.is_empty() {
        return Err(CryptoError::EmptySalt);
    }
    // OpenSSL's API uses signed 32-bit lengths and counts. Validate before its
    // Rust binding can assert on an out-of-range conversion.
    if iterations == 0 || iterations > i32::MAX as u32 {
        return Err(CryptoError::InvalidIterations);
    }
    if output_bytes == 0 {
        return Err(CryptoError::InvalidOutputLength);
    }
    check_input(&[data, salt], 0, limits)?;
    check_output(output_bytes, encoding, limits)?;
    if data.len() > i32::MAX as usize
        || salt.len() > i32::MAX as usize
        || output_bytes > i32::MAX as usize
    {
        return Err(CryptoError::ByteLimit);
    }
    let blocks = output_bytes.div_ceil(digest.output_bytes()) as u64;
    let work = blocks
        .checked_mul(u64::from(iterations))
        .ok_or(CryptoError::WorkLimit)?;
    if work > limits.max_kdf_work {
        return Err(CryptoError::WorkLimit);
    }
    let mut bytes = Zeroizing::new(vec![0; output_bytes]);
    openssl::pkcs5::pbkdf2_hmac(
        data,
        salt,
        iterations as usize,
        digest.message_digest(),
        &mut bytes,
    )
    .map_err(|_| CryptoError::Backend)?;
    Ok(encode(&bytes, encoding))
}

fn response(
    digest: DigestAlgorithm,
    parts: &[&[u8]],
    limits: CryptoLimits,
) -> Result<String, CryptoError> {
    check_input(parts, parts.len() - 1, limits)?;
    check_output(digest.output_bytes(), CryptoEncoding::Hex, limits)?;
    let mut hasher = Hasher::new(digest.message_digest()).map_err(|_| CryptoError::Backend)?;
    for (index, part) in parts.iter().enumerate() {
        if index != 0 {
            hasher.update(b":").map_err(|_| CryptoError::Backend)?;
        }
        hasher.update(part).map_err(|_| CryptoError::Backend)?;
    }
    let mut bytes = hasher.finish().map_err(|_| CryptoError::Backend)?;
    let mut output = encode(bytes.as_ref(), CryptoEncoding::Hex);
    bytes[..].zeroize();
    Ok(String::from_utf8(std::mem::take(&mut *output)).expect("hexadecimal is ASCII"))
}

/// Hash `first : third : second`, without assigning unverified credential roles.
/// Inputs are length-delimited bytes; embedded NULs and empty fields survive.
pub fn compute_response(
    digest: DigestAlgorithm,
    fields: [&[u8]; 3],
    limits: CryptoLimits,
) -> Result<String, CryptoError> {
    response(digest, &[fields[0], fields[2], fields[1]], limits)
}

/// Hash `first : third : fourth : fifth : sixth : second`.
pub fn compute_response_extended(
    digest: DigestAlgorithm,
    fields: [&[u8]; 6],
    limits: CryptoLimits,
) -> Result<String, CryptoError> {
    response(
        digest,
        &[
            fields[0], fields[2], fields[3], fields[4], fields[5], fields[1],
        ],
        limits,
    )
}

/// Return OS-random bytes. Empty requests are allowed as a local API choice.
pub fn random_bytes(
    length: usize,
    limits: CryptoLimits,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    check_output(length, CryptoEncoding::Raw, limits)?;
    let mut bytes = Zeroizing::new(vec![0; length]);
    getrandom::getrandom(&mut bytes).map_err(|_| CryptoError::Backend)?;
    Ok(bytes)
}
