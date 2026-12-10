//! TLS transport with optional, verified client certificates.

#![forbid(unsafe_code)]

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection, Stream};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;

const MAX_PEM_BYTES: usize = 4 * 1024 * 1024;
const MAX_CHAIN_CERTIFICATES: usize = 64;
const MAX_CA_CERTIFICATES: usize = 1024;
const MAX_TLS_BUFFER_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlsLimits {
    /// One absolute deadline for the entire handshake, even with byte drips.
    pub handshake_timeout: Duration,
    /// One absolute deadline per Read operation, including read_exact.
    pub read_timeout: Duration,
    /// One absolute deadline per Write operation, including write_all/flush.
    pub write_timeout: Duration,
    /// Combined encrypted bytes received/sent during the handshake.
    pub max_handshake_bytes: usize,
    /// Rustls pending application/write-record buffer limit.
    pub tls_buffer_bytes: usize,
}

impl Default for TlsLimits {
    fn default() -> Self {
        Self {
            handshake_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(30),
            write_timeout: Duration::from_secs(5),
            max_handshake_bytes: 2 * 1024 * 1024,
            tls_buffer_bytes: 64 * 1024,
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("TLS limits must have finite nonzero deadlines and bounded nonzero buffers")]
    Limits,
    #[error("{0} PEM exceeds the configured credential input bound")]
    PemTooLarge(&'static str),
    #[error("{0} PEM is invalid or contains no required item")]
    Pem(&'static str),
    #[error("{0} PEM contains too many certificates or ambiguous private keys")]
    ItemCount(&'static str),
    #[error("invalid TLS certificate, key or trust configuration: {0}")]
    Rustls(#[from] rustls::Error),
    #[error("client certificate verifier could not be built: {0}")]
    Verifier(#[from] rustls::server::VerifierBuilderError),
}

/// This enum never represents application authentication or authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerIdentity {
    Anonymous,
    /// The chain supplied by the peer after successful Rustls verification.
    /// This is public certificate material, not private keys or user credentials.
    VerifiedCertificate {
        chain: Vec<Vec<u8>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsVersion {
    Tls12,
    Tls13,
}

#[derive(Clone)]
pub struct TlsAcceptor {
    config: Arc<ServerConfig>,
    limits: TlsLimits,
}

impl TlsAcceptor {
    /// Build an explicit server certificate/key and inbound client trust profile.
    ///
    /// Empty CA input is rejected. Anonymous clients are allowed; clients that
    /// supply a certificate must chain to this CA set and prove key possession.
    /// PEM chains may contain multiple certificates. Exactly one key is allowed;
    /// PKCS#1, SEC1 and PKCS#8 unencrypted keys supported by Rustls are accepted.
    pub fn from_pem(
        certificate_chain: &[u8],
        private_key: &[u8],
        client_ca: &[u8],
        limits: TlsLimits,
    ) -> Result<Self, ConfigError> {
        for timeout in [
            limits.handshake_timeout,
            limits.read_timeout,
            limits.write_timeout,
        ] {
            if timeout.is_zero() || Instant::now().checked_add(timeout).is_none() {
                return Err(ConfigError::Limits);
            }
        }
        if limits.max_handshake_bytes == 0
            || limits.tls_buffer_bytes == 0
            || limits.tls_buffer_bytes > MAX_TLS_BUFFER_BYTES
        {
            return Err(ConfigError::Limits);
        }
        for (name, input) in [
            ("certificate chain", certificate_chain),
            ("private key", private_key),
            ("client CA", client_ca),
        ] {
            if input.len() > MAX_PEM_BYTES {
                return Err(ConfigError::PemTooLarge(name));
            }
        }
        let certificates = parse_certificates(
            certificate_chain,
            "certificate chain",
            MAX_CHAIN_CERTIFICATES,
        )?;
        let authorities = parse_certificates(client_ca, "client CA", MAX_CA_CERTIFICATES)?;
        let mut keys = PrivateKeyDer::pem_slice_iter(private_key);
        let key = keys
            .next()
            .ok_or(ConfigError::Pem("private key"))?
            .map_err(|_| ConfigError::Pem("private key"))?;
        if keys.next().is_some() {
            return Err(ConfigError::ItemCount("private key"));
        }
        let mut roots = RootCertStore::empty();
        for certificate in authorities {
            roots.add(certificate)?;
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .allow_unauthenticated()
                .build()?;
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_client_cert_verifier(verifier)
            .with_single_cert(certificates, key)?;
        Ok(Self {
            config: Arc::new(config),
            limits,
        })
    }

    /// Complete the handshake before exposing any peer certificate identity.
    /// The owned socket is closed if the handshake fails.
    pub fn accept(&self, socket: TcpStream) -> io::Result<TlsStream> {
        socket.set_nonblocking(false)?;
        let mut wire = DeadlineSocket::new(socket);
        wire.begin(
            deadline(self.limits.handshake_timeout)?,
            Some(self.limits.max_handshake_bytes),
        );
        let mut connection = ServerConnection::new(self.config.clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        connection.set_buffer_limit(Some(self.limits.tls_buffer_bytes));
        while connection.is_handshaking() {
            connection.complete_io(&mut wire)?;
        }
        wire.remaining()?;
        let identity = match connection.peer_certificates() {
            Some(chain) if !chain.is_empty() => PeerIdentity::VerifiedCertificate {
                chain: chain
                    .iter()
                    .map(|certificate| certificate.as_ref().to_vec())
                    .collect(),
            },
            _ => PeerIdentity::Anonymous,
        };
        let version = match connection.protocol_version() {
            Some(rustls::ProtocolVersion::TLSv1_2) => TlsVersion::Tls12,
            Some(rustls::ProtocolVersion::TLSv1_3) => TlsVersion::Tls13,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported negotiated TLS version",
                ));
            }
        };
        wire.budget = None;
        Ok(TlsStream {
            connection,
            wire,
            identity,
            version,
            limits: self.limits,
        })
    }
}

fn parse_certificates(
    input: &[u8],
    field: &'static str,
    maximum: usize,
) -> Result<Vec<CertificateDer<'static>>, ConfigError> {
    let mut certificates = Vec::new();
    for certificate in CertificateDer::pem_slice_iter(input) {
        if certificates.len() == maximum {
            return Err(ConfigError::ItemCount(field));
        }
        certificates.push(certificate.map_err(|_| ConfigError::Pem(field))?);
    }
    if certificates.is_empty() {
        return Err(ConfigError::Pem(field));
    }
    Ok(certificates)
}

fn deadline(timeout: Duration) -> io::Result<Instant> {
    Instant::now().checked_add(timeout).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "TLS timeout exceeds clock range",
        )
    })
}

struct DeadlineSocket {
    socket: TcpStream,
    deadline: Instant,
    budget: Option<usize>,
}

impl DeadlineSocket {
    fn new(socket: TcpStream) -> Self {
        Self {
            socket,
            deadline: Instant::now(),
            budget: None,
        }
    }
    fn begin(&mut self, deadline: Instant, budget: Option<usize>) {
        self.deadline = deadline;
        self.budget = budget;
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "TLS operation deadline exceeded")
            })
    }
    fn count(&mut self, transferred: usize) {
        if let Some(budget) = self.budget.as_mut() {
            *budget -= transferred;
        }
    }
    fn bounded_len(&self, requested: usize) -> io::Result<usize> {
        match self.budget {
            Some(0) if requested > 0 => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TLS handshake byte limit exceeded",
            )),
            Some(budget) => Ok(requested.min(budget)),
            None => Ok(requested),
        }
    }
    fn normalize(&self, error: io::Error) -> io::Error {
        if matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ) && Instant::now() >= self.deadline
        {
            io::Error::new(io::ErrorKind::TimedOut, "TLS operation deadline exceeded")
        } else {
            error
        }
    }
}

impl Read for DeadlineSocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let length = self.bounded_len(buffer.len())?;
        self.socket.set_read_timeout(Some(self.remaining()?))?;
        let count = self
            .socket
            .read(&mut buffer[..length])
            .map_err(|error| self.normalize(error))?;
        self.count(count);
        Ok(count)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let length = self.bounded_len(buffer.len())?;
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        let count = self
            .socket
            .write(&buffer[..length])
            .map_err(|error| self.normalize(error))?;
        self.count(count);
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.flush().map_err(|error| self.normalize(error))
    }
}

pub struct TlsStream {
    connection: ServerConnection,
    wire: DeadlineSocket,
    identity: PeerIdentity,
    version: TlsVersion,
    limits: TlsLimits,
}

impl TlsStream {
    pub fn peer_identity(&self) -> &PeerIdentity {
        &self.identity
    }
    pub fn protocol_version(&self) -> TlsVersion {
        self.version
    }
    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.wire.socket.peer_addr()
    }

    pub fn set_read_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        if timeout.is_zero() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        deadline(timeout)?;
        self.limits.read_timeout = timeout;
        Ok(())
    }

    pub fn set_write_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        if timeout.is_zero() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        deadline(timeout)?;
        self.limits.write_timeout = timeout;
        Ok(())
    }

    /// Reuse a caller's absolute frame deadline across multiple Read calls.
    pub fn read_with_deadline(
        &mut self,
        buffer: &mut [u8],
        deadline: Instant,
    ) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.wire.begin(deadline, None);
        self.wire.remaining()?;
        Stream::new(&mut self.connection, &mut self.wire).read(buffer)
    }

    /// Bound one complete application write, including all partial TLS writes.
    pub fn write_all_with_deadline(&mut self, buffer: &[u8], deadline: Instant) -> io::Result<()> {
        self.wire.begin(deadline, None);
        self.wire.remaining()?;
        let mut stream = Stream::new(&mut self.connection, &mut self.wire);
        stream.write_all(buffer)?;
        stream.flush()
    }

    pub fn shutdown(&mut self) -> io::Result<()> {
        self.connection.send_close_notify();
        self.flush()
    }
}

impl Read for TlsStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read_with_deadline(buffer, deadline(self.limits.read_timeout)?)
    }
    fn read_exact(&mut self, buffer: &mut [u8]) -> io::Result<()> {
        if buffer.is_empty() {
            return Ok(());
        }
        self.wire.begin(deadline(self.limits.read_timeout)?, None);
        Stream::new(&mut self.connection, &mut self.wire).read_exact(buffer)
    }
}

impl Write for TlsStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.wire.begin(deadline(self.limits.write_timeout)?, None);
        Stream::new(&mut self.connection, &mut self.wire).write(buffer)
    }
    fn write_all(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.write_all_with_deadline(buffer, deadline(self.limits.write_timeout)?)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.wire.begin(deadline(self.limits.write_timeout)?, None);
        Stream::new(&mut self.connection, &mut self.wire).flush()
    }
}
