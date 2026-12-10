# c4-tls

This crate implements the Director TLS transport: a client may omit a
certificate; a supplied certificate must validate
against the configured inbound client CA set. A verified certificate is reported
separately from application authentication and project authorization.

`TlsAcceptor::from_pem(cert_chain, private_key, client_ca, limits)` accepts explicit
PEM inputs and creates a reusable acceptor. `accept(TcpStream)` completes TLS
before returning `TlsStream`, which implements standard `Read` and `Write`.
`peer_identity()` returns `Anonymous` or `VerifiedCertificate { chain }` only after
a successful handshake. TLS 1.2 and TLS 1.3 use Rustls' safe default versions and
the explicit ring provider. The certificate's subject is never interpreted as an
application authorization grant.

The runtime dependency is Rustls 0.23.46 with `ring`, `std` and `tls12` features;
the crypto implementation is selected explicitly, without process-global
provider installation. The [Rustls verifier documentation](https://docs.rs/rustls/latest/rustls/server/struct.WebPkiClientVerifier.html)
distinguishes optional verified client certificates from disabling client
authentication. The implementation uses the former. PEM parsing uses Rustls'
reexported `rustls-pki-types` parser. Synthetic test identities are generated in
memory using rcgen 0.14.12; no private test keys are checked into this crate.

`TlsLimits` bounds the complete handshake by both an absolute deadline and a
combined encrypted read/write byte budget. Each standard I/O operation has an
absolute deadline; `read_exact` and `write_all` share one deadline across partial
records. `write_all` flushes within that deadline. A caller assembling a complete
application frame over multiple `read` calls should use `read_with_deadline` with
one frame deadline. The standard `write` API may buffer accepted plaintext, so a
caller using partial writes must flush before reporting delivery. Internal
pending plaintext/output buffering and PEM input/certificate counts are bounded.

The tests perform real TLS 1.2/1.3 loopback exchanges with anonymous and trusted
clients, reject an untrusted client, and verify silent/fragmented handshake and
application-read deadlines. Cipher-suite parity,
old TLS versions, resumption equivalence, revocation policy and Director
application authentication have not been established by this crate.
