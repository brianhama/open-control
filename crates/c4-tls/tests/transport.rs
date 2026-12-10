//! Real loopback TLS exchanges with fresh in-memory synthetic certificate keys.
use c4_tls::{ConfigError, PeerIdentity, TlsAcceptor, TlsLimits, TlsVersion};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, CertifiedIssuer, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, StreamOwned, SupportedProtocolVersion,
};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

struct Identity {
    certificate: Certificate,
    key: KeyPair,
}
struct Pki {
    ca: CertifiedIssuer<'static, KeyPair>,
    server: Identity,
    client: Identity,
    untrusted: Identity,
}

fn authority(name: &str) -> CertifiedIssuer<'static, KeyPair> {
    let mut parameters = CertificateParams::new(Vec::new()).unwrap();
    parameters.distinguished_name.push(DnType::CommonName, name);
    parameters.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    parameters.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    CertifiedIssuer::self_signed(parameters, KeyPair::generate().unwrap()).unwrap()
}

fn issue(ca: &CertifiedIssuer<'_, KeyPair>, server: bool) -> Identity {
    let key = KeyPair::generate().unwrap();
    let mut parameters = CertificateParams::new(vec!["localhost".into()]).unwrap();
    parameters
        .distinguished_name
        .push(DnType::CommonName, "OpenControl synthetic test identity");
    parameters.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    parameters.extended_key_usages = vec![if server {
        ExtendedKeyUsagePurpose::ServerAuth
    } else {
        ExtendedKeyUsagePurpose::ClientAuth
    }];
    Identity {
        certificate: parameters.signed_by(&key, ca).unwrap(),
        key,
    }
}

fn pki() -> Pki {
    let ca = authority("OpenControl synthetic trusted CA");
    let other_ca = authority("OpenControl synthetic untrusted CA");
    Pki {
        server: issue(&ca, true),
        client: issue(&ca, false),
        untrusted: issue(&other_ca, false),
        ca,
    }
}

fn acceptor(pki: &Pki, limits: TlsLimits) -> TlsAcceptor {
    TlsAcceptor::from_pem(
        pki.server.certificate.pem().as_bytes(),
        pki.server.key.serialize_pem().as_bytes(),
        pki.ca.pem().as_bytes(),
        limits,
    )
    .unwrap()
}

fn client_config(
    pki: &Pki,
    identity: Option<&Identity>,
    version: &'static SupportedProtocolVersion,
) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(pki.ca.der().clone()).unwrap();
    let builder =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[version])
            .unwrap()
            .with_root_certificates(roots);
    Arc::new(match identity {
        Some(identity) => builder
            .with_client_auth_cert(
                vec![identity.certificate.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key.serialize_der())),
            )
            .unwrap(),
        None => builder.with_no_client_auth(),
    })
}

fn client(
    socket: TcpStream,
    config: Arc<ClientConfig>,
) -> StreamOwned<ClientConnection, TcpStream> {
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    StreamOwned::new(
        ClientConnection::new(
            config,
            ServerName::try_from("localhost").unwrap().to_owned(),
        )
        .unwrap(),
        socket,
    )
}

fn exchange(
    pki: &Pki,
    identity: Option<&Identity>,
    version: &'static SupportedProtocolVersion,
) -> (io::Result<(PeerIdentity, TlsVersion)>, io::Result<()>) {
    let acceptor = acceptor(pki, TlsLimits::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let socket = listener.accept()?.0;
        let mut stream = acceptor.accept(socket)?;
        let mut request = [0; 5];
        stream.read_exact(&mut request)?;
        assert_eq!(&request, b"Ping\0");
        stream.write_all(b"Pong\0")?;
        Ok((stream.peer_identity().clone(), stream.protocol_version()))
    });
    let result = (|| {
        let mut client = client(
            TcpStream::connect(address)?,
            client_config(pki, identity, version),
        );
        client.write_all(b"Ping\0")?;
        client.flush()?;
        let mut response = [0; 5];
        client.read_exact(&mut response)?;
        assert_eq!(&response, b"Pong\0");
        Ok(())
    })();
    (thread.join().unwrap(), result)
}

#[test]
fn anonymous_and_verified_clients_exchange_data_on_tls12_and_tls13() {
    let pki = pki();
    for (version, expected) in [
        (&rustls::version::TLS12, TlsVersion::Tls12),
        (&rustls::version::TLS13, TlsVersion::Tls13),
    ] {
        let (server, client) = exchange(&pki, None, version);
        client.unwrap();
        assert_eq!(server.unwrap(), (PeerIdentity::Anonymous, expected));
        let (server, client) = exchange(&pki, Some(&pki.client), version);
        client.unwrap();
        let (identity, actual_version) = server.unwrap();
        assert_eq!(actual_version, expected);
        let PeerIdentity::VerifiedCertificate { chain } = identity else {
            panic!("certificate not reported")
        };
        assert_eq!(chain[0], pki.client.certificate.der().as_ref());
    }
}

#[test]
fn supplied_untrusted_client_certificate_is_rejected_on_both_tls_versions() {
    let pki = pki();
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let (server, client) = exchange(&pki, Some(&pki.untrusted), version);
        let error = server.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(client.is_err());
    }
}

#[test]
fn silent_client_cannot_extend_the_absolute_handshake_deadline() {
    let pki = pki();
    let acceptor = acceptor(
        &pki,
        TlsLimits {
            handshake_timeout: Duration::from_millis(120),
            ..TlsLimits::default()
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let socket = listener.accept().unwrap().0;
        let started = Instant::now();
        let error = match acceptor.accept(socket) {
            Ok(_) => panic!("silent peer handshook"),
            Err(error) => error,
        };
        (error, started.elapsed())
    });
    let _silent = TcpStream::connect(address).unwrap();
    let (error, elapsed) = thread.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(elapsed >= Duration::from_millis(80));
    assert!(elapsed < Duration::from_secs(1));
}

#[test]
fn fragmented_tls_header_is_bounded_by_total_handshake_bytes() {
    let pki = pki();
    let acceptor = acceptor(
        &pki,
        TlsLimits {
            max_handshake_bytes: 1,
            ..TlsLimits::default()
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let socket = listener.accept().unwrap().0;
        match acceptor.accept(socket) {
            Ok(_) => panic!("byte budget ignored"),
            Err(error) => error,
        }
    });
    let mut peer = TcpStream::connect(address).unwrap();
    peer.write_all(b"\x16\x03\x03\x00\x64").unwrap();
    let error = thread.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("byte limit"));
}

#[test]
fn read_exact_has_one_deadline_across_multiple_tls_records() {
    let pki = pki();
    let acceptor = acceptor(
        &pki,
        TlsLimits {
            read_timeout: Duration::from_millis(160),
            ..TlsLimits::default()
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = thread::spawn(move || {
        let mut stream = acceptor.accept(listener.accept().unwrap().0).unwrap();
        let started = Instant::now();
        let error = stream.read_exact(&mut [0; 4]).unwrap_err();
        (error, started.elapsed())
    });
    let mut client = client(
        TcpStream::connect(address).unwrap(),
        client_config(&pki, None, &rustls::version::TLS13),
    );
    for byte in 0..4 {
        if client
            .write_all(&[byte])
            .and_then(|_| client.flush())
            .is_err()
        {
            break;
        }
        thread::sleep(Duration::from_millis(70));
    }
    let (error, elapsed) = thread.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(elapsed < Duration::from_millis(600));
}

#[test]
fn credential_and_limit_errors_fail_before_accepting_clients() {
    let pki = pki();
    let server = pki.server.certificate.pem();
    let key = pki.server.key.serialize_pem();
    let ca = pki.ca.pem();
    assert!(matches!(
        TlsAcceptor::from_pem(server.as_bytes(), key.as_bytes(), b"", TlsLimits::default()),
        Err(ConfigError::Pem("client CA"))
    ));
    let duplicate = key.clone() + &key;
    assert!(matches!(
        TlsAcceptor::from_pem(
            server.as_bytes(),
            duplicate.as_bytes(),
            ca.as_bytes(),
            TlsLimits::default()
        ),
        Err(ConfigError::ItemCount("private key"))
    ));
    let wrong_key = KeyPair::generate().unwrap().serialize_pem();
    assert!(matches!(
        TlsAcceptor::from_pem(
            server.as_bytes(),
            wrong_key.as_bytes(),
            ca.as_bytes(),
            TlsLimits::default()
        ),
        Err(ConfigError::Rustls(_))
    ));
    assert!(matches!(
        TlsAcceptor::from_pem(
            server.as_bytes(),
            key.as_bytes(),
            ca.as_bytes(),
            TlsLimits {
                handshake_timeout: Duration::ZERO,
                ..TlsLimits::default()
            }
        ),
        Err(ConfigError::Limits)
    ));
}
