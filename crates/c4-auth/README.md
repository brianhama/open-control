# c4-auth

This crate implements Director application sessions, password authentication,
signed certificate challenge authorization, and the separate two-phase
common-name handshake. Application identity remains independent of TLS peer
certificate verification.

## Director session permissions

| State | Ordinary commands | Project writes |
| --- | --- | --- |
| Anonymous remote TLS | Direct text `Access denied` | Denied |
| Password-authenticated remote TLS | Delegated to the implemented command dispatcher | Locked; `IsProjectLocked` returns `1` |
| Certificate-authorized remote TLS | Delegated to the implemented command dispatcher | Allowed; `IsProjectLocked` returns `0` |
| Authorized local TLS/Unix | Delegated | Allowed |
| Legacy plain TCP | Existing legacy command registration | Locked |

Create `Session::new(SessionMode::{PlainTcp,LocalUnix,LocalTls,RemoteTls})` for
unconfigured providers, or `Session::with_services(mode, Arc<AuthServices>)` with
explicit identity providers. `Session::dispatch` runs before ordinary command
dispatch, and the caller applies `project_write_allowed()` on every request.
The actual Director listener updates its dispatch permission from the session
after each authentication command, including pipelined XML/JSON requests.

`SessionMode::tls_for_peer` matches exact `127.0.0.1` and explicitly inventoried
local IPv4 addresses. It does not authorize the complete `127/8` range or IPv6
loopback. A verified TLS client certificate alone never authenticates this
application session. Connection state is not shared with another connection.

## Password authentication

`AuthenticatePassword` reads nonempty `username` and `password`. A configured
`PasswordVerifier` must verify both before returning a principal; success emits
`<success/>` and enters `AuthenticatedTls`. Project writes remain locked even
for custom password providers. Wrong credentials emit
`<fail>Invalid username/password</fail>`. An absent/unavailable password provider
emits `<fail>Identity Agent Not Loaded</fail>`. An already authenticated or
locally authorized session retains the native successful password no-op.

`PasswordDatabase` provides an explicitly provisioned replacement credential
store: PBKDF2-HMAC-SHA256 with 600,000 iterations, a fresh 16-byte OS-random salt
and a 32-byte verifier. Exact username/password bytes are matched without
trimming or Unicode normalization. Unknown valid usernames perform the same
KDF work. Strict JSON rejects unknown fields, duplicate users and privilege
fields. Bounds are 1 MiB/128 users/256-byte usernames/1,024-byte passwords.
Passwords are not persisted or retained by the verifier.

Provision a new one-user database through the actual CLI:

```sh
cargo run --locked -p director -- create-password-db operator local/auth-users.json \
  --password-file /private/path/to/password
```

The output must not already exist and is created mode `0600`. The input file
contains the exact UTF-8 password bytes; a trailing newline is part of the
password. `--password-file -` reads stdin. The CLI zeroes its password input
buffer after use and never accepts plaintext passwords as command arguments.
The server requires a private regular password-database file (`0600` or `0400`).

`PasswordDatabase::create_users_json` also provisions a complete bounded set of
explicitly selected users. It validates all records before deriving verifiers,
rejects duplicates and returns a single document without changing an existing
database.

## Selected legacy password migration

`migration::migrate_selected_legacy_users_json` decodes Base64 and decrypts DER
PKCS7 with provisioned PKCS12 recipient credentials, then derives replacement
password verifiers.
Returned Rust plaintext buffers are zeroized on success and failure; plaintext
is never returned to the caller, printed or written. OpenSSL owns its internal
PKCS12 and PKCS7 allocations; this API does not claim to scrub every internal
library copy. Every selected record must decrypt and validate
before any verifier is derived.

This opt-in migration accepts a **local selected-user export**, with this strict
schema:

```json
{
  "users": [
    {
      "username": "operator",
      "encrypted_password": "STANDARD_BASE64_OF_DER_PKCS7"
    }
  ]
}
```

The caller must establish account selection and activation separately. This
schema is not the controller `identity.db` schema; native cached-user roles,
activation, account revocation and automatic database import remain unresolved.
Unknown fields, including role or project-write fields, fail. Imported password
logins retain the ordinary read-capable, project-locked session permission.
No household credentials are accessed automatically.

The offline CLI creates a new verifier file and refuses an existing destination:

```sh
target/debug/director migrate-password-db selected-users.json new-passwords.json \
  --pkcs12 /private/path/recipient.p12 \
  --pkcs12-password-file /private/path/recipient-password.bin
```

All three input paths must be regular private files with mode `0600` or `0400`;
the output uses `0600`. The PKCS12 password is exact UTF-8 with no implicit
newline trimming; embedded NUL is rejected. Only file paths appear in arguments.
Input credential buffers and decrypted passwords are zeroized, including failed
reads. Output is written only after complete migration. The caller can then
select it with `serve --password-db new-passwords.json`.

Local limits are 4 MiB for the export, 128 selected users, 64 KiB of encoded
envelope per user, 1 MiB of PKCS12 bytes and 4,096 PKCS12 password bytes. The
existing username/password limits still apply. Standard Base64 is intentionally
strict; malformed-envelope tolerance and account policy are outside this API.
Synthetic tests generate their own PKCS12 recipient and PKCS7 envelopes and
exercise migration through a remote Director `Session`; they require no backup,
keys or external accounts.

## Certificate challenge authorization

`GetAuthChallenge` lazily generates 32 OS-random bytes, returns padded standard
Base64 in a `challenge` child, and caches it per connection. The native
`ValidateAuthResponse` handler also lazily creates it before parameter checks.

Send `ValidateAuthResponse` with `cert` containing the raw PEM X.509 leaf
certificate and `response` containing Base64 of an **RSA PKCS#1 v1.5 SHA-256
signature over the 32 decoded challenge bytes**. Signing the Base64 challenge
text, using SHA-1, or Base64-wrapping the PEM certificate does not match this
contract. A correct response must verify the certificate chain against the
explicit application/product CA and verify possession of that leaf's RSA key.
Successful verification emits `<success/>`, enters `AuthorizedTls` and unlocks
project writes. A password login is not a prerequisite for this path.

Missing/empty `cert` emits the native invalid/missing-certificate failure;
nonempty `cert` with missing/empty `response` emits
`The request does not contain a challenge response`. Untrusted, expired,
non-RSA, malformed, wrong-key, altered-challenge and cross-connection replay
responses fail with `Bad challenge response`. Failures preserve the existing
session state and never promote permissions.

Configure either or both providers on the TLS listener:

```sh
cargo run --locked -p director -- serve \
  --tls-listen 127.0.0.1:15021 \
  --tls-cert /path/server.pem --tls-key /path/server-key.pem \
  --tls-client-ca /path/transport-client-ca.pem \
  --password-db local/auth-users.json --auth-ca /path/product-ca.pem
```

`--auth-ca` is application/product trust, separate from `--tls-client-ca`.
`ProductCertificateVerifier` uses only explicitly supplied CA certificates,
checks certificate validity at the real current time, and requires an RSA key.
It does not implicitly load system roots, CRLs or revocation services. The limits of 4 MiB/128 CA
certificates, 64 KiB leaf PEM and 16 KiB response text are local resource policy.

Call `ProductCertificateVerifier::from_ca_pem_with_crl_file(ca_pem, crl_path)`
to require explicit offline CRL validation for the complete verified chain.
The Director CLI selects it with `serve --auth-crl /path/product-crls.pem`
alongside its TLS configuration and `--auth-ca`.
OpenSSL validates CRL signatures, issuer/applicability, current validity and
revoked serials. Missing issuer CRLs, expired or premature CRLs, invalid
signatures and revoked certificates fail verification. A CRL file must be a
regular PEM file, no larger than 4 MiB and containing at most 128 CRLs. The
loader captures bounded bytes, then uses a private owned temporary file for
OpenSSL's safe file-only CRL interface. `from_ca_pem_with_crl_pem` accepts the
same bounded in-memory snapshot directly. Concurrent changes to an original
pathname cannot substitute different CRL bytes after capture.
Only CRLs are loaded from that path; it does not add certificate trust. No
network CRL/OCSP service or native revocation-policy equivalence is implied.

`ReloadableCertificateVerifier` supplies a shared `CertificateVerifier` whose
complete CA/CRL snapshot can be replaced explicitly. Construct it with a
`ProductCertificateVerifier`, then use `reload_from_ca_pem` or
`reload_from_ca_pem_with_crl_file` to install renewed trust. Parsing/loading
failures retain the previous snapshot. Production validity checks continue to
use the real clock. A verification already in progress may finish under its
previous snapshot. The default library policy keeps existing authorized sessions
when the provider is replaced. Automatic certificate issuance, certificate
expiry enforcement after session creation, and renewal remain separate work.

An explicit local policy is available through
`AuthServices::with_certificate_session_revocation(true)`. A session records the
generation of the immutable trust snapshot that verified its signed challenge.
After a successful replacement, `certificate_authorization_is_current()` becomes
false, the visible principal/project authorization is unavailable, and ordinary
session dispatch denies access. A verification racing a replacement cannot tag
an old-trust result with a new generation. Listener hosts should close that
connection before command dispatch and before flushing asynchronous events.
The Director listener implements those gates. Password-authenticated and local
Unix/local TLS sessions are unaffected.

`serve --auth-reload-interval-ms 1000 --auth-ca /path/product-ca.pem` enables the
Director's application-trust watcher. Its optional `--auth-crl` file joins the
same snapshot. The interval must be 100–3,600,000 milliseconds; the default has
no watcher. At most 4 MiB is read from each regular file. Unix trust-file
descriptors open with `O_NONBLOCK`
before their regular-file type is checked on that descriptor; a FIFO replacement
without a writer is rejected promptly and cannot stall the server's polling
loop. The same reader is used for startup application CA and CRL files.
SHA-256 of framed CA/CRL
contents selects updates, so timestamp-only touches and byte-identical writes
do not invalidate sessions. A complete changed snapshot must parse before it is
installed. Failed reads or malformed updates retain prior trust/generation;
repeated failures for unchanged contents or an uninterrupted read-error streak
are not repeatedly logged. Each successful changed snapshot closes every
previous certificate-authorized connection, including certificates still
present in the new trust set; clients authenticate on a new connection.
Commands or writes already admitted before replacement can finish; this policy
does not roll back committed state or already delivered external effects.

This is an opt-in replacement session policy, without a native equivalence
claim. It watches application trust only. TLS server identities, TLS client CAs
and password databases retain their existing startup/restart behavior. SIGHUP
continues to reload logging; it does not trigger an implicit trust operation.

Synthetic tests create their own certificates and signed CRLs and verify
clear/revoked certificates, wrong issuers/signatures, expired/premature CRLs,
invalid configuration, trust replacement, failed-reload preservation,
generation races and opt-in certificate-session invalidation. The actual-server
`tools/conformance_auth_reload.py` checks live trust rotation, invalid-update
retention, log deduplication and unaffected password/anonymous sessions using
private synthetic PKI and IPv6 loopback only.

Signature decoding accepts embedded LF and endpoint ASCII spaces, while
retaining standard alphabet/padding checks and rejecting internal spaces.
Certificate-response tests use a frozen fixture time; production verification
uses the real clock. TLS listener tests cover password/read-only access,
certificate upgrades and committed synthetic project writes.

## Two-phase common-name handshake

`two_phase` implements the separate `libtwophaseauthentication` wire exchange:
`auth:<server common name>`, `auth:<client common name>:<proof>`, then
`authenticated`. `CommonName` follows the name validator, rejecting
empty names and ASCII space, colon, CR and LF. Client and server state machines
check message kinds, field counts and optional expected peer names before
advancing. A caller-selected byte limit defaults to 4,096 bytes. Invalid
transitions or messages terminate that instance by default; construct another
to retry. `with_failure_policy(FailurePolicy::Retry)` permits a corrected
challenge, proof or acknowledgement on the same instance, matching the native
retry behavior. Bounds, default terminal failures and peer-name pinning are
local policies; native message-size limits remain unsupported.

This exchange has its own state. Completing it does not change a Director
`Session` or grant project-write permission. TLS certificate verification,
common-name extraction and binding a peer name to a verified certificate belong
to the caller. Names and proof messages alone are not certificate validation.


Use `NativeProofProvider` with the state machines:

```rust
use c4_auth::two_phase::{Client, CommonName, NativeProofProvider, Server};

let server_name = CommonName::new("server.example").unwrap();
let client_name = CommonName::new("client.example").unwrap();
let mut server = Server::new(server_name.clone(), Some(client_name.clone()));
let mut client = Client::new(client_name, Some(server_name));
let mut proof = NativeProofProvider;

let challenge = server.start().unwrap();
let response = client.respond(&challenge, &mut proof).unwrap();
let acknowledgement = server.receive_response(&response, &mut proof).unwrap();
client.finish(&acknowledgement).unwrap();
assert!(server.is_authenticated());
assert!(client.is_complete());
```

The native proof is standard padded Base64 of
`SHA256(server bytes || 1ef1121120d8becdcdabd9 || client bytes)`, with the
middle value interpreted as eleven raw hex bytes. The constant is fixed, and repeated names
produce repeated proofs. This protocol supplies no nonce or replay protection.
`NativeProofProvider::proof` hashes exact UTF-8 bytes, including embedded NUL,
without case folding or normalization. Non-UTF-8 common names are not supported
by this Rust string API. Verification compares the exact encoded proof, including
case and padding, using a constant-time comparison for equal-length inputs.

The wire parser follows the native repeated-colon compression behavior inside
messages. Leading/trailing colons remain invalid. Canonical output always uses
one colon per field boundary. `ProofProvider` also supports caller-defined
policies and trait objects; `UnavailableProofProvider` returns an explicit
failure. No provider is implicitly selected by a Director `Session`.

## Explicit pinned Composer TLS policy

`SessionMode::PinnedTls` is an opt-in host policy for clients that use mutual TLS
without a second application challenge. The host may construct this mode only
after verifying the transport chain/proof and matching an explicitly configured
leaf-certificate SHA-256 pin. This is separate from the default
`RemoteTls` behavior and is not enabled by transport CA trust alone. Pinned
sessions allow project operations and events. Pin configuration is immutable
for the process lifetime; a restart applies changes and closes old sessions.
