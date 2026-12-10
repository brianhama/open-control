//! The documented pre-4.0 DriverWorks crypto signatures with an explicit
//! supported algorithm subset. Native discovery lists and error text are not
//! inferred from the host's OpenSSL build. Defaults, strict options and resource
//! bounds are local policy; buffers containing keys/passwords are zeroized.
use base64::{Engine, engine::general_purpose::STANDARD};
use c4_crypto::{
    CryptoEncoding, CryptoLimits, DigestAlgorithm, compute_hash, compute_hmac, derive_key,
};
use mlua::{Lua, MultiValue, Table, Value};
use openssl::symm::{Cipher, Crypter, Mode};
use zeroize::Zeroizing;

const DIGESTS: &[(&str, DigestAlgorithm)] = &[
    ("MD5", DigestAlgorithm::Md5),
    ("SHA1", DigestAlgorithm::Sha1),
    ("SHA224", DigestAlgorithm::Sha224),
    ("SHA256", DigestAlgorithm::Sha256),
    ("SHA384", DigestAlgorithm::Sha384),
    ("SHA512", DigestAlgorithm::Sha512),
];

fn ciphers() -> [(&'static str, Cipher); 6] {
    [
        ("AES-128-CBC", Cipher::aes_128_cbc()),
        ("AES-192-CBC", Cipher::aes_192_cbc()),
        ("AES-256-CBC", Cipher::aes_256_cbc()),
        ("AES-128-CTR", Cipher::aes_128_ctr()),
        ("AES-192-CTR", Cipher::aes_192_ctr()),
        ("AES-256-CTR", Cipher::aes_256_ctr()),
    ]
}

#[derive(Clone, Copy)]
enum Operation {
    Hash,
    Hmac,
    Pbkdf2,
    Encrypt,
    Decrypt,
}

impl Operation {
    fn count(self) -> usize {
        match self {
            Self::Hash => 2,
            Self::Hmac => 3,
            Self::Pbkdf2 => 5,
            Self::Encrypt | Self::Decrypt => 4,
        }
    }
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Hash => &["return_encoding", "data_encoding"],
            Self::Hmac => &["return_encoding", "key_encoding", "data_encoding"],
            Self::Pbkdf2 => &["return_encoding", "salt_encoding"],
            Self::Encrypt | Self::Decrypt => &[
                "return_encoding",
                "key_encoding",
                "iv_encoding",
                "data_encoding",
                "padding",
            ],
        }
    }
}

fn bytes(value: &Value, max: usize) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let Value::String(value) = value else {
        return Err("crypto requires string arguments");
    };
    if value.as_bytes().len() > max {
        return Err("crypto byte limit exceeded");
    }
    Ok(Zeroizing::new(value.as_bytes().to_vec()))
}

fn text(value: &Value) -> Result<String, &'static str> {
    let Value::String(value) = value else {
        return Err("crypto algorithm must be a string");
    };
    if value.as_bytes().len() > 64 {
        return Err("unsupported crypto algorithm");
    }
    value
        .to_str()
        .map(|v| v.to_string())
        .map_err(|_| "invalid crypto algorithm")
}

fn encoding(options: Option<&Table>, key: &str) -> Result<CryptoEncoding, &'static str> {
    let value = options
        .map(|options| options.raw_get::<Value>(key))
        .transpose()
        .map_err(|_| "invalid crypto options")?
        .unwrap_or(Value::Nil);
    match value {
        Value::Nil => Ok(CryptoEncoding::Raw),
        Value::String(value) => match value.as_bytes().as_ref() {
            b"NONE" => Ok(CryptoEncoding::Raw),
            b"HEX" => Ok(CryptoEncoding::Hex),
            b"BASE64" => Ok(CryptoEncoding::Base64),
            _ => Err("unsupported crypto encoding"),
        },
        _ => Err("crypto encoding must be a string"),
    }
}

fn decode(
    value: &Value,
    options: Option<&Table>,
    key: &str,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let encoded = bytes(value, max)?;
    match encoding(options, key)? {
        CryptoEncoding::Raw => Ok(encoded),
        CryptoEncoding::Base64 => STANDARD
            .decode(&*encoded)
            .map(Zeroizing::new)
            .map_err(|_| "invalid BASE64 crypto input"),
        CryptoEncoding::Hex => {
            if encoded.len() % 2 != 0 {
                return Err("invalid HEX crypto input");
            }
            let mut output = Zeroizing::new(Vec::with_capacity(encoded.len() / 2));
            for pair in encoded.as_chunks::<2>().0 {
                let high = (pair[0] as char)
                    .to_digit(16)
                    .ok_or("invalid HEX crypto input")?;
                let low = (pair[1] as char)
                    .to_digit(16)
                    .ok_or("invalid HEX crypto input")?;
                output.push(((high << 4) | low) as u8);
            }
            Ok(output)
        }
    }
}

fn encoded_length(length: usize, encoding: CryptoEncoding) -> Option<usize> {
    match encoding {
        CryptoEncoding::Raw => Some(length),
        CryptoEncoding::Hex => length.checked_mul(2),
        CryptoEncoding::Base64 => length.checked_add(2).and_then(|v| (v / 3).checked_mul(4)),
    }
}

fn encode(
    bytes: &[u8],
    encoding: CryptoEncoding,
    max: usize,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    if encoded_length(bytes.len(), encoding).is_none_or(|v| v > max) {
        return Err("crypto byte limit exceeded");
    }
    Ok(match encoding {
        CryptoEncoding::Raw => Zeroizing::new(bytes.to_vec()),
        CryptoEncoding::Base64 => Zeroizing::new(STANDARD.encode(bytes).into_bytes()),
        CryptoEncoding::Hex => {
            const DIGITS: &[u8; 16] = b"0123456789abcdef";
            let mut result = Vec::with_capacity(bytes.len() * 2);
            for byte in bytes {
                result.push(DIGITS[(byte >> 4) as usize]);
                result.push(DIGITS[(byte & 15) as usize]);
            }
            Zeroizing::new(result)
        }
    })
}

fn positive_integer(value: &Value) -> Result<u32, &'static str> {
    let value = match value {
        Value::Integer(v) if *v > 0 => u32::try_from(*v).ok(),
        Value::Number(v)
            if v.is_finite() && *v > 0.0 && v.fract() == 0.0 && *v <= u32::MAX as f64 =>
        {
            Some(*v as u32)
        }
        _ => None,
    };
    value.ok_or("crypto requires a positive bounded integer")
}

fn run(operation: Operation, args: MultiValue, max: usize) -> Result<Zeroizing<Vec<u8>>, String> {
    let args = args.into_vec();
    let count = operation.count();
    if !(args.len() == count + 1 || args.len() == count + 2)
        || !matches!(args.first(), Some(Value::Table(_)))
    {
        return Err("invalid crypto arguments".into());
    }
    let options = match args.get(count + 1) {
        None | Some(Value::Nil) => None,
        Some(Value::Table(table)) => Some(table),
        _ => return Err("crypto options must be a table".into()),
    };
    if let Some(options) = options {
        let mut length = 0;
        for pair in options.clone().pairs::<Value, Value>() {
            length += 1;
            let (key, value) = pair.map_err(|_| "invalid crypto options")?;
            let Value::String(key) = key else {
                return Err("unsupported crypto option".into());
            };
            if length > 8
                || !operation
                    .options()
                    .iter()
                    .any(|allowed| key.as_bytes().as_ref() == allowed.as_bytes())
            {
                return Err("unsupported crypto option".into());
            }
            if key.as_bytes().as_ref() == b"padding" {
                if !matches!(value, Value::Nil | Value::Boolean(_)) {
                    return Err("crypto padding must be boolean".into());
                }
            } else {
                let name = key.to_str().map_err(|_| "unsupported crypto option")?;
                encoding(Some(options), &name)?;
            }
        }
    }
    let output_encoding = encoding(options, "return_encoding")?;
    let algorithm = text(&args[1])?;
    let limits = CryptoLimits {
        max_input_bytes: max,
        max_output_bytes: max,
        max_kdf_work: 1_000_000,
    };
    match operation {
        Operation::Hash => {
            let algorithm = DigestAlgorithm::from_name(&algorithm).map_err(|e| e.to_string())?;
            let data = decode(&args[2], options, "data_encoding", max)?;
            compute_hash(algorithm, &data, output_encoding, limits).map_err(|e| e.to_string())
        }
        Operation::Hmac => {
            let algorithm = DigestAlgorithm::from_name(&algorithm).map_err(|e| e.to_string())?;
            let key = decode(&args[2], options, "key_encoding", max)?;
            let data = decode(&args[3], options, "data_encoding", max)?;
            compute_hmac(algorithm, &data, &key, output_encoding, limits).map_err(|e| e.to_string())
        }
        Operation::Pbkdf2 => {
            let algorithm = DigestAlgorithm::from_name(&algorithm).map_err(|e| e.to_string())?;
            let password = bytes(&args[2], max)?;
            let salt = decode(&args[3], options, "salt_encoding", max)?;
            derive_key(
                algorithm,
                &password,
                &salt,
                positive_integer(&args[4])?,
                positive_integer(&args[5])? as usize,
                output_encoding,
                limits,
            )
            .map_err(|e| e.to_string())
        }
        Operation::Encrypt | Operation::Decrypt => {
            let cipher = ciphers()
                .into_iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&algorithm))
                .map(|(_, cipher)| cipher)
                .ok_or("unsupported crypto cipher")?;
            let mut key = decode(&args[2], options, "key_encoding", max)?;
            let mut iv = if matches!(args[3], Value::Nil) {
                Zeroizing::new(Vec::new())
            } else {
                decode(&args[3], options, "iv_encoding", max)?
            };
            let data = decode(&args[4], options, "data_encoding", max)?;
            if key.len() > cipher.key_len() || iv.len() > cipher.iv_len().unwrap_or(0) {
                return Err("crypto key or IV exceeds cipher length".into());
            }
            if key
                .len()
                .saturating_add(iv.len())
                .saturating_add(data.len())
                > max
            {
                return Err("crypto byte limit exceeded".into());
            }
            key.resize(cipher.key_len(), 0);
            iv.resize(cipher.iv_len().unwrap_or(0), 0);
            let padding = match options
                .map(|o| o.raw_get::<Value>("padding"))
                .transpose()
                .map_err(|_| "invalid crypto options")?
            {
                None | Some(Value::Nil) => true,
                Some(Value::Boolean(value)) => value,
                _ => return Err("crypto padding must be boolean".into()),
            };
            // Bound backend scratch, including the block required by Crypter's
            // documented output-buffer contract, before any cipher execution.
            let scratch_len = data
                .len()
                .checked_add(cipher.block_size())
                .ok_or("crypto byte limit exceeded")?;
            if scratch_len > max.saturating_add(16) {
                return Err("crypto byte limit exceeded".into());
            }
            let mode = if matches!(operation, Operation::Encrypt) {
                Mode::Encrypt
            } else {
                Mode::Decrypt
            };
            let mut crypter = Crypter::new(cipher, mode, &key, Some(&iv))
                .map_err(|_| "crypto operation failed")?;
            crypter.pad(padding);
            let mut output = Zeroizing::new(vec![0; scratch_len]);
            let written = crypter
                .update(&data, &mut output)
                .map_err(|_| "crypto operation failed")?;
            let written = written
                + crypter
                    .finalize(&mut output[written..])
                    .map_err(|_| "crypto operation failed")?;
            output.truncate(written);
            encode(&output, output_encoding, max).map_err(str::to_owned)
        }
    }
}

pub(crate) fn install(lua: &Lua, c4: &Table, max_bytes: usize) -> mlua::Result<()> {
    c4.set(
        "GetSupportedDigests",
        lua.create_function(|lua, _this: Table| {
            let digests = lua.create_table()?;
            for (name, algorithm) in DIGESTS {
                let value = lua.create_table()?;
                value.raw_set("Size", algorithm.output_bytes())?;
                digests.raw_set(*name, value)?;
            }
            Ok(digests)
        })?,
    )?;
    c4.set(
        "GetSupportedCiphers",
        lua.create_function(|lua, _this: Table| {
            let values = lua.create_table()?;
            for (name, cipher) in ciphers() {
                let value = lua.create_table()?;
                value.raw_set("BlockSize", cipher.block_size())?;
                value.raw_set("KeyLength", cipher.key_len())?;
                value.raw_set("IVLength", cipher.iv_len().unwrap_or(0))?;
                values.raw_set(name, value)?;
            }
            Ok(values)
        })?,
    )?;
    for (name, operation) in [
        ("Hash", Operation::Hash),
        ("HMAC", Operation::Hmac),
        ("PBKDF2", Operation::Pbkdf2),
        ("Encrypt", Operation::Encrypt),
        ("Decrypt", Operation::Decrypt),
    ] {
        c4.set(
            name,
            lua.create_function(move |lua, args: MultiValue| {
                match run(operation, args, max_bytes) {
                    Ok(result) => Ok(MultiValue::from_vec(vec![Value::String(
                        lua.create_string(&*result)?,
                    )])),
                    Err(error) => Ok(MultiValue::from_vec(vec![
                        Value::Nil,
                        Value::String(lua.create_string(error)?),
                    ])),
                }
            })?,
        )?;
    }
    Ok(())
}
