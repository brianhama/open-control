use super::{JIT_ATTRIBUTE, VM_ASSERTION, WORKER_BINARY};
use aes::cipher::{KeyIvInit, StreamCipher};
use base64::{Engine, engine::general_purpose::STANDARD};
use c4_drivers::{
    EncryptedDriverCredentials, HostEffect, RuntimeConfig, SupervisedDriver, WorkerLimits,
};
use openssl::{
    asn1::Asn1Time,
    hash::MessageDigest,
    pkcs7::{Pkcs7, Pkcs7Flags},
    pkcs12::Pkcs12,
    pkey::PKey,
    rsa::Rsa,
    stack::Stack,
    symm::Cipher,
    x509::{X509, X509NameBuilder},
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-encrypted-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(path)
    }
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        fs::write(&p, data).unwrap();
        p
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SOURCE: &str = r#"
    function OnDriverInit() C4:DebugLog('synthetic encrypted init') end
    function ExecuteCommand(command,params)
        C4:UpdateProperty('State',command)
        C4:DebugLog(params.Value)
    end
"#;
fn manifest(declaration: &str) -> String {
    format!(
        "<devicedata><control>lua_gen</control><config><properties><property><name>State</name><default>Idle</default></property></properties>{declaration}</config></devicedata>"
    )
}
fn source() -> String {
    format!("{VM_ASSERTION}\n{SOURCE}")
}
fn assert_callbacks(path: PathBuf, credentials: EncryptedDriverCredentials) {
    let config = RuntimeConfig {
        encryption: Some(credentials),
        ..RuntimeConfig::default()
    };
    let (mut worker, loaded) =
        SupervisedDriver::spawn(WORKER_BINARY, path, config, WorkerLimits::default()).unwrap();
    assert!(loaded.ok, "{:?}", loaded.error);
    let gated = worker
        .execute_command(
            "LUA_COMMANDS",
            BTreeMap::from([(
                "COMMANDS".into(),
                "error('encrypted console unexpectedly enabled')".into(),
            )]),
        )
        .unwrap();
    assert!(gated.ok, "{:?}", gated.error);
    assert_eq!(gated.callback_invoked, Some(false));
    assert!(gated.effects.is_empty());
    let initialized = worker.lifecycle("OnDriverInit").unwrap();
    assert!(initialized.ok, "{:?}", initialized.error);
    assert_eq!(
        initialized.effects,
        vec![HostEffect::DebugLog {
            message: "synthetic encrypted init".into()
        }]
    );
    let command = worker
        .execute_command(
            "Running",
            BTreeMap::from([("Value".into(), "callback received".into())]),
        )
        .unwrap();
    assert!(command.ok, "{:?}", command.error);
    assert_eq!(
        command.effects,
        vec![
            HostEffect::PropertyUpdated {
                name: "State".into(),
                value: "Running".into()
            },
            HostEffect::DebugLog {
                message: "callback received".into()
            }
        ]
    );
    assert!(!command.effects_delivered_to_devices);
}

#[test]
fn supervised_worker_executes_legacy_encrypted_c4i_with_explicit_key_file() {
    let scratch = Scratch::new();
    let key = [0x5a; 32];
    let mut counter = [0; 16];
    counter[15] = 1;
    let mut ciphertext = source().into_bytes();
    ctr::Ctr128BE::<aes::Aes256>::new(&key.into(), &counter.into())
        .apply_keystream(&mut ciphertext);
    let xml = manifest(&format!(
        "<script {JIT_ATTRIBUTE} encryption=\"1\"><![CDATA[\n{}\n]]></script>",
        STANDARD.encode(ciphertext)
    ));
    let package = scratch.file("synthetic.c4i", xml.as_bytes());
    let credentials = EncryptedDriverCredentials {
        legacy_aes_key_path: Some(scratch.file("synthetic.key", &key)),
        ..Default::default()
    };
    assert_callbacks(package.clone(), credentials.clone());
    scratch.file("synthetic.key", &[0; 32]);
    let (_, rejected) = SupervisedDriver::spawn(
        WORKER_BINARY,
        package,
        RuntimeConfig {
            encryption: Some(credentials),
            ..RuntimeConfig::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(!rejected.ok);
    assert!(!rejected.partial_effects_available);
    assert!(rejected.effects.is_empty());
}

#[test]
fn supervised_worker_executes_pkcs7_encrypted_c4z_with_generated_recipient() {
    let scratch = Scratch::new();
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "OpenControl synthetic recipient")
        .unwrap();
    let name = name.build();
    let mut cert = X509::builder().unwrap();
    cert.set_version(2).unwrap();
    cert.set_subject_name(&name).unwrap();
    cert.set_issuer_name(&name).unwrap();
    cert.set_pubkey(&key).unwrap();
    cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    cert.set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    cert.sign(&key, MessageDigest::sha256()).unwrap();
    let cert = cert.build();
    let mut recipients = Stack::new().unwrap();
    recipients.push(cert.clone()).unwrap();
    let main_source = format!(
        "local helper=require('helpers.echo');assert(helper==require('helpers.echo'));{}",
        source().replace(
            "C4:DebugLog(params.Value)",
            "C4:DebugLog(helper.identity(params.Value))"
        )
    );
    let ciphertext = Pkcs7::encrypt(
        &recipients,
        main_source.as_bytes(),
        Cipher::aes_256_cbc(),
        Pkcs7Flags::BINARY,
    )
    .unwrap()
    .to_der()
    .unwrap();
    let module_ciphertext = Pkcs7::encrypt(
        &recipients,
        b"return {identity=function(v)return v end}",
        Cipher::aes_256_cbc(),
        Pkcs7Flags::BINARY,
    )
    .unwrap()
    .to_der()
    .unwrap();
    let mut p12 = Pkcs12::builder();
    p12.name("synthetic").pkey(&key).cert(&cert);
    let p12 = p12
        .build2("synthetic test password")
        .unwrap()
        .to_der()
        .unwrap();
    let credentials = EncryptedDriverCredentials {
        pkcs12_path: Some(scratch.file("synthetic.p12", &p12)),
        pkcs12_password_path: Some(scratch.file("password.bin", b"synthetic test password")),
        ..Default::default()
    };
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("driver.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive
        .write_all(
            manifest(&format!(
                "<script {JIT_ATTRIBUTE} file=\"driver.lua\" encryption=\"2\"/>"
            ))
            .as_bytes(),
        )
        .unwrap();
    archive
        .start_file(
            "driver.lua.encrypted",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    archive.write_all(&ciphertext).unwrap();
    archive
        .start_file(
            "helpers/echo.lua.encrypted",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    archive.write_all(&module_ciphertext).unwrap();
    let package = scratch.file("synthetic.c4z", &archive.finish().unwrap().into_inner());
    assert_callbacks(package.clone(), credentials.clone());
    scratch.file("password.bin", b"wrong password");
    let (_, loaded) = SupervisedDriver::spawn(
        WORKER_BINARY,
        package,
        RuntimeConfig {
            encryption: Some(credentials),
            ..Default::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(!loaded.ok);
    assert!(
        loaded
            .error
            .unwrap()
            .contains("PKCS12 credentials could not be opened")
    );
}
