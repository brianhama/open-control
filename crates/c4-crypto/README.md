# c4-crypto

Cryptographic compatibility utilities for Control4 data. This crate uses maintained OpenSSL and RustCrypto
implementations; it does not embed controller keys or reimplement the
underlying digest, HMAC, PBKDF2 or AES algorithms.

## Supported interfaces

| Rust interface | Behavior |
| --- | --- |
| `compute_hash` | Exact-byte MD5, SHA-1, SHA-224, SHA-256, SHA-384 or SHA-512; empty input is accepted |
| `compute_hmac` | Caller-selected digest; argument order is data then key; empty data and empty key are rejected |
| `derive_key` | PBKDF2-HMAC with selected digest, exact data/password and salt bytes, positive iteration count and raw derived length |
| `compute_response` | Lowercase hex digest of `first : third : second` |
| `compute_response_extended` | Lowercase hex digest of `first : third : fourth : fifth : sixth : second` |
| `random_bytes` | OS-random bytes; zero-length output is an explicit local API choice |
| `LegacyAesCodec` | Private 32-byte key; AES-256-CTR with initial big-endian counter one; legacy Base64 envelope encode/decode |

The response functions accept fixed arrays of byte slices. They preserve empty
fields, embedded NULs and non-UTF-8 bytes, insert literal single-byte colons,
and do not assign unverified username/password/realm roles to the arguments.
Computing a response does not grant Director or two-phase authorization.

`CryptoEncoding` retains native selectors `0 = Raw`, `1 = Base64`, `2 = Hex`.
Base64 is standard, padded, and unwrapped. Hex is lowercase. Raw/encoded results
are `Zeroizing<Vec<u8>>`, so raw bytes never pass through a text conversion.
`TryFrom<u32>` rejects other selectors as a local policy; selected native hash
and HMAC functions instead fall back to raw for unrecognized selectors.
`DigestAlgorithm::from_name` supports only the six listed algorithms, with
case-insensitive conventional names and optional SHA dashes. The native library's
complete digest-name/algorithm surface has not been established. MD5, SHA-1 and
the fixed-counter envelope exist for compatibility with old data.

## Bounds and private material

`CryptoLimits` defaults to 32 MiB aggregate input, 32 MiB complete output, and
1,000,000 PBKDF2 work units. A work unit is one iteration for one digest-sized
output block: `iterations * ceil(raw_output_bytes / digest_bytes)`. HMAC input
counts both data and key; derivation counts data and salt; response input counts
all fields and inserted colons. Output limits include hexadecimal expansion or
Base64 padding. Limits and OpenSSL signed-length constraints are checked before
allocation/backend work. These local policies do not describe total process memory or a wall-clock
deadline.

Legacy AES methods take their own byte limit: encryption bounds the complete
64-column Base64 envelope, including its final LF; decryption bounds plaintext
and rejects input longer than `2 * max_output_bytes + 1024` using saturating
arithmetic. Keys and private work buffers are zeroized. Codec formatting and
errors omit key contents, credential paths and backend error stacks. The
envelope has no authentication and reuses its counter. A successful decode does
not establish ciphertext integrity or the correctness of a supplied key.

`c4-drivers` uses this shared codec for scheme 1 scripts and maps failures to its
existing decryption errors. Its PKCS7/PKCS12 scheme 2 path remains in the driver
layer. The shared crate also exposes the codec for native persistence reads.

```rust
use c4_crypto::{compute_hash, derive_key, CryptoEncoding, CryptoLimits, DigestAlgorithm};

let limits = CryptoLimits::default();
let digest = compute_hash(
    DigestAlgorithm::Sha256, b"example", CryptoEncoding::Hex, limits,
)?;
let key = derive_key(
    DigestAlgorithm::Sha384, b"synthetic password", b"synthetic salt",
    4096, 33, CryptoEncoding::Raw, limits,
)?;
assert_eq!(digest.len(), 64);
assert_eq!(key.len(), 33);
# Ok::<(), c4_crypto::CryptoError>(())
```

## Validation

Tests check standard digest vectors, RFC 2202/4231 HMAC vectors, RFC 2617 response
ordering, RFC 6070 PBKDF2 vectors and independent Python hashlib binary/multiblock
vectors. AES tests compare against OpenSSL independently of RustCrypto, including
counter carry, binary data, formatting and limits. Base64 fixtures cover 49 finite cases; this is not exhaustive malformed-input coverage.

```sh
cargo test -p c4-crypto --locked
cargo clippy -p c4-crypto --all-targets --locked -- -D warnings
cargo test -p c4-drivers --locked --test encrypted_execution
```

Complete crypto API coverage, arbitrary malformed envelope behavior and live
device or authentication interoperability remain unestablished.
