#![cfg(unix)]
use c4_drivers::{
    DriverRouter, EncryptedDriverCredentials, HostEffect, JitSetupFailure, RuntimeConfig,
    SupervisedDriver, WorkerError, WorkerLimits, WorkerRequest, WorkerResponse,
};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

const PUC: &str = env!("CARGO_BIN_EXE_c4-driver-worker");

fn package(directory: &Path, name: &str, source: &str, jit: bool) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("<devicedata><control>lua_gen</control><config><script jit='{jit}'><![CDATA[{source}]]></script></config></devicedata>")).unwrap();
    path
}

fn setup_failure(reason: JitSetupFailure) -> WorkerResponse {
    WorkerResponse {
        ok: false,
        callback_invoked: None,
        timer_expirations: None,
        effects: vec![],
        error: Some("synthetic pre-source VM setup failure".into()),
        partial_effects_available: false,
        effects_delivered_to_devices: false,
        jit_setup_failure: Some(reason),
        jit_fallback: None,
    }
}

// A deterministic protocol peer represents the otherwise nondeterministic
// allocator/engine setup failure. The supervisor, process teardown, fallback
// PUC worker and source execution are real; no production failure switch exists.
fn failing_peer(directory: &Path, response: &WorkerResponse) -> PathBuf {
    peer_frames(directory, &[serde_json::to_value(response).unwrap()])
}

fn peer_frames(directory: &Path, values: &[serde_json::Value]) -> PathBuf {
    let mut frames = vec![];
    for value in values {
        let bytes = serde_json::to_vec(value).unwrap();
        frames.extend((bytes.len() as u32).to_le_bytes());
        frames.extend(bytes);
    }
    let escaped: String = frames
        .into_iter()
        .map(|byte| format!("\\{byte:03o}"))
        .collect();
    let path = directory.join("synthetic-jit-worker.sh");
    std::fs::write(&path, format!("#!/bin/sh\nprintf '%s' \"$$\" > '{}'/failed.pid\nprintf '{escaped}'\n/bin/cat >/dev/null\n", directory.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[test]
fn router_never_retries_a_contradictory_setup_claim_after_routed_work() {
    let directory = tempfile::tempdir().unwrap();
    let receiver = package(
        directory.path(),
        "receiver.c4i",
        "count=0; function ExecuteCommand(c) if c=='COUNT' then count=count+1 else C4:DebugLog(tostring(count)) end end",
        false,
    );
    let peer = peer_frames(
        directory.path(),
        &[
            serde_json::json!({"host_call":{"call_id":1,"device_id":2,"command":"COUNT","params":{},"effects":[]}}),
            serde_json::to_value(setup_failure(JitSetupFailure::VmInitialization)).unwrap(),
        ],
    );
    let mut router = DriverRouter::default();
    assert!(
        router
            .spawn(
                2,
                PUC,
                receiver,
                RuntimeConfig::default(),
                WorkerLimits::default()
            )
            .unwrap()
            .ok
    );
    let response = router
        .spawn_with_jit_fallback(
            1,
            peer,
            directory.path().join("must-not-launch"),
            "unused.c4i",
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
    assert!(!response.ok && response.jit_fallback.is_none());
    assert_eq!(
        router
            .execute_command(2, "REPORT", BTreeMap::new())
            .unwrap()
            .effects,
        vec![debug("1")]
    );
    assert!(
        !router
            .take_observations()
            .iter()
            .any(|entry| entry.operation == "load-puc-fallback")
    );
}

#[test]
fn fallback_uses_remaining_factory_deadline_instead_of_resetting_budget() {
    let directory = tempfile::tempdir().unwrap();
    let peer = failing_peer(
        directory.path(),
        &setup_failure(JitSetupFailure::VmCreation),
    );
    let text = std::fs::read_to_string(&peer).unwrap().replacen(
        "#!/bin/sh\n",
        "#!/bin/sh\nsleep 0.15\n",
        1,
    );
    std::fs::write(&peer, text).unwrap();
    let path = package(
        directory.path(),
        "busy.c4i",
        "while true do pcall(function() while true do end end) end",
        true,
    );
    let result = SupervisedDriver::spawn_with_jit_fallback(
        peer,
        PUC,
        path,
        RuntimeConfig::default(),
        WorkerLimits {
            deadline: Duration::from_millis(500),
            ..Default::default()
        },
    );
    match result {
        Err(WorkerError::Deadline { timeout_ms }) => assert!(
            timeout_ms < 400,
            "fallback reset the 500ms budget: {timeout_ms}"
        ),
        _ => panic!("expected supervised deadline after JIT setup retry"),
    }
    assert_reaped(directory.path());
}

fn assert_reaped(directory: &Path) {
    let pid: i32 = std::fs::read_to_string(directory.join("failed.pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "initial process still exists"
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

fn debug(message: &str) -> HostEffect {
    HostEffect::DebugLog {
        message: message.into(),
    }
}

#[test]
fn both_typed_pre_source_failures_use_fresh_real_puc_and_reap_first_process() {
    for reason in [
        JitSetupFailure::VmCreation,
        JitSetupFailure::VmInitialization,
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = package(
            directory.path(),
            "original.c4i",
            "assert(jit==nil); count=1; C4:DebugLog('source once'); function ExecuteCommand() C4:DebugLog(tostring(count)) end",
            true,
        );
        let original = std::fs::read(&path).unwrap();
        let peer = failing_peer(directory.path(), &setup_failure(reason));
        let (mut worker, response) = SupervisedDriver::spawn_with_jit_fallback(
            peer,
            PUC,
            &path,
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.jit_fallback, Some(reason));
        assert_eq!(response.jit_setup_failure, None);
        assert_eq!(response.effects, vec![debug("source once")]);
        assert_eq!(
            worker
                .execute_command("REPORT", BTreeMap::new())
                .unwrap()
                .effects,
            vec![debug("1")]
        );
        assert_reaped(directory.path());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        // The ordinary PUC entry point remains strict about a JIT manifest.
        let (_, strict) = SupervisedDriver::spawn(
            PUC,
            &path,
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
        assert!(!strict.ok && strict.jit_setup_failure.is_none());
    }
}

#[test]
fn router_retains_identity_and_observes_both_factory_attempts() {
    let directory = tempfile::tempdir().unwrap();
    let path = package(
        directory.path(),
        "original.c4i",
        "assert(jit==nil); C4:DebugLog('puc loaded')",
        true,
    );
    let peer = failing_peer(
        directory.path(),
        &setup_failure(JitSetupFailure::VmInitialization),
    );
    let mut router = DriverRouter::default();
    let response = router
        .spawn_with_jit_fallback(
            42,
            peer,
            PUC,
            path,
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
    assert!(response.ok);
    assert_eq!(router.ids(), vec![42]);
    assert_reaped(directory.path());
    let observations = router.take_observations();
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0].operation, "load");
    assert!(!observations[0].response.ok);
    assert_eq!(observations[1].operation, "load-puc-fallback");
    assert_eq!(
        observations[1].response.jit_fallback,
        Some(JitSetupFailure::VmInitialization)
    );
    assert_eq!(observations[1].response.effects, vec![debug("puc loaded")]);
}

#[test]
fn missing_jit_executable_is_a_known_pre_initialize_creation_failure() {
    let directory = tempfile::tempdir().unwrap();
    let path = package(
        directory.path(),
        "original.c4i",
        "assert(jit==nil); C4:DebugLog('portable')",
        true,
    );
    let (_, response) = SupervisedDriver::spawn_with_jit_fallback(
        directory.path().join("missing-jit"),
        PUC,
        &path,
        RuntimeConfig::default(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(response.ok);
    assert_eq!(response.jit_fallback, Some(JitSetupFailure::WorkerLaunch));
    assert_eq!(response.effects, vec![debug("portable")]);
}

#[test]
fn untyped_old_peer_and_contradictory_effects_never_authorize_fallback() {
    for mode in 0..4 {
        let directory = tempfile::tempdir().unwrap();
        let mut response = setup_failure(JitSetupFailure::VmInitialization);
        match mode {
            0 => {
                response.jit_setup_failure = None;
                response.error = Some("Lua VM creation failed before source".into());
            }
            1 => response.effects = vec![debug("already observable")],
            2 => response.partial_effects_available = true,
            _ => response.jit_fallback = Some(JitSetupFailure::VmCreation),
        }
        let peer = failing_peer(directory.path(), &response);
        let (_, observed) = SupervisedDriver::spawn_with_jit_fallback(
            peer,
            directory.path().join("must-not-launch"),
            "unused.c4i",
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
        assert!(!observed.ok);
        assert_eq!(observed.error, response.error);
    }
}

#[test]
fn unknown_transport_and_deadline_failures_never_retry() {
    for timeout in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let peer = directory.path().join("broken-peer.sh");
        std::fs::write(
            &peer,
            if timeout {
                "#!/bin/sh\nsleep 10\n"
            } else {
                "#!/bin/sh\nexit 0\n"
            },
        )
        .unwrap();
        std::fs::set_permissions(&peer, std::fs::Permissions::from_mode(0o700)).unwrap();
        let result = SupervisedDriver::spawn_with_jit_fallback(
            peer,
            directory.path().join("must-not-launch"),
            "unused.c4i",
            RuntimeConfig::default(),
            WorkerLimits {
                deadline: Duration::from_millis(100),
                ..Default::default()
            },
        );
        if timeout {
            assert!(matches!(result, Err(WorkerError::Deadline { .. })));
        } else {
            assert!(matches!(result, Err(WorkerError::Protocol(_))));
        }
    }
}

#[test]
fn encrypted_original_bytes_and_jit_attribute_are_unchanged_during_fallback() {
    use aes::cipher::{KeyIvInit, StreamCipher};
    use base64::Engine;
    let directory = tempfile::tempdir().unwrap();
    let key = [0x5a; 32];
    let mut counter = [0; 16];
    counter[15] = 1;
    let mut bytes = b"assert(jit==nil); C4:DebugLog('encrypted source once')".to_vec();
    ctr::Ctr128BE::<aes::Aes256>::new(&key.into(), &counter.into()).apply_keystream(&mut bytes);
    let path = directory.path().join("encrypted.c4i");
    std::fs::write(&path, format!("<devicedata><control>lua_gen</control><config><script jit='true' encryption='1'><![CDATA[{}]]></script></config></devicedata>",base64::engine::general_purpose::STANDARD.encode(bytes))).unwrap();
    let key_path = directory.path().join("synthetic.key");
    std::fs::write(&key_path, key).unwrap();
    let original = std::fs::read(&path).unwrap();
    let peer = failing_peer(
        directory.path(),
        &setup_failure(JitSetupFailure::VmCreation),
    );
    let (_, response) = SupervisedDriver::spawn_with_jit_fallback(
        peer,
        PUC,
        &path,
        RuntimeConfig {
            encryption: Some(EncryptedDriverCredentials {
                legacy_aes_key_path: Some(key_path),
                ..Default::default()
            }),
            ..Default::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(response.effects, vec![debug("encrypted source once")]);
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn pkcs7_binary_main_and_module_remain_byte_exact_during_real_puc_fallback() {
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
    use std::io::{Cursor, Write};
    let directory = tempfile::tempdir().unwrap();
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "synthetic fallback recipient")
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
    let encrypt = |source: &[u8]| {
        Pkcs7::encrypt(
            &recipients,
            source,
            Cipher::aes_256_cbc(),
            Pkcs7Flags::BINARY,
        )
        .unwrap()
        .to_der()
        .unwrap()
    };
    let main=encrypt(b"assert(jit==nil); assert(require('helpers.echo').value=='original binary module'); C4:DebugLog('pkcs7 source once')");
    let module = encrypt(b"return {value='original binary module'}");
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name,bytes) in [("driver.xml",b"<devicedata><config><script jit='true' file='driver.lua' encryption='2'/></config></devicedata>".as_slice()),("driver.lua.encrypted",main.as_slice()),("helpers/echo.lua.encrypted",module.as_slice())] { archive.start_file(name,zip::write::SimpleFileOptions::default()).unwrap();archive.write_all(bytes).unwrap(); }
    let path = directory.path().join("original.c4z");
    let original = archive.finish().unwrap().into_inner();
    std::fs::write(&path, &original).unwrap();
    let mut builder = Pkcs12::builder();
    builder.name("synthetic").pkey(&key).cert(&cert);
    let p12 = builder
        .build2("synthetic password")
        .unwrap()
        .to_der()
        .unwrap();
    let p12_path = directory.path().join("recipient.p12");
    std::fs::write(&p12_path, p12).unwrap();
    let password = directory.path().join("password.bin");
    std::fs::write(&password, b"synthetic password").unwrap();
    let peer = failing_peer(
        directory.path(),
        &setup_failure(JitSetupFailure::VmInitialization),
    );
    let (_, response) = SupervisedDriver::spawn_with_jit_fallback(
        peer,
        PUC,
        &path,
        RuntimeConfig {
            encryption: Some(EncryptedDriverCredentials {
                pkcs12_path: Some(p12_path),
                pkcs12_password_path: Some(password),
                ..Default::default()
            }),
            ..Default::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(response.effects, vec![debug("pkcs7 source once")]);
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
#[ignore = "requires a separately built JIT worker selected by C4_TEST_JIT_WORKER"]
fn actual_jit_source_and_callback_failures_do_not_repeat_routed_side_effects() {
    let jit =
        std::env::var_os("C4_TEST_JIT_WORKER").expect("select the separately built JIT worker");
    for callback in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let receiver = package(
            directory.path(),
            "receiver.c4i",
            "count=0; function ExecuteCommand(c) if c=='COUNT' then count=count+1 else C4:DebugLog(tostring(count)) end end",
            false,
        );
        let body = "C4:SendToDevice(2,'COUNT',{}); error('Lua VM initialization failed: deceptive driver text')";
        let source = if callback {
            format!("assert(type(jit)=='table'); function OnDriverInit() {body} end")
        } else {
            format!("assert(type(jit)=='table'); {body}")
        };
        let sender = package(directory.path(), "sender.c4i", &source, true);
        let mut router = DriverRouter::default();
        assert!(
            router
                .spawn(
                    2,
                    PUC,
                    receiver,
                    RuntimeConfig::default(),
                    WorkerLimits::default()
                )
                .unwrap()
                .ok
        );
        let loaded = router
            .spawn_with_jit_fallback(
                1,
                &jit,
                directory.path().join("must-not-launch"),
                sender,
                RuntimeConfig::default(),
                WorkerLimits::default(),
            )
            .unwrap();
        if callback {
            assert!(loaded.ok && loaded.jit_fallback.is_none());
            let failed = router.lifecycle(1, "OnDriverInit").unwrap();
            assert!(!failed.ok && failed.partial_effects_available);
            assert!(failed.jit_setup_failure.is_none() && failed.jit_fallback.is_none());
        } else {
            assert!(
                !loaded.ok && loaded.jit_setup_failure.is_none() && loaded.jit_fallback.is_none()
            );
        }
        let report = router
            .execute_command(2, "REPORT", BTreeMap::new())
            .unwrap();
        assert_eq!(report.effects, vec![debug("1")]);
        assert!(
            !router
                .take_observations()
                .iter()
                .any(|entry| entry.operation == "load-puc-fallback")
        );
    }
}

#[test]
#[ignore = "requires a separately built JIT worker selected by C4_TEST_JIT_WORKER"]
fn actual_jit_syntax_decryption_and_host_config_errors_never_retry() {
    let jit =
        std::env::var_os("C4_TEST_JIT_WORKER").expect("select the separately built JIT worker");
    let directory = tempfile::tempdir().unwrap();
    for (name, source, config) in [
        (
            "syntax.c4i",
            "this is invalid Lua syntax",
            RuntimeConfig::default(),
        ),
        (
            "config.c4i",
            "error('source must not run')",
            RuntimeConfig {
                property_overrides: BTreeMap::from([("unknown".into(), "value".into())]),
                ..Default::default()
            },
        ),
    ] {
        let path = package(directory.path(), name, source, true);
        let (_, response) = SupervisedDriver::spawn_with_jit_fallback(
            &jit,
            directory.path().join("must-not-launch"),
            path,
            config,
            WorkerLimits::default(),
        )
        .unwrap();
        assert!(
            !response.ok && response.jit_setup_failure.is_none() && response.jit_fallback.is_none()
        );
    }
    let path = directory.path().join("encrypted.c4i");
    std::fs::write(&path,"<devicedata><config><script jit='true' encryption='1'>invalid ciphertext</script></config></devicedata>").unwrap();
    let (_, response) = SupervisedDriver::spawn_with_jit_fallback(
        &jit,
        directory.path().join("must-not-launch"),
        path,
        RuntimeConfig::default(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(
        !response.ok && response.jit_setup_failure.is_none() && response.jit_fallback.is_none()
    );
    let path = package(
        directory.path(),
        "wrong-profile.c4i",
        "error('source must not execute')",
        true,
    );
    let mut wrong_profile = SupervisedDriver::launch(&jit, WorkerLimits::default()).unwrap();
    let rejected = wrong_profile
        .request(WorkerRequest::InitializePucFallback {
            path,
            config: Box::new(RuntimeConfig::default()),
            reason: JitSetupFailure::VmCreation,
        })
        .unwrap();
    assert!(!rejected.ok && rejected.jit_setup_failure.is_none());
}
