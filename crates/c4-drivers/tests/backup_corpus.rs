use c4_drivers::{DriverPackage, DriverRuntime, PackageLimits, RuntimeConfig, Script};

#[test]
#[ignore = "requires C4_BACKUP_ROOT pointing at the original controller backup"]
fn loads_original_c4i_c4z_and_classifies_encrypted_script() {
    let root =
        std::path::PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"));
    let relay = DriverPackage::load(
        root.join("deb/opt/control4/var/drivers/c4i/relaysingle_doorlock_c4.c4i"),
        PackageLimits::default(),
    )
    .unwrap();
    assert_eq!(relay.metadata.name.as_deref(), Some("Door Lock"));
    assert!(matches!(relay.script, Script::None));
    let altinex = DriverPackage::load(
        root.join("deb/opt/control4/var/drivers/c4i/avswitch_232_altinex.c4i"),
        PackageLimits::default(),
    )
    .unwrap();
    assert!(matches!(altinex.script, Script::Embedded(_)));
    let camera = DriverPackage::load(
        root.join("device/www/c4z/camera_dw_ip_http_Axis_Generic_Fixed_with_H264.c4z"),
        PackageLimits::default(),
    )
    .unwrap();
    assert_eq!(camera.metadata.name.as_deref(), Some("H264 Generic Camera"));
    assert_eq!(camera.metadata.proxies[0].binding_id, Some(5001));
    assert!(camera.script_source().is_some());

    let runtime = DriverRuntime::new(&camera, RuntimeConfig::default()).unwrap();
    // DestroyServer is now implemented, so this actual initialization callback
    // completes under the default profile. The profile grants no network
    // endpoints/listeners; callback completion does not qualify camera I/O.
    assert!(runtime.lifecycle("OnDriverInit").unwrap());
    let august =
        DriverPackage::load(root.join("s/augustlock.c4z"), PackageLimits::default()).unwrap();
    assert!(matches!(august.script, Script::Encrypted { ref scheme, .. } if scheme == "2"));
}

#[test]
#[ignore = "requires C4_BACKUP_ROOT pointing at the original controller backup"]
fn executes_original_lg_app_driver_in_supervised_worker() {
    use c4_drivers::{HostEffect, SupervisedDriver, WorkerLimits, WorkerRequest};
    use std::collections::BTreeMap;
    let root =
        std::path::PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"));
    let (mut worker, loaded) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        root.join("device/www/c4z/lg_amazon.c4z"),
        RuntimeConfig::default(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(loaded.ok, "{:?}", loaded.error);
    let initialized = worker.lifecycle("OnDriverLateInit").unwrap();
    assert!(initialized.ok, "{:?}", initialized.error);
    assert_eq!(
        initialized
            .effects
            .iter()
            .filter(|effect| matches!(effect, HostEffect::VariableAdded { .. }))
            .count(),
        2
    );
    assert!(
        worker
            .execute_command("SET_ID", BTreeMap::from([("ID".into(), "4321".into())]))
            .unwrap()
            .ok
    );
    let received = worker
        .request(WorkerRequest::ReceivedFromProxy {
            binding_id: 5001,
            command: "PLAY".into(),
            params: BTreeMap::new(),
        })
        .unwrap();
    assert!(received.ok, "{:?}", received.error);
    assert!(received.effects.iter().any(|effect|matches!(effect,HostEffect::SendToDevice{device_id:4321,command,params} if command=="PASSTHROUGH" && params["COMMAND"]=="PLAY")));
    assert!(!received.effects_delivered_to_devices);
}

#[test]
#[ignore = "requires original backup and C4_PRIVATE_CREDENTIALS; never emits decrypted driver source"]
fn executes_original_legacy_encrypted_driver_in_supervised_worker() {
    use c4_drivers::{EncryptedDriverCredentials, SupervisedDriver, WorkerLimits, WorkerRequest};
    use std::{collections::BTreeMap, path::PathBuf};
    let backup = PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"));
    let private = PathBuf::from(
        std::env::var_os("C4_PRIVATE_CREDENTIALS").expect("set C4_PRIVATE_CREDENTIALS"),
    );
    let config = RuntimeConfig {
        encryption: Some(EncryptedDriverCredentials {
            legacy_aes_key_path: Some(private.join("legacy-aes.key")),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (mut worker, loaded) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        backup.join("deb/opt/control4/var/drivers/c4i/blind_cardaccess_two_wire.c4i"),
        config,
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(loaded.ok, "{:?}", loaded.error);
    let response = worker
        .request(WorkerRequest::ReceivedFromProxy {
            binding_id: 5001,
            command: "UP".into(),
            params: BTreeMap::new(),
        })
        .unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(response.callback_invoked, Some(true));
    assert!(
        response
            .effects
            .iter()
            .any(|effect| matches!(effect, c4_drivers::HostEffect::SendToProxy { .. })),
        "encrypted UP handler must produce a real outbound request"
    );
    let destroyed = worker.lifecycle("OnDriverDestroyed").unwrap();
    assert!(destroyed.ok, "{:?}", destroyed.error);
    assert_eq!(destroyed.callback_invoked, Some(true));
    assert!(!response.effects_delivered_to_devices);
}

#[test]
#[ignore = "requires original backup; copies the original global JSON library only to private temporary storage"]
fn executes_original_global_json_library_through_configured_directory() {
    use c4_drivers::{HostEffect, SupervisedDriver, WorkerLimits};
    use std::{fs, path::PathBuf};
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = PathBuf::from(std::env::var_os("C4_BACKUP_ROOT").expect("set C4_BACKUP_ROOT"));
    let scratch =
        Scratch(std::env::temp_dir().join(format!("c4-original-json-{}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let library = scratch.0.join("lua");
    fs::create_dir(&library).unwrap();
    fs::copy(
        root.join("deb/control4/drivers/lua/json.lua"),
        library.join("json.lua"),
    )
    .unwrap();
    let package = scratch.0.join("synthetic.c4i");
    fs::write(
        &package,
        r#"<devicedata><config><script><![CDATA[
        local JSON=require('json');assert(type(JSON)=='table')
        assert(JSON:decode('{"x":1}').x==1)
        local value=JSON:decode(JSON:encode({flag=true,items={'one','two'}}))
        assert(value.flag==true and value.items[2]=='two')
        function OnDriverInit() C4:DebugLog('original JSON library executed') end
    ]]></script></config></devicedata>"#,
    )
    .unwrap();
    let (mut worker, loaded) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        package,
        RuntimeConfig {
            builtin_module_directories: vec![library],
            ..Default::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(loaded.ok, "{:?}", loaded.error);
    let initialized = worker.lifecycle("OnDriverInit").unwrap();
    assert!(initialized.ok);
    assert_eq!(
        initialized.effects,
        vec![HostEffect::DebugLog {
            message: "original JSON library executed".into()
        }]
    );
}
