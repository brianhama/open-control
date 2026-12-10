use c4_drivers::{
    DriverPackage, DriverRuntime, EncryptedDriverCredentials, PackageLimits, RuntimeConfig,
    SupervisedDriver, WorkerLimits,
};
use rusqlite::Connection;
use std::path::Path;

fn fixture(path: &Path) {
    Connection::open(path).unwrap().execute_batch("CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,future BLOB DEFAULT X'ABCD',UNIQUE(item_id,name)); CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name)); INSERT INTO item_state(item_id,name,value) VALUES(42,'[:default:]','<Synthetic/>'),(43,'other-device','untouched');").unwrap();
}

#[test]
fn native_single_get_preserves_sqlite_text_conversion_and_null_empty_return() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    fixture(&db);
    Connection::open(&db).unwrap().execute_batch("INSERT INTO item_state(item_id,name,value) VALUES(42,'null',NULL),(42,'number',42.125),(42,'blob',X'610062');").unwrap();
    let package = DriverPackage::from_xml(
        &package(
            r#"
        function OnDriverLateInit()
            assert(select('#',C4:PersistGetValue('null'))==0)
            assert(C4:PersistGetValue('number')=='42.125')
            assert(C4:PersistGetValue('blob')=='a')
        end
    "#,
        ),
        PackageLimits::default(),
    )
    .unwrap();
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            device_id: 42,
            persistence_database: Some(db),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
}

fn package(source: &str) -> String {
    format!("<devicedata><config><script><![CDATA[{source}]]></script></config></devicedata>")
}

#[test]
fn native_json_storage_round_trips_survive_worker_restart_and_clear_preserves_default() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    fixture(&db);
    let driver = directory.path().join("persist.c4i");
    std::fs::write(
        &driver,
        package(
            r#"
        function ExecuteCommand(command)
            if command == 'WRITE' then
                assert(select('#',C4:PersistGetValue('missing')) == 0)
                assert(select('#',C4:PersistSetValue('text', 'alpha')) == 0)
                C4:PersistSetValue('text', 'beta')
                C4:PersistSetValue('number',42.125)
                C4:PersistSetValue('boolean',false)
                C4:PersistSetValue('table',{[1]='one', nested={answer=42}, flag=true})
                C4:PersistSetValue('binary','a'..string.char(0)..'b'..string.char(255))
                C4:PersistSetValue('empty','')
            elseif command == 'READ' then
                assert(C4:PersistGetValue('text') == 'beta')
                assert(C4:PersistGetValue('number') == 42.125)
                assert(C4:PersistGetValue('boolean') == false)
                local t=C4:PersistGetValue('table')
                assert(t[1]=='one' and t.nested.answer==42 and t.flag==true)
                assert(C4:PersistGetValue('binary') == 'a')
                assert(select('#', C4:PersistGetValue('empty')) == 0)
                local all=C4:PersistGetValues()
                assert(all.empty=='' and all.text=='beta' and all['[:default:]']=='<Synthetic/>')
                C4:PersistDeleteValue('missing')
                C4:PersistDeleteValue('text')
                assert(select('#',C4:PersistGetValue('text')) == 0)
                C4:PersistDeleteAll()
                local final=C4:PersistGetValues()
                assert(final['[:default:]']=='<Synthetic/>' and final.number==nil)
            end
        end
    "#,
        ),
    )
    .unwrap();
    let config = RuntimeConfig {
        device_id: 42,
        persistence_database: Some(db.clone()),
        ..Default::default()
    };
    let worker = env!("CARGO_BIN_EXE_c4-driver-worker");
    let (mut first, load) =
        SupervisedDriver::spawn(worker, &driver, config.clone(), WorkerLimits::default()).unwrap();
    assert!(load.ok);
    assert!(
        first
            .execute_command("WRITE", Default::default())
            .unwrap()
            .ok
    );
    drop(first);
    let sql = Connection::open(&db).unwrap();
    assert_eq!(
        sql.query_row(
            "SELECT value FROM item_state WHERE item_id=42 AND name='number'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        r#"{":number:":42.125}"#
    );
    assert_eq!(
        sql.query_row(
            "SELECT value FROM item_state WHERE item_id=42 AND name='boolean'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        r#"{":boolean:":false}"#
    );
    assert_eq!(
        sql.query_row(
            "SELECT hex(value) FROM item_state WHERE item_id=42 AND name='binary'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "61"
    );
    drop(sql);
    let (mut second, load) =
        SupervisedDriver::spawn(worker, &driver, config, WorkerLimits::default()).unwrap();
    assert!(load.ok);
    assert!(
        second
            .execute_command("READ", Default::default())
            .unwrap()
            .ok
    );
    drop(second);
    let sql = Connection::open(&db).unwrap();
    assert_eq!(
        sql.query_row(
            "SELECT COUNT(*) FROM item_state WHERE item_id=42",
            [],
            |r| r.get::<_, u32>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        sql.query_row("SELECT value FROM item_state WHERE item_id=43", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "untouched"
    );
}

#[test]
fn native_encrypted_persistence_uses_real_codec_and_private_explicit_credentials() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    fixture(&db);
    let key = directory.path().join("key.bin");
    std::fs::write(&key, [0x5a; 32]).unwrap();
    let xml = package(
        r#"
        function OnDriverLateInit()
            C4:PersistSetValue('encrypted',{value='synthetic',array={1,2}},true)
            local t=C4:PersistGetValue('encrypted',true)
            assert(t.value=='synthetic' and t.array[2]==2)
            C4:PersistSetValue('encoded-empty','',true)
            assert(select('#',C4:PersistGetValue('encoded-empty',true))==0)
        end
    "#,
    );
    let package = DriverPackage::from_xml(&xml, PackageLimits::default()).unwrap();
    let config = RuntimeConfig {
        device_id: 42,
        persistence_database: Some(db.clone()),
        encryption: Some(EncryptedDriverCredentials {
            legacy_aes_key_path: Some(key),
            ..Default::default()
        }),
        ..Default::default()
    };
    let runtime = DriverRuntime::new(&package, config).unwrap();
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
    let raw: Vec<u8> = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT CAST(value AS BLOB) FROM item_state WHERE item_id=42 AND name='encrypted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!raw.windows(b"synthetic".len()).any(|w| w == b"synthetic"));
    assert!(!raw.ends_with(b"\n"));
    let codec = c4_crypto::LegacyAesCodec::from_key_bytes(&[0x5a; 32]).unwrap();
    let decoded = codec.decrypt(&raw, 4096).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(json["array"][":index:2"], 2);
    assert_eq!(
        raw,
        codec
            .encrypt(&decoded, 4096)
            .unwrap()
            .trim_ascii()
            .as_bytes()
    );
}

#[test]
fn native_persistence_rejects_ambiguous_config_nil_and_unbounded_values() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    fixture(&db);
    let package = DriverPackage::from_xml(
        &package("function OnDriverLateInit() C4:PersistSetValue('nil',nil) end; function ExecuteCommand() C4:PersistSetValue('large',string.rep('x',300)) end"),
        PackageLimits::default(),
    )
    .unwrap();
    let mut config = RuntimeConfig {
        device_id: 42,
        persistence_database: Some(db.clone()),
        max_effect_bytes: 256,
        ..Default::default()
    };
    let runtime = DriverRuntime::new(&package, config.clone()).unwrap();
    assert!(
        runtime
            .lifecycle("OnDriverLateInit")
            .unwrap_err()
            .to_string()
            .contains("unsupported type: nil")
    );
    assert!(
        runtime
            .execute_command("LIMIT", &Default::default())
            .is_err()
    );
    assert_eq!(
        Connection::open(&db)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM item_state WHERE item_id=42",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        1
    );
    config.persistence_path = Some(directory.path().join("other.db"));
    assert!(DriverRuntime::new(&package, config).is_err());
}

#[test]
fn native_reads_apply_sql_string_boundary_and_json_fallback_without_changing_storage() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    fixture(&db);
    let sql = Connection::open(&db).unwrap();
    sql.execute_batch("INSERT INTO item_state(item_id,name,value) VALUES(42,'binary',CAST(X'6100FF62' AS TEXT)),(42,'jsonlike','{\"x\":3}'),(42,'malformed','{bad}'),(42,'whitespace','  [1,2]');").unwrap();
    drop(sql);
    let package = DriverPackage::from_xml(
        &package(
            r#"
        function OnDriverLateInit()
            assert(C4:PersistGetValue('binary')=='a')
            assert(C4:PersistGetValues().binary=='a')
            assert(C4:PersistGetValue('jsonlike').x==3)
            assert(C4:PersistGetValue('malformed')=='{bad}')
            local array=C4:PersistGetValue('whitespace'); assert(array[1]==1 and array[2]==2)
        end
    "#,
        ),
        PackageLimits::default(),
    )
    .unwrap();
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            device_id: 42,
            persistence_database: Some(db.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
    assert_eq!(
        Connection::open(&db)
            .unwrap()
            .query_row(
                "SELECT hex(CAST(value AS BLOB)) FROM item_state WHERE name='binary'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "6100FF62"
    );
}
