use c4_drivers::catalog::{
    CatalogConfig, CatalogError, CatalogIssue, CatalogLimits, DriverCatalog, DriverImplementation,
    PlanOptions,
};
use c4_project::{DatabaseSnapshot, Item, Project, SqlValue, TableSnapshot};
use rusqlite::Connection;
use std::{collections::BTreeMap, path::Path};

fn text(value: &str) -> SqlValue {
    SqlValue::Text(value.as_bytes().to_vec())
}
fn item(id: i64, driver: Option<&str>) -> Item {
    Item {
        id,
        parent_id: 1,
        name: "private project label".into(),
        item_type: 6,
        position: id,
        driver_file: driver.map(str::to_owned),
        enabled: Some(1),
        created_datetime: None,
        modified_datetime: None,
    }
}
fn project(items: Vec<Item>) -> Project {
    Project {
        items,
        bindings: Vec::new(),
        events: Vec::new(),
        code_items: Vec::new(),
        snapshot: DatabaseSnapshot {
            user_version: 4,
            application_id: 0,
            schema: Vec::new(),
            tables: BTreeMap::from([
                (
                    "item_properties".into(),
                    TableSnapshot {
                        columns: ["id", "item_id", "name", "value"]
                            .map(str::to_owned)
                            .to_vec(),
                        rows: vec![vec![
                            SqlValue::Integer(1),
                            SqlValue::Integer(42),
                            text("config_data_file"),
                            text("lua.c4i"),
                        ]],
                    },
                ),
                (
                    "variables".into(),
                    TableSnapshot {
                        columns: [
                            "id",
                            "item_id",
                            "variable_id",
                            "name",
                            "value",
                            "type",
                            "readonly",
                            "hidden",
                            "description",
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                        rows: vec![
                            vec![
                                SqlValue::Integer(1),
                                SqlValue::Integer(42),
                                SqlValue::Integer(1001),
                                text("variable-name-secret"),
                                text("variable-value-secret"),
                                SqlValue::Integer(1),
                                SqlValue::Integer(7),
                                SqlValue::Integer(-2),
                                SqlValue::Null,
                            ],
                            vec![
                                SqlValue::Integer(2),
                                SqlValue::Integer(100001),
                                SqlValue::Integer(2),
                                text("global"),
                                text("1"),
                                SqlValue::Integer(4),
                                SqlValue::Integer(0),
                                SqlValue::Integer(0),
                                SqlValue::Null,
                            ],
                        ],
                    },
                ),
            ]),
        },
    }
}
fn lua(path: &Path) {
    std::fs::write(path,"<devicedata><control>lua_gen</control><driver>DriverWorks</driver><config><properties><property><name>Known</name><type>STRING</type><default>default-secret</default></property><property><name>Password</name><type>STRING</type><default/></property></properties><script><![CDATA[function OnDriverInit() error('catalogue must never execute this') end]]></script></config></devicedata>").unwrap();
}

#[test]
fn plans_factory_inputs_and_private_seeds_without_execution_or_public_values() {
    let dir = tempfile::tempdir().unwrap();
    let packages = dir.path().join("packages");
    let native = dir.path().join("native");
    std::fs::create_dir(&packages).unwrap();
    std::fs::create_dir(&native).unwrap();
    lua(&packages.join("lua.c4i"));
    std::fs::write(
        packages.join("native.c4i"),
        "<devicedata><control>roomdevice</control><driver>Room</driver></devicedata>",
    )
    .unwrap();
    std::fs::write(
        native.join("roomdevice.c4l"),
        b"synthetic native module candidate; never executed",
    )
    .unwrap();
    let state = dir.path().join("state.db");
    let sql = Connection::open(&state).unwrap();
    sql.execute_batch("CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(item_id,name));CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));").unwrap();
    sql.execute("INSERT INTO item_state(item_id,name,value) VALUES(42,'[:default:]',?1)",["<lua_gen_persisting><properties><property><name>Known</name><value>saved-property-secret</value></property><property><name>Password</name><value encrypted='true'>ciphertext-secret</value></property><property><name>Old</name><value>old-value-secret</value></property></properties><JSONPersistentData>{\"secret\":\"persist-data-secret\"}</JSONPersistentData><LicensedDeviceGuid>license-guid-secret</LicensedDeviceGuid></lua_gen_persisting>"]).unwrap();
    drop(sql);
    let before = std::fs::read(&state).unwrap();
    let mut data = project(vec![
        item(1, None),
        item(42, Some("lua.c4i")),
        item(43, Some("native.c4i")),
    ]);
    data.items[2].enabled = Some(0);
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![packages],
        native_roots: vec![native],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(
            &data,
            &PlanOptions {
                state_database: Some(state.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(plan.drivers.len(), 2);
    let lua = &plan.drivers[0];
    assert!(matches!(
        lua.descriptor.as_ref().unwrap().implementation,
        DriverImplementation::Lua { jit: false, .. }
    ));
    assert_eq!(lua.config_data_file.as_deref(), Some("lua.c4i"));
    assert_eq!(
        lua.property_overrides().get("Known").map(String::as_str),
        Some("saved-property-secret")
    );
    assert!(!lua.property_overrides().contains_key("Password"));
    assert_eq!(lua.saved_properties.len(), 3);
    assert!(
        lua.saved_default_state
            .as_ref()
            .unwrap()
            .starts_with(b"<lua_gen_persisting>")
    );
    assert!(lua.issues.contains(&CatalogIssue::EncryptedSavedProperty));
    assert!(lua.issues.contains(&CatalogIssue::UndeclaredSavedProperty));
    assert_eq!(lua.variables[0].readonly, 7);
    assert_eq!(lua.variables[0].hidden, -2);
    assert_eq!(plan.variables_without_driver.len(), 1);
    assert_eq!(plan.drivers[1].enabled, Some(0));
    assert!(matches!(
        plan.drivers[1].descriptor.as_ref().unwrap().implementation,
        DriverImplementation::Native { .. }
    ));
    assert_eq!(
        lua.licensed_device_guid.as_deref(),
        Some("license-guid-secret")
    );
    assert!(
        lua.persistent_json
            .as_ref()
            .unwrap()
            .contains("persist-data-secret")
    );
    let output = serde_json::to_string(&plan.summary()).unwrap();
    for secret in [
        "saved-property-secret",
        "ciphertext-secret",
        "old-value-secret",
        "default-secret",
        "variable-name-secret",
        "variable-value-secret",
        "license-guid-secret",
        "persist-data-secret",
        "private project label",
    ] {
        assert!(!output.contains(secret));
    }
    assert!(!format!("{:?}", lua.saved_properties).contains("secret"));
    assert!(!format!("{:?}", lua.variables).contains("secret"));
    assert_eq!(std::fs::read(state).unwrap(), before);
}

#[test]
fn exact_names_ambiguities_and_missing_inputs_remain_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let one = dir.path().join("one");
    let two = dir.path().join("two");
    std::fs::create_dir(&one).unwrap();
    std::fs::create_dir(&two).unwrap();
    lua(&one.join("lua.c4i"));
    lua(&two.join("lua.c4i"));
    lua(&one.join("Upper.c4i"));
    std::fs::write(one.join("encrypted.c4i"),"<devicedata><control>lua_gen</control><config><script encryption='1'>synthetic</script></config></devicedata>").unwrap();
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![one, two],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(
            &project(vec![
                item(42, Some("lua.c4i")),
                item(43, Some("upper.c4i")),
                item(44, Some("../Upper.c4i")),
                item(45, Some("encrypted.c4i")),
            ]),
            &PlanOptions::default(),
        )
        .unwrap();
    assert_eq!(plan.drivers[0].issues, vec![CatalogIssue::AmbiguousPackage]);
    assert_eq!(plan.drivers[1].issues, vec![CatalogIssue::MissingPackage]);
    assert_eq!(
        plan.drivers[2].issues,
        vec![CatalogIssue::UnsafeDriverIdentity]
    );
    assert!(
        plan.drivers[3]
            .issues
            .contains(&CatalogIssue::MissingLegacyCredential)
    );
}

#[test]
fn bounded_catalogue_rejects_descriptor_and_seed_amplification() {
    let dir = tempfile::tempdir().unwrap();
    lua(&dir.path().join("lua.c4i"));
    let config = CatalogConfig {
        package_roots: vec![dir.path().to_owned()],
        limits: CatalogLimits {
            max_descriptor_bytes: 10,
            ..Default::default()
        },
        ..Default::default()
    };
    let catalog = DriverCatalog::open(config).unwrap();
    assert!(matches!(
        catalog.plan_project(
            &project(vec![item(42, Some("lua.c4i"))]),
            &PlanOptions::default()
        ),
        Err(CatalogError::Limit("descriptor bytes"))
    ));
    let config = CatalogConfig {
        package_roots: vec![dir.path().to_owned()],
        limits: CatalogLimits {
            max_seed_bytes: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let catalog = DriverCatalog::open(config).unwrap();
    assert!(matches!(
        catalog.plan_project(
            &project(vec![item(42, Some("lua.c4i"))]),
            &PlanOptions::default()
        ),
        Err(CatalogError::Limit("seed bytes"))
    ));
}

#[cfg(unix)]
#[test]
fn catalogue_symlinks_cannot_escape_explicit_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir(&root).unwrap();
    lua(&dir.path().join("outside.c4i"));
    std::os::unix::fs::symlink(dir.path().join("outside.c4i"), root.join("alias.c4i")).unwrap();
    assert!(matches!(
        DriverCatalog::open(CatalogConfig {
            package_roots: vec![root],
            ..Default::default()
        }),
        Err(CatalogError::EscapedRoot)
    ));
}

#[test]
fn saved_pkcs7_properties_use_explicit_recipient_and_retain_original_envelope() {
    use base64::Engine;
    use c4_drivers::EncryptedDriverCredentials;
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
    let dir = tempfile::tempdir().unwrap();
    lua(&dir.path().join("lua.c4i"));
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "Synthetic catalogue property recipient")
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
    let envelope = base64::engine::general_purpose::STANDARD.encode(
        Pkcs7::encrypt(
            &recipients,
            b"synthetic saved password",
            Cipher::aes_256_cbc(),
            Pkcs7Flags::BINARY,
        )
        .unwrap()
        .to_der()
        .unwrap(),
    );
    let mut p12 = Pkcs12::builder();
    p12.name("Synthetic").pkey(&key).cert(&cert);
    let credential = dir.path().join("synthetic.p12");
    std::fs::write(
        &credential,
        p12.build2("synthetic password").unwrap().to_der().unwrap(),
    )
    .unwrap();
    let password = dir.path().join("password.bin");
    std::fs::write(&password, b"synthetic password").unwrap();
    let state = dir.path().join("state.db");
    let db = Connection::open(&state).unwrap();
    db.execute_batch("CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(item_id,name));CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));").unwrap();
    db.execute("INSERT INTO item_state(item_id,name,value) VALUES(42,'[:default:]',?1)",[format!("<lua_gen_persisting><properties><property><name>Password</name><value encrypted='true'>{envelope}</value></property></properties></lua_gen_persisting>")]).unwrap();
    drop(db);
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![dir.path().to_owned()],
        ..Default::default()
    })
    .unwrap();
    let config = PlanOptions {
        state_database: Some(state),
        system_database: None,
        encryption: Some(EncryptedDriverCredentials {
            pkcs12_path: Some(credential),
            pkcs12_password_path: Some(password.clone()),
            ..Default::default()
        }),
    };
    let data = project(vec![item(42, Some("lua.c4i"))]);
    let plan = catalog.plan_project(&data, &config).unwrap();
    assert_eq!(
        plan.drivers[0].property_overrides()["Password"],
        "synthetic saved password"
    );
    assert_eq!(plan.drivers[0].saved_properties[0].value, envelope);
    assert!(plan.drivers[0].issues.is_empty());
    let json = serde_json::to_string(&plan.summary()).unwrap();
    assert!(!json.contains("synthetic saved password") && !json.contains(&envelope));
    assert_eq!(plan.summary().entries[0].decrypted_saved_property_count, 1);

    let worker_driver = dir.path().join("worker.c4i");
    std::fs::write(&worker_driver,r#"<devicedata><control>lua_gen</control><config><properties><property><name>Password</name><default>FACTORY</default></property></properties><script><![CDATA[
        local function mark(phase)
            assert(Properties.Password=='synthetic saved password')
            C4:ErrorLog('RESTORED '..phase)
        end
        mark('TOP')
        function OnDriverInit() mark('INIT') end
        function OnDriverLateInit() mark('LATE') end
        function ExecuteCommand() mark('COMMAND') end
    ]]></script></config></devicedata>"#).unwrap();
    let (mut worker, loaded) = c4_drivers::SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        worker_driver,
        c4_drivers::RuntimeConfig {
            device_id: 42,
            property_overrides: plan.drivers[0].property_overrides(),
            ..Default::default()
        },
        c4_drivers::WorkerLimits::default(),
    )
    .unwrap();
    assert!(loaded.ok);
    let mut observed = loaded.effects;
    for phase in ["OnDriverInit", "OnDriverLateInit"] {
        let response = worker.lifecycle(phase).unwrap();
        assert!(response.ok);
        observed.extend(response.effects);
    }
    let response = worker.execute_command("PROBE", BTreeMap::new()).unwrap();
    assert!(response.ok);
    observed.extend(response.effects);
    assert_eq!(
        observed,
        ["TOP", "INIT", "LATE", "COMMAND"].map(|phase| c4_drivers::HostEffect::ErrorLog {
            message: format!("RESTORED {phase}")
        })
    );
    drop(worker);
    std::fs::write(password, b"incorrect password").unwrap();
    let invalid = catalog.plan_project(&data, &config).unwrap();
    assert!(invalid.drivers[0].property_overrides().is_empty());
    assert!(
        invalid.drivers[0]
            .issues
            .contains(&CatalogIssue::SavedPropertyDecryptionFailed)
    );
}

#[test]
fn original_factory_class_map_and_control_precedence_select_actual_modules() {
    let directory = tempfile::tempdir().unwrap();
    let packages = directory.path().join("packages");
    let native = directory.path().join("native");
    std::fs::create_dir(&packages).unwrap();
    std::fs::create_dir(&native).unwrap();
    let oracle: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/native-drivers/selector-runtime.json"
    ))
    .unwrap();
    let mut items = Vec::new();
    let mut expected = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for record in oracle["records"].as_array().unwrap() {
        if record["kind"] != "actual-determine-call" {
            continue;
        }
        let id = record["id"].as_str().unwrap();
        if !matches!(
            id,
            "118"
                | "114"
                | "111"
                | "115"
                | "124"
                | "113"
                | "121"
                | "102"
                | "117"
                | "112"
                | "120"
                | "116"
                | "110"
                | "123"
                | "100000"
                | "104"
                | "100"
        ) {
            continue;
        }
        if !seen.insert(id.to_owned()) {
            continue;
        }
        let library = record["library"].as_str().unwrap();
        let name = format!("class-{id}.c4i");
        std::fs::write(
            packages.join(&name),
            format!("<devicedata><driver>{id}</driver></devicedata>"),
        )
        .unwrap();
        std::fs::write(
            native.join(format!("{library}.c4l")),
            b"synthetic module candidate",
        )
        .unwrap();
        items.push(item(200 + items.len() as i64, Some(&name)));
        expected.push(format!("{library}.c4l"));
    }
    assert_eq!(items.len(), 17);
    for (name, xml, module) in [
        (
            "override.c4i",
            "<devicedata><control>av_gen</control><driver>100000</driver><config><script>error('must never run')</script></config></devicedata>",
            "av_gen.c4l",
        ),
        (
            "spaces.c4i",
            "<devicedata><control> lua_gen </control><config><script>error('must never run')</script></config></devicedata>",
            " lua_gen .c4l",
        ),
    ] {
        std::fs::write(packages.join(name), xml).unwrap();
        std::fs::write(native.join(module), b"synthetic module candidate").unwrap();
        items.push(item(200 + items.len() as i64, Some(name)));
        expected.push(module.to_owned());
    }
    std::fs::write(
        packages.join("fallback.c4i"),
        "<devicedata><driver>100000x</driver></devicedata>",
    )
    .unwrap();
    for (name, module) in [
        ("roomdevice.c4i", "roomdevice.c4l"),
        ("av_gen.c4z", "av_gen.c4l"),
    ] {
        let mut i = item(200 + items.len() as i64, Some("fallback.c4i"));
        i.name = name.to_owned();
        items.push(i);
        expected.push(module.to_owned());
    }
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![packages],
        native_roots: vec![native],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(&project(items), &PlanOptions::default())
        .unwrap();
    for (driver, expected) in plan.drivers.iter().zip(expected) {
        assert!(driver.issues.is_empty(), "{:?}", driver.issues);
        let DriverImplementation::Native {
            module: Some(module),
        } = &driver.descriptor.as_ref().unwrap().implementation
        else {
            panic!("original native factory selection lost")
        };
        assert_eq!(module.filename, expected);
    }
}

#[test]
fn missing_descriptor_still_retains_private_saved_lua_seed_without_claiming_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.db");
    let db = Connection::open(&state).unwrap();
    db.execute_batch("CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(item_id,name));CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));").unwrap();
    let saved = "<lua_gen_persisting><properties><property><name>Unknown</name><value>private seed</value></property></properties></lua_gen_persisting>";
    db.execute(
        "INSERT INTO item_state(item_id,name,value) VALUES(42,'[:default:]',?1)",
        [saved],
    )
    .unwrap();
    drop(db);
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![dir.path().to_owned()],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(
            &project(vec![item(42, Some("absent.c4i"))]),
            &PlanOptions {
                state_database: Some(state),
                ..Default::default()
            },
        )
        .unwrap();
    let driver = &plan.drivers[0];
    assert_eq!(driver.issues, vec![CatalogIssue::MissingPackage]);
    assert_eq!(driver.saved_properties.len(), 1);
    assert!(driver.property_overrides().is_empty());
    assert!(driver.saved_default_state.as_deref() == Some(saved.as_bytes()));
    assert!(
        !serde_json::to_string(&plan.summary())
            .unwrap()
            .contains("private seed")
    );
}

#[test]
fn explicit_agent_registry_replaces_builtin_names_and_empty_table_uses_constructor_fallback() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("agent.c4i"),
        "<devicedata><driver>unmapped-class</driver></devicedata>",
    )
    .unwrap();
    for name in [
        "custom.c4l",
        "control4_agent_scheduler.c4l",
        "Scheduler.c4l",
        "control4_agent_4store.c4l",
        "second.c4l",
        "EmptyMapped.c4l",
    ] {
        std::fs::write(dir.path().join(name), b"synthetic module candidate").unwrap();
    }
    let system = dir.path().join("system.db");
    let db = Connection::open(&system).unwrap();
    db.execute_batch("CREATE TABLE agents(id INTEGER NOT NULL PRIMARY KEY,name TEXT NOT NULL UNIQUE,library TEXT NOT NULL);INSERT INTO agents(name,library) VALUES('Synthetic Alias','custom'),('Second Alias','custom'),('custom','second'),('EmptyMapped','');").unwrap();
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![dir.path().to_owned()],
        native_roots: vec![dir.path().to_owned()],
        ..Default::default()
    })
    .unwrap();
    let mut a = item(42, Some("agent.c4i"));
    a.name = "Synthetic Alias".into();
    let mut b = item(43, Some("agent.c4i"));
    b.name = "Scheduler".into();
    let mut c = item(44, Some("agent.c4i"));
    c.name = "custom".into();
    let mut d = item(45, Some("agent.c4i"));
    d.name = "EmptyMapped".into();
    let data = project(vec![a, b, c, d]);
    let options = PlanOptions {
        system_database: Some(system.clone()),
        ..Default::default()
    };
    let plan = catalog.plan_project(&data, &options).unwrap();
    let selected = |d: &c4_drivers::catalog::PlannedDriver| {
        let DriverImplementation::Native {
            module: Some(module),
        } = &d.descriptor.as_ref().unwrap().implementation
        else {
            panic!("missing native module")
        };
        module.filename.clone()
    };
    assert_eq!(selected(&plan.drivers[0]), "custom.c4l");
    // Nonempty registry suppresses Scheduler's built-in alias entirely.
    assert_eq!(selected(&plan.drivers[1]), "Scheduler.c4l");
    // Friendly-key lookup precedes canonical-library lookup. An empty mapped
    // result falls back to the raw display name, not an empty library path.
    assert_eq!(selected(&plan.drivers[2]), "second.c4l");
    assert_eq!(selected(&plan.drivers[3]), "EmptyMapped.c4l");
    db.execute("DELETE FROM agents", []).unwrap();
    let fallback = catalog.plan_project(&data, &options).unwrap();
    assert!(
        fallback.drivers[0]
            .issues
            .contains(&CatalogIssue::MissingNativeModule)
    );
    assert_eq!(
        selected(&fallback.drivers[1]),
        "control4_agent_scheduler.c4l"
    );
    let mut four_store = item(44, Some("agent.c4i"));
    four_store.name = "4Store".into();
    let fallback = catalog
        .plan_project(&project(vec![four_store]), &options)
        .unwrap();
    assert_eq!(selected(&fallback.drivers[0]), "control4_agent_4store.c4l");
    assert_eq!(
        db.query_row("SELECT count(*) FROM agents", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        0
    );
}
