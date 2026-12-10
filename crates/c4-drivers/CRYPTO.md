# DriverWorks crypto host interface

The host exposes seven documented pre-4.0 DriverWorks helpers. Algorithms are
an explicit supported subset, independent of the installed OpenSSL registry.
The platform-wide native cipher/digest discovery lists remain unverified.

| Helper | Implemented behavior |
| --- | --- |
| `GetSupportedDigests()` | New table containing MD5, SHA1, SHA224, SHA256, SHA384 and SHA512, each with its output `Size` |
| `Hash(digest, data, options)` | Exact-byte digest through `c4-crypto` |
| `HMAC(digest, key, data, options)` | HMAC through `c4-crypto`; the Lua key/data order is distinct from the lower-level Rust function |
| `PBKDF2(digest, password, salt, iterations, key_length, options)` | PBKDF2-HMAC through `c4-crypto`, with raw output length specified in bytes |
| `GetSupportedCiphers()` | New table of AES-128/192/256 CBC and CTR definitions with actual backend `BlockSize`, `KeyLength` and `IVLength` |
| `Encrypt(cipher, key, iv, data, options)` | OpenSSL EVP encryption for the listed AES ciphers; short keys/IVs receive zero padding; nil IV is empty |
| `Decrypt(cipher, key, iv, data, options)` | Matching EVP decryption with checked CBC padding by default |

The [published DriverWorks API reference](https://snap-one.github.io/docs-driverworks-api/#hash)
establishes the public signatures, encoding option names, result/error contract,
digest/cipher metadata shape and short-key/IV padding behavior. It also records
that OS 4.0 changed support for legacy ciphers. This implementation targets the
3.3.3 profile and does not claim the OS 4.0 crypto policy.
The exact finite digest/HMAC/PBKDF2 computations and supported limits are described in [c4-crypto](../c4-crypto/README.md).

`Hash` accepts `data_encoding`; `HMAC` accepts `key_encoding` and
`data_encoding`; `PBKDF2` accepts `salt_encoding`; the cipher helpers accept
`key_encoding`, `iv_encoding`, `data_encoding` and Boolean `padding`. Every
operation accepts `return_encoding`. Encoding values are `NONE`, `HEX` or
`BASE64`; absent encoding options default to raw bytes. CBC padding defaults to
enabled. Successful operations return one binary Lua string; a second assigned
value is naturally nil. Failures return `nil, error`, with no private input,
key, IV or backend error stack in the description.

Strict argument/option typing, rejection of unknown options, strict encoded
inputs, raw defaults and error wording are local policies pending native Lua
wrapper conformance. Only the six declared digests and six ciphers are
advertised; unavailable algorithms fail explicitly. Existing `c4-crypto`
policies reject empty HMAC keys/data and empty PBKDF2 passwords/salts. A hash of
empty data is supported. Modern authenticated encryption and native key-store
services are separate features.

Input strings, decoded aggregate inputs, encoded output, cipher scratch and
derived output are bounded by the runtime's `max_effect_bytes` policy. Cipher
scratch permits up to one additional block required by EVP and never expands a
Lua result past its configured limit. PBKDF2 additionally permits at most
1,000,000 iteration-by-digest-block work units per call. Caller-selected
iteration/length values must be positive bounded integers. The supervised
worker supplies the independent wall-clock deadline. Owned password/key/IV,
decoded-data and output buffers use zeroizing containers; Lua retains values
that the driver itself owns.

`tests/crypto_api.rs` checks RFC SHA/HMAC/PBKDF2 vectors, independent Python
binary/multiblock derivation values, NIST AES-CBC/CTR vectors, binary and empty
cipher round trips, zero-padding equivalence, metadata isolation, error shape,
bad encodings, malformed padding, aggregate byte bounds and KDF work limits.
These tests cover the host's supported behavior; complete error/default
compatibility remains unverified.

```sh
cargo test -p c4-drivers --locked --test crypto_api
```
