//! Admission is a read-only preflight. These tests deliberately never construct
//! a Lua VM or bind a socket, including for top-level executable script text.
use c4_crypto::LegacyAesCodec;
use c4_drivers::{
    DriverFilesystemConfig, DriverPackage, EncryptedDriverCredentials, NetworkConfig,
    PackageLimits, RuntimeConfig, validate_driver_admission,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const SOURCE_MARKER: &str = "ADMISSION_PRIVATE_SOURCE_SENTINEL";

fn package(source: &str, script_attributes: &str) -> DriverPackage {
    DriverPackage::from_xml(&format!(r#"<devicedata><config>
      <properties><property><name>Status</name><type>STRING</type><default>Idle</default></property></properties>
      <script {script_attributes}><![CDATA[{source}]]></script>
    </config></devicedata>"#), PackageLimits::default()).unwrap()
}

fn private_file(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(name);
    fs::write(&path, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    path
}

fn inventory(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(root: &Path, directory: &Path, output: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::symlink_metadata(&path).unwrap();
            let relative = path.strip_prefix(root).unwrap().to_owned();
            if metadata.is_dir() {
                output.insert(relative, None);
                visit(root, &path, output);
            } else if metadata.file_type().is_symlink() {
                output.insert(
                    relative,
                    Some(
                        fs::read_link(&path)
                            .unwrap()
                            .as_os_str()
                            .as_encoded_bytes()
                            .to_vec(),
                    ),
                );
            } else {
                output.insert(relative, Some(fs::read(&path).unwrap()));
            }
        }
    }
    let mut output = BTreeMap::new();
    visit(root, root, &mut output);
    output
}

fn valid_config(root: &Path) -> RuntimeConfig {
    let files = root.join("files");
    let modules = root.join("modules");
    fs::create_dir(&files).unwrap();
    fs::create_dir(&modules).unwrap();
    RuntimeConfig {
        device_id: 37,
        persistence_path: Some(root.join("new-persistence.sqlite")),
        filesystem: Some(DriverFilesystemConfig {
            root_directory: files,
            ..Default::default()
        }),
        builtin_module_directories: vec![modules],
        network: Some(NetworkConfig {
            allowed_listeners: vec!["127.0.0.1:0".parse().unwrap()],
            allowed_endpoints: vec!["127.0.0.1:32123".parse().unwrap()],
            ..Default::default()
        }),
        property_overrides: BTreeMap::from([("Status".into(), "Configured".into())]),
        ..Default::default()
    }
}

fn assert_redacted(error: impl std::fmt::Display + std::fmt::Debug, source: &str) {
    let diagnostic = format!("{error}\n{error:?}");
    assert!(!diagnostic.contains(SOURCE_MARKER));
    assert!(!diagnostic.contains(source));
}

#[test]
fn plaintext_admission_never_executes_top_level_code_or_creates_runtime_storage() {
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let source = format!(
        r#"
      C4:PersistSetValue('should-not-be-created', 'value')
      C4:CreateServer(0)
      error('{SOURCE_MARKER}')
    "#
    );
    let before = inventory(scratch.path());
    for attributes in ["", "jit=\"1\""] {
        validate_driver_admission(&package(&source, attributes), &config).unwrap();
        assert_eq!(before, inventory(scratch.path()));
        assert!(!config.persistence_path.as_ref().unwrap().exists());
        assert!(
            !config
                .filesystem
                .as_ref()
                .unwrap()
                .root_directory
                .join("37")
                .exists()
        );
    }
    let disabled_effects = RuntimeConfig {
        max_effects: 0,
        max_effect_bytes: 0,
        ..config
    };
    validate_driver_admission(&package(&source, ""), &disabled_effects).unwrap();
    assert_eq!(before, inventory(scratch.path()));
}

#[test]
fn scalar_property_and_network_errors_fail_before_any_driver_side_effect() {
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let driver = package(&format!("error('{SOURCE_MARKER}')"), "");
    let mut invalid = vec![
        RuntimeConfig {
            device_id: 0,
            ..config.clone()
        },
        RuntimeConfig {
            instruction_limit: 999,
            ..config.clone()
        },
        RuntimeConfig {
            memory_limit_bytes: (1 << 20) - 1,
            ..config.clone()
        },
        RuntimeConfig {
            property_overrides: BTreeMap::from([("Absent property".into(), "value".into())]),
            ..config.clone()
        },
    ];
    for network in [
        NetworkConfig {
            connect_timeout_ms: 0,
            ..Default::default()
        },
        NetworkConfig {
            connect_timeout_ms: 5001,
            ..Default::default()
        },
        NetworkConfig {
            max_connections: 0,
            ..Default::default()
        },
        NetworkConfig {
            max_pending_bytes: 0,
            ..Default::default()
        },
        NetworkConfig {
            max_callback_bytes: 0,
            ..Default::default()
        },
        NetworkConfig {
            max_callbacks_per_poll: 0,
            ..Default::default()
        },
        NetworkConfig {
            max_servers: 0,
            ..Default::default()
        },
        NetworkConfig {
            max_server_clients: 0,
            ..Default::default()
        },
        NetworkConfig {
            allowed_endpoints: vec!["127.0.0.1:0".parse().unwrap()],
            ..Default::default()
        },
        NetworkConfig {
            allowed_endpoints: vec!["0.0.0.0:80".parse().unwrap()],
            ..Default::default()
        },
        NetworkConfig {
            allowed_listeners: vec!["224.0.0.1:80".parse().unwrap()],
            ..Default::default()
        },
    ] {
        invalid.push(RuntimeConfig {
            network: Some(network),
            ..config.clone()
        });
    }
    let before = inventory(scratch.path());
    for candidate in invalid {
        let error = validate_driver_admission(&driver, &candidate).unwrap_err();
        assert_redacted(error, &format!("error('{SOURCE_MARKER}')"));
        assert_eq!(before, inventory(scratch.path()));
    }
}

#[test]
fn storage_and_module_admission_is_read_only_and_refuses_unusable_paths() {
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let driver = package("error('must never run')", "");
    let file = private_file(scratch.path(), "ordinary-file", b"retain these bytes");
    let mut invalid = vec![
        RuntimeConfig {
            persistence_path: Some(scratch.path().join("absent-parent/values.sqlite")),
            ..config.clone()
        },
        RuntimeConfig {
            persistence_database: Some(file.clone()),
            ..config.clone()
        },
        RuntimeConfig {
            persistence_path: None,
            persistence_database: Some(scratch.path().join("missing-native.db")),
            ..config.clone()
        },
        RuntimeConfig {
            builtin_module_directories: vec![scratch.path().join("absent-modules")],
            ..config.clone()
        },
        RuntimeConfig {
            builtin_module_directories: vec![file.clone()],
            ..config.clone()
        },
        RuntimeConfig {
            builtin_module_directories: vec![scratch.path().join("modules"); 17],
            ..config.clone()
        },
    ];
    for filesystem in [
        DriverFilesystemConfig {
            root_directory: scratch.path().join("missing-files"),
            ..Default::default()
        },
        DriverFilesystemConfig {
            root_directory: file,
            ..Default::default()
        },
        DriverFilesystemConfig {
            max_file_bytes: 0,
            ..config.filesystem.clone().unwrap()
        },
        DriverFilesystemConfig {
            max_io_bytes: 0,
            ..config.filesystem.clone().unwrap()
        },
        DriverFilesystemConfig {
            max_open_handles: 0,
            ..config.filesystem.clone().unwrap()
        },
    ] {
        invalid.push(RuntimeConfig {
            filesystem: Some(filesystem),
            ..config.clone()
        });
    }
    let before = inventory(scratch.path());
    for candidate in invalid {
        assert!(validate_driver_admission(&driver, &candidate).is_err());
        assert_eq!(before, inventory(scratch.path()));
    }
    let no_script = DriverPackage::from_xml(
        "<devicedata><config/></devicedata>",
        PackageLimits::default(),
    )
    .unwrap();
    assert!(validate_driver_admission(&no_script, &config).is_err());
    assert_eq!(before, inventory(scratch.path()));
}

#[cfg(unix)]
#[test]
fn sandbox_symlinks_and_non_directory_device_paths_are_rejected_without_mutation() {
    use std::os::unix::fs::symlink;
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let driver = package("error('must never run')", "");
    let real = scratch.path().join("files");
    let alias = scratch.path().join("files-alias");
    symlink(&real, &alias).unwrap();
    let candidate = RuntimeConfig {
        filesystem: Some(DriverFilesystemConfig {
            root_directory: alias,
            ..Default::default()
        }),
        ..config.clone()
    };
    let before = inventory(scratch.path());
    assert!(validate_driver_admission(&driver, &candidate).is_err());
    assert_eq!(before, inventory(scratch.path()));

    let device = real.join("37");
    symlink(scratch.path().join("modules"), &device).unwrap();
    let before = inventory(scratch.path());
    assert!(validate_driver_admission(&driver, &config).is_err());
    assert_eq!(before, inventory(scratch.path()));
    fs::remove_file(&device).unwrap();
    fs::write(&device, b"retain device path").unwrap();
    let before = inventory(scratch.path());
    assert!(validate_driver_admission(&driver, &config).is_err());
    assert_eq!(before, inventory(scratch.path()));

    let module_alias = scratch.path().join("modules-alias");
    symlink(scratch.path().join("modules"), &module_alias).unwrap();
    let modules_only = RuntimeConfig {
        builtin_module_directories: vec![module_alias],
        filesystem: None,
        ..config
    };
    let before = inventory(scratch.path());
    validate_driver_admission(&driver, &modules_only).unwrap();
    assert_eq!(before, inventory(scratch.path()));
}

#[test]
fn scheme_one_decrypts_for_admission_without_executing_or_disclosing_source() {
    let scratch = TempDir::new().unwrap();
    let mut config = valid_config(scratch.path());
    let key = [0x3c; 32];
    let source =
        format!("C4:PersistSetValue('should-not-be-created','value');error('{SOURCE_MARKER}')");
    let encrypted = LegacyAesCodec::from_key_bytes(&key)
        .unwrap()
        .encrypt(source.as_bytes(), 1 << 20)
        .unwrap();
    let driver = package(&encrypted, "encryption=\"1\"");
    let key_path = private_file(scratch.path(), "legacy.key", &key);
    config.encryption = Some(EncryptedDriverCredentials {
        legacy_aes_key_path: Some(key_path.clone()),
        ..Default::default()
    });
    let before = inventory(scratch.path());
    validate_driver_admission(&driver, &config).unwrap();
    assert_eq!(before, inventory(scratch.path()));
    assert!(!config.persistence_path.as_ref().unwrap().exists());

    for encryption in [
        None,
        Some(EncryptedDriverCredentials::default()),
        Some(EncryptedDriverCredentials {
            legacy_aes_key_path: Some(scratch.path().join("absent.key")),
            ..Default::default()
        }),
        Some(EncryptedDriverCredentials {
            legacy_aes_key_path: Some(scratch.path().join("modules")),
            ..Default::default()
        }),
    ] {
        let candidate = RuntimeConfig {
            encryption,
            ..config.clone()
        };
        assert_redacted(
            validate_driver_admission(&driver, &candidate).unwrap_err(),
            &source,
        );
        assert_eq!(before, inventory(scratch.path()));
    }
    for invalid_size in [0, 31, 33] {
        fs::write(&key_path, vec![0x3c; invalid_size]).unwrap();
        let before = inventory(scratch.path());
        assert_redacted(
            validate_driver_admission(&driver, &config).unwrap_err(),
            &source,
        );
        assert_eq!(before, inventory(scratch.path()));
    }
    fs::write(&key_path, key).unwrap();
    let malformed = package(&format!("%%%{SOURCE_MARKER}%%%"), "encryption=\"1\"");
    let before = inventory(scratch.path());
    assert_redacted(
        validate_driver_admission(&malformed, &config).unwrap_err(),
        &source,
    );
    assert_eq!(before, inventory(scratch.path()));
}

#[test]
fn scheme_two_admission_uses_private_recipient_files_without_a_vm_or_source_diagnostics() {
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
    let scratch = TempDir::new().unwrap();
    let mut config = valid_config(scratch.path());
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "admission synthetic recipient")
        .unwrap();
    let name = name.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_version(2).unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    certificate
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    certificate
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    let certificate = certificate.build();
    let recipient = Pkcs12::builder()
        .name("admission")
        .pkey(&key)
        .cert(&certificate)
        .build2("synthetic-password")
        .unwrap()
        .to_der()
        .unwrap();
    let mut recipients = Stack::new().unwrap();
    let ca_path = private_file(
        scratch.path(),
        "network-ca.pem",
        &certificate.to_pem().unwrap(),
    );
    config.network.as_mut().unwrap().tls_ca_file = Some(ca_path);
    recipients.push(certificate).unwrap();
    let source = format!("C4:CreateServer(0);error('{SOURCE_MARKER}')");
    let payload = Pkcs7::encrypt(
        &recipients,
        source.as_bytes(),
        Cipher::aes_256_cbc(),
        Pkcs7Flags::BINARY,
    )
    .unwrap()
    .to_der()
    .unwrap();
    let mut driver = DriverPackage::from_xml("<devicedata><config><properties><property><name>Status</name><default>Idle</default></property></properties><script encryption=\"2\" file=\"driver.lua\"/></config></devicedata>",PackageLimits::default()).unwrap();
    driver
        .resources
        .insert("driver.lua.encrypted".into(), payload);
    let password_path = private_file(
        scratch.path(),
        "recipient-password.bin",
        b"synthetic-password",
    );
    config.encryption = Some(EncryptedDriverCredentials {
        pkcs12_path: Some(private_file(scratch.path(), "recipient.p12", &recipient)),
        pkcs12_password_path: Some(password_path.clone()),
        ..Default::default()
    });
    let before = inventory(scratch.path());
    validate_driver_admission(&driver, &config).unwrap();
    assert_eq!(before, inventory(scratch.path()));
    fs::write(password_path, b"incorrect-password").unwrap();
    let before = inventory(scratch.path());
    assert_redacted(
        validate_driver_admission(&driver, &config).unwrap_err(),
        &source,
    );
    assert_eq!(before, inventory(scratch.path()));
    assert!(!config.persistence_path.as_ref().unwrap().exists());
}

#[test]
fn supplied_tls_and_credential_files_are_validated_even_for_plaintext_entries() {
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let driver = package(&format!("error('{SOURCE_MARKER}')"), "");
    let malformed_ca = private_file(
        scratch.path(),
        "malformed-ca.pem",
        format!("-----BEGIN CERTIFICATE-----\n{SOURCE_MARKER}\n-----END CERTIFICATE-----")
            .as_bytes(),
    );
    let empty_ca = private_file(scratch.path(), "empty-ca.pem", b"");
    let oversized_ca = private_file(
        scratch.path(),
        "oversized-ca.pem",
        &vec![b'x'; (4 << 20) + 1],
    );
    let key = private_file(scratch.path(), "wrong-size.key", &[7; 31]);
    let invalid_recipient = private_file(
        scratch.path(),
        "invalid-recipient.p12",
        b"not a PKCS12 container",
    );
    let before = inventory(scratch.path());
    for ca in [
        malformed_ca,
        empty_ca,
        oversized_ca,
        scratch.path().join("modules"),
        scratch.path().join("absent-ca.pem"),
    ] {
        let candidate = RuntimeConfig {
            network: Some(NetworkConfig {
                tls_ca_file: Some(ca),
                ..config.network.clone().unwrap()
            }),
            ..config.clone()
        };
        assert_redacted(
            validate_driver_admission(&driver, &candidate).unwrap_err(),
            &format!("error('{SOURCE_MARKER}')"),
        );
        assert_eq!(before, inventory(scratch.path()));
    }
    for encryption in [
        EncryptedDriverCredentials {
            legacy_aes_key_path: Some(key),
            ..Default::default()
        },
        EncryptedDriverCredentials {
            pkcs12_path: Some(invalid_recipient),
            ..Default::default()
        },
    ] {
        let candidate = RuntimeConfig {
            encryption: Some(encryption),
            ..config.clone()
        };
        assert_redacted(
            validate_driver_admission(&driver, &candidate).unwrap_err(),
            &format!("error('{SOURCE_MARKER}')"),
        );
        assert_eq!(before, inventory(scratch.path()));
    }
}

#[cfg(unix)]
#[test]
fn credential_and_tls_fifos_are_rejected_without_blocking_or_opening_a_vm() {
    use std::os::unix::fs::FileTypeExt;
    use std::{sync::mpsc, thread, time::Duration};
    let scratch = TempDir::new().unwrap();
    let config = valid_config(scratch.path());
    let fifo = scratch.path().join("credential.fifo");
    #[cfg(target_vendor = "apple")]
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .args(["-m", "600"])
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    #[cfg(not(target_vendor = "apple"))]
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::Mode::from_raw_mode(0o600),
    )
    .unwrap();
    let driver = package("error('must never run')", "");
    for candidate in [
        RuntimeConfig {
            encryption: Some(EncryptedDriverCredentials {
                legacy_aes_key_path: Some(fifo.clone()),
                ..Default::default()
            }),
            ..config.clone()
        },
        RuntimeConfig {
            network: Some(NetworkConfig {
                tls_ca_file: Some(fifo.clone()),
                ..config.network.clone().unwrap()
            }),
            ..config.clone()
        },
    ] {
        let (send, receive) = mpsc::channel();
        let driver = driver.clone();
        let worker = thread::spawn(move || {
            send.send(validate_driver_admission(&driver, &candidate))
                .unwrap()
        });
        assert!(
            receive
                .recv_timeout(Duration::from_secs(2))
                .expect("admission blocked on FIFO")
                .is_err()
        );
        worker.join().unwrap();
    }
    assert!(!config.persistence_path.as_ref().unwrap().exists());
    assert!(
        !config
            .filesystem
            .as_ref()
            .unwrap()
            .root_directory
            .join("37")
            .exists()
    );
    assert!(fs::symlink_metadata(fifo).unwrap().file_type().is_fifo());
}
