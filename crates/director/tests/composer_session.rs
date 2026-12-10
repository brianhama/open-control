#![cfg(unix)]

use c4_protocol::{Message, Parameter, ValueType};
use openssl::{
    asn1::Asn1Time,
    base64::{decode_block, encode_block},
    bn::BigNum,
    hash::MessageDigest,
    pkey::{PKey, Private},
    rsa::{Padding, Rsa},
    sign::Signer,
    ssl::{SslConnector, SslMethod, SslStream},
    x509::{
        X509, X509NameBuilder,
        extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAlternativeName},
    },
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpStream},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Identity {
    certificate: X509,
    key: PKey<Private>,
}

fn identity(name: &str, serial: u32, issuer: Option<&Identity>, server: bool) -> Identity {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut subject = X509NameBuilder::new().unwrap();
    subject.append_entry_by_text("CN", name).unwrap();
    let subject = subject.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_version(2).unwrap();
    certificate
        .set_serial_number(&BigNum::from_u32(serial).unwrap().to_asn1_integer().unwrap())
        .unwrap();
    certificate.set_subject_name(&subject).unwrap();
    certificate
        .set_issuer_name(issuer.map_or(subject.as_ref(), |i| i.certificate.subject_name()))
        .unwrap();
    certificate.set_pubkey(&key).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    certificate
        .set_not_before(&Asn1Time::from_unix(now - 60).unwrap())
        .unwrap();
    certificate
        .set_not_after(&Asn1Time::from_unix(now + 86400).unwrap())
        .unwrap();
    if issuer.is_none() {
        certificate
            .append_extension(BasicConstraints::new().critical().ca().build().unwrap())
            .unwrap();
        certificate
            .append_extension(
                KeyUsage::new()
                    .critical()
                    .key_cert_sign()
                    .crl_sign()
                    .build()
                    .unwrap(),
            )
            .unwrap();
    } else {
        certificate
            .append_extension(BasicConstraints::new().critical().build().unwrap())
            .unwrap();
        certificate
            .append_extension(
                KeyUsage::new()
                    .critical()
                    .digital_signature()
                    .key_encipherment()
                    .build()
                    .unwrap(),
            )
            .unwrap();
        let usage = if server {
            ExtendedKeyUsage::new().server_auth().build().unwrap()
        } else {
            ExtendedKeyUsage::new().client_auth().build().unwrap()
        };
        certificate.append_extension(usage).unwrap();
        if server {
            let alternative = SubjectAlternativeName::new()
                .dns("localhost")
                .build(&certificate.x509v3_context(issuer.map(|i| i.certificate.as_ref()), None))
                .unwrap();
            certificate.append_extension(alternative).unwrap();
        }
    }
    certificate
        .sign(issuer.map_or(&key, |i| &i.key), MessageDigest::sha256())
        .unwrap();
    Identity {
        certificate: certificate.build(),
        key,
    }
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-composer-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }

    fn write_private(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(name), bytes).unwrap();
        fs::set_permissions(self.0.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(scratch: &Scratch) -> (Server, SocketAddr) {
    // IPv6 loopback intentionally takes the application's RemoteTls path.
    // The anonymous Ping assertion below independently verifies this boundary.
    let mut child = Command::new(env!("CARGO_BIN_EXE_director"))
        .current_dir(&scratch.0)
        .args([
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--tls-listen",
            "[::1]:0",
            "--tls-cert",
            "server.pem",
            "--tls-key",
            "server.key",
            "--tls-client-ca",
            "tls-ca.pem",
            "--auth-ca",
            "product-ca.pem",
            "--password-db",
            "passwords.json",
            "--composer-config",
            "composer.json",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            eprintln!("Director: {line}");
            if let Some((_, address)) = line.split_once("OpenControl TLS listening on ") {
                let _ = send.send(address.trim().parse::<SocketAddr>());
            }
        }
    });
    let server = Server(child);
    let address = receive
        .recv_timeout(Duration::from_secs(15))
        .expect("Director did not report its TLS listener")
        .unwrap();
    (server, address)
}

type Client = BufReader<SslStream<TcpStream>>;

fn connect(address: SocketAddr, ca: &Identity) -> Client {
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut connector = SslConnector::builder(SslMethod::tls()).unwrap();
    connector
        .cert_store_mut()
        .add_cert(ca.certificate.clone())
        .unwrap();
    // Verify the generated CA and localhost SAN, without a TLS client identity.
    BufReader::new(connector.build().connect("localhost", socket).unwrap())
}

fn request(method: &str, sequence: &str, parameters: &[(&str, ValueType, &str)]) -> Vec<u8> {
    let mut message = Message::new(method);
    message.metadata.insert("seq".into(), sequence.into());
    message.parameters = parameters
        .iter()
        .map(|(name, kind, value)| Parameter {
            name: (*name).into(),
            value_type: *kind,
            value: (*value).into(),
        })
        .collect();
    let mut frame = message.to_xml(2 << 20).unwrap().into_bytes();
    frame.push(0);
    frame
}

fn read(client: &mut Client) -> String {
    let mut frame = Vec::new();
    client.read_until(0, &mut frame).unwrap();
    assert_eq!(frame.pop(), Some(0), "server closed before a full response");
    let response = String::from_utf8(frame).unwrap();
    assert!(!response.contains("<fault>"), "{response}");
    response
}

fn exchange(client: &mut Client, method: &str, parameters: &[(&str, ValueType, &str)]) -> String {
    client
        .get_mut()
        .write_all(&request(method, method, parameters))
        .unwrap();
    let response = read(client);
    assert!(
        response.contains(&format!("seq=\"{method}\"")),
        "{response}"
    );
    response
}

fn signed_auth(client: &mut Client, product: &Identity) -> Vec<u8> {
    let response = exchange(client, "GetAuthChallenge", &[]);
    let challenge = response
        .split_once("<challenge>")
        .unwrap()
        .1
        .split_once("</challenge>")
        .unwrap()
        .0;
    let bytes = decode_block(challenge).unwrap();
    assert_eq!(bytes.len(), 32);
    let mut signer = Signer::new(MessageDigest::sha256(), &product.key).unwrap();
    signer.set_rsa_padding(Padding::PKCS1).unwrap();
    signer.update(&bytes).unwrap();
    let signature = encode_block(&signer.sign_to_vec().unwrap());
    let certificate = String::from_utf8(product.certificate.to_pem().unwrap()).unwrap();
    request(
        "ValidateAuthResponse",
        "auth",
        &[
            ("cert", ValueType::String, &certificate),
            ("response", ValueType::String, &signature),
        ],
    )
}

#[test]
fn remote_composer_authenticates_enables_events_and_loads_persistent_project() {
    let scratch = Scratch::new();
    let tls_ca = identity("test transport CA", 1, None, false);
    let server_identity = identity("localhost", 2, Some(&tls_ca), true);
    let product_ca = identity("test application CA", 3, None, false);
    let composer = identity("test Composer", 4, Some(&product_ca), false);
    scratch.write_private("server.pem", &server_identity.certificate.to_pem().unwrap());
    scratch.write_private(
        "server.key",
        &server_identity.key.private_key_to_pem_pkcs8().unwrap(),
    );
    scratch.write_private("tls-ca.pem", &tls_ca.certificate.to_pem().unwrap());
    scratch.write_private("product-ca.pem", &product_ca.certificate.to_pem().unwrap());
    scratch.write_private(
        "passwords.json",
        &c4_auth::password::PasswordDatabase::create_user_json("reader", b"test-password").unwrap(),
    );
    scratch.write_private(
        "composer.json",
        br#"{"name":"Composer integration project","uuid":"composer-integration-only"}"#,
    );

    let (server, address) = start(&scratch);
    let mut client = connect(address, &tls_ca);
    // Windows Composer asks for this public metadata before authenticating.
    assert!(exchange(&mut client, "GetVersionInfo", &[]).contains("<versions>"));
    assert!(exchange(&mut client, "GetProjectItems", &[]).contains("Access denied"));
    assert!(exchange(&mut client, "Ping", &[]).contains("Access denied"));
    assert!(
        exchange(
            &mut client,
            "EnableEvents",
            &[("enable", ValueType::Bool, "true")]
        )
        .contains("Access denied")
    );
    assert!(
        exchange(
            &mut client,
            "AuthenticatePassword",
            &[
                ("username", ValueType::String, "reader"),
                ("password", ValueType::String, "test-password"),
            ]
        )
        .contains("<success/>")
    );
    assert!(exchange(&mut client, "IsProjectLocked", &[]).contains(">1</c4soap>"));
    assert!(
        exchange(
            &mut client,
            "EnableEvents",
            &[("enable", ValueType::Bool, "true")]
        )
        .contains("Access denied")
    );

    let mut pipeline = signed_auth(&mut client, &composer);
    pipeline.extend(request(
        "EnableEvents",
        "events",
        &[("enable", ValueType::Bool, "true")],
    ));
    pipeline.extend(request("GetProjectItems", "project", &[]));
    client.get_mut().write_all(&pipeline).unwrap();
    for sequence in ["auth", "events"] {
        let response = read(&mut client);
        assert!(
            response.contains(&format!("seq=\"{sequence}\"")) && response.contains("<success/>"),
            "{response}"
        );
    }
    let project = read(&mut client);
    assert!(
        project.contains("seq=\"project\"") && project.contains("<systemitems><item"),
        "{project}"
    );
    assert!(
        project.contains("<name>Composer integration project</name>")
            && project.contains("<type>1</type>"),
        "{project}"
    );
    assert!(project.contains("composer-integration-only"), "{project}");
    let version = exchange(&mut client, "GetVersionInfo", &[]);
    assert!(
        version.contains("name=\"Director\"") && version.contains("version=\"3.3.3."),
        "{version}"
    );
    assert!(exchange(&mut client, "IsProjectLocked", &[]).contains(">0</c4soap>"));
    assert!(
        exchange(
            &mut client,
            "RegisterEventListener",
            &[("idevent", ValueType::String, "OnVariableChanged")]
        )
        .contains("<success/>")
    );
    exchange(
        &mut client,
        "SetZipcode",
        &[("zipcode", ValueType::String, "94301")],
    );
    exchange(&mut client, "SaveProject", &[]);
    drop(client);
    drop(server);

    // Reopening the same Composer profile retains the root identity and edits.
    let (_server, address) = start(&scratch);
    let mut client = connect(address, &tls_ca);
    let authentication = signed_auth(&mut client, &composer);
    client.get_mut().write_all(&authentication).unwrap();
    assert!(read(&mut client).contains("<success/>"));
    let reopened = exchange(&mut client, "GetProjectItems", &[]);
    assert!(
        reopened.contains("Composer integration project")
            && reopened.contains("composer-integration-only"),
        "{reopened}"
    );
    assert_eq!(reopened.matches("<type>1</type>").count(), 1);
    assert!(exchange(&mut client, "GetZipcode", &[]).contains("<zipcode>94301</zipcode>"));
}

#[test]
fn only_a_verified_and_explicitly_pinned_tls_leaf_can_skip_application_challenge() {
    let scratch = Scratch::new();
    let tls_ca = identity("test transport CA", 1, None, false);
    let server_identity = identity("localhost", 2, Some(&tls_ca), true);
    let composer = identity("test Composer", 3, Some(&tls_ca), false);
    let other = identity("another trusted TLS client", 4, Some(&tls_ca), false);
    scratch.write_private("server.pem", &server_identity.certificate.to_pem().unwrap());
    scratch.write_private("server.key", &server_identity.key.private_key_to_pem_pkcs8().unwrap());
    scratch.write_private("tls-ca.pem", &tls_ca.certificate.to_pem().unwrap());
    scratch.write_private("product-ca.pem", &tls_ca.certificate.to_pem().unwrap());
    scratch.write_private("passwords.json", &c4_auth::password::PasswordDatabase::create_user_json("reader", b"test-password").unwrap());
    let fingerprint = openssl::sha::sha256(&composer.certificate.to_der().unwrap())
        .iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    scratch.write_private("composer.json", serde_json::to_vec(&serde_json::json!({
        "name":"Pinned Composer project", "uuid":"pinned-composer-test",
        "tls_client_certificate_sha256":[fingerprint]
    })).unwrap().as_slice());
    let (_server, address) = start(&scratch);
    let mut anonymous = connect(address, &tls_ca);
    assert!(exchange(&mut anonymous, "GetItems", &[]).contains("Access denied"));
    let connect_identity = |identity: &Identity| {
        let mut connector = SslConnector::builder(SslMethod::tls()).unwrap();
        connector.cert_store_mut().add_cert(tls_ca.certificate.clone()).unwrap();
        connector.set_certificate(&identity.certificate).unwrap();
        connector.set_private_key(&identity.key).unwrap();
        let socket = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        BufReader::new(connector.build().connect("localhost", socket).unwrap())
    };
    let mut unpinned = connect_identity(&other);
    assert!(exchange(&mut unpinned, "GetItems", &[]).contains("Access denied"));
    assert!(exchange(&mut unpinned, "EnableEvents", &[("enable", ValueType::Bool, "true")]).contains("Access denied"));
    let mut pinned = connect_identity(&composer);
    // Fire-and-forget probes must not leave a reply in the synchronous
    // queue, even when both requests arrive in one read (Windows startup).
    pinned.get_mut().write_all(b"<c4soap name=\"GetControllerDisabled\" async=\"True\"/>\0<c4soap name=\"GetItems\"><param name=\"filter\">16896</param></c4soap>\0").unwrap();
    let project = read(&mut pinned);
    assert!(project.contains("<systemitems><item ") && !project.contains("async=\"1\""), "{project}");
    assert!(exchange(&mut pinned, "IsProjectLocked", &[]).contains(">0</c4soap>"));
    let project = exchange(&mut pinned, "GetProjectItems", &[]);
    assert!(project.contains("Pinned Composer project"), "{project}");
    // Exact filter observed from the Windows desktop client at project open.
    let project = exchange(&mut pinned, "GetItems", &[("filter", ValueType::Int, "16896")]);
    assert!(project.contains("<systemitems><item "), "{project}");
    assert!(project.contains("Pinned Composer project"), "{project}");
    assert!(!exchange(&mut pinned, "EnableEvents", &[("enable", ValueType::Bool, "true")]).contains("Access denied"));
    let site = exchange(&mut pinned, "AddItem", &[
        ("idparent", ValueType::Int, "1"), ("type", ValueType::Int, "2"),
        ("name", ValueType::String, "Home"),
        ("data", ValueType::String, "<item><itemdata><tag>site-test</tag></itemdata></item>"),
    ]);
    assert!(site.contains(">201</c4soap>"), "{site}");
    let added = read(&mut pinned);
    assert!(added.contains("name=\"OnItemAdded\"") && added.contains("name=\"iditem\" type=\"ulong\">201</param>"), "{added}");
    let item = exchange(&mut pinned, "GetItem", &[("iditem", ValueType::Int, "201")]);
    assert!(item.contains("<name>Home</name>") && item.contains("<tag>site-test</tag>"), "{item}");
    pinned.get_ref().get_ref().set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let heartbeat = read(&mut pinned);
    assert!(heartbeat.contains("name=\"OnAlive\"") && heartbeat.contains(">Idle</param>"), "{heartbeat}");
    assert!(exchange(&mut pinned, "EnableEvents", &[("enable", ValueType::Bool, "false")]).contains("<success/>"));
}
