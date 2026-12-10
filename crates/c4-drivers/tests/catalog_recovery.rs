use c4_drivers::catalog::{
    CatalogConfig, CatalogError, CatalogIssue, CatalogLimits, DriverCatalog, DriverImplementation,
    PlanOptions,
};
use c4_project::{DatabaseSnapshot, Item, Project, TableSnapshot};
use std::{collections::BTreeMap, path::Path};

fn project(name: &str) -> Project {
    Project {
        items: vec![Item {
            id: 42,
            parent_id: 1,
            name: "private item name".into(),
            item_type: 6,
            position: 0,
            driver_file: Some(name.into()),
            enabled: Some(1),
            created_datetime: None,
            modified_datetime: None,
        }],
        bindings: vec![],
        events: vec![],
        code_items: vec![],
        snapshot: DatabaseSnapshot {
            user_version: 4,
            application_id: 0,
            schema: vec![],
            tables: BTreeMap::from([
                (
                    "item_properties".into(),
                    TableSnapshot {
                        columns: ["item_id", "name", "value"].map(str::to_owned).to_vec(),
                        rows: vec![],
                    },
                ),
                (
                    "variables".into(),
                    TableSnapshot {
                        columns: [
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
                        rows: vec![],
                    },
                ),
            ]),
        },
    }
}

fn descriptor(path: &Path) -> Vec<u8> {
    let bytes = b"<devicedata><name>private descriptor name</name><control>lua_gen</control><config><script>error('must never execute in planning')</script></config></devicedata>";
    std::fs::write(path, bytes).unwrap();
    bytes.to_vec()
}

#[test]
fn missing_exact_identity_uses_original_fallback_bytes_and_index() {
    let primary = tempfile::tempdir().unwrap();
    let fallback = tempfile::tempdir().unwrap();
    let source = fallback.path().join("original.c4i");
    let bytes = descriptor(&source);
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![primary.path().into()],
        fallback_package_roots: vec![fallback.path().into()],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(&project("original.c4i"), &PlanOptions::default())
        .unwrap();
    let resolved = plan.drivers[0].descriptor.as_ref().unwrap();
    assert_eq!(resolved.package_path, source.canonicalize().unwrap());
    assert_eq!(resolved.manifest_xml.as_bytes(), bytes);
    assert_eq!(resolved.artifact.root_index, 1);
    assert_eq!(resolved.artifact.bytes, bytes.len() as u64);
    assert_eq!(
        resolved.artifact.sha256,
        openssl::sha::sha256(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert!(plan.drivers[0].issues.is_empty());
    assert!(!plan.summary().lua_executed);
    let summary = serde_json::to_string(&plan.summary()).unwrap();
    assert!(!summary.contains("private descriptor"));
    assert!(!summary.contains("must never execute"));
    assert_eq!(std::fs::read(source).unwrap(), bytes);
    let wrong_case = catalog
        .plan_project(&project("Original.c4i"), &PlanOptions::default())
        .unwrap();
    assert_eq!(
        wrong_case.drivers[0].issues,
        vec![CatalogIssue::MissingPackage]
    );
}

#[test]
fn malformed_primary_is_not_replaced_by_valid_fallback() {
    let primary = tempfile::tempdir().unwrap();
    let fallback = tempfile::tempdir().unwrap();
    std::fs::write(primary.path().join("original.c4i"), b"broken XML").unwrap();
    descriptor(&fallback.path().join("original.c4i"));
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![primary.path().into()],
        fallback_package_roots: vec![fallback.path().into()],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(&project("original.c4i"), &PlanOptions::default())
        .unwrap();
    assert_eq!(plan.drivers[0].issues, vec![CatalogIssue::InvalidPackage]);
}

#[test]
fn duplicate_candidates_remain_ambiguous_within_either_tier() {
    for duplicate_primary in [false, true] {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let fallback = tempfile::tempdir().unwrap();
        descriptor(&first.path().join("same.c4i"));
        descriptor(&second.path().join("same.c4i"));
        descriptor(&fallback.path().join("same.c4i"));
        let roots = vec![first.path().into(), second.path().into()];
        let config = if duplicate_primary {
            CatalogConfig {
                package_roots: roots,
                fallback_package_roots: vec![fallback.path().into()],
                ..Default::default()
            }
        } else {
            CatalogConfig {
                fallback_package_roots: roots,
                ..Default::default()
            }
        };
        let plan = DriverCatalog::open(config)
            .unwrap()
            .plan_project(&project("same.c4i"), &PlanOptions::default())
            .unwrap();
        assert_eq!(plan.drivers[0].issues, vec![CatalogIssue::AmbiguousPackage]);
    }
}

#[test]
fn fallback_roots_share_global_root_and_per_directory_limits() {
    let fallback = tempfile::tempdir().unwrap();
    descriptor(&fallback.path().join("one.c4i"));
    descriptor(&fallback.path().join("two.c4i"));
    let config = CatalogConfig {
        fallback_package_roots: vec![fallback.path().into()],
        limits: CatalogLimits {
            max_entries_per_root: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        DriverCatalog::open(config),
        Err(CatalogError::Limit("directory entries"))
    ));
    assert!(matches!(
        DriverCatalog::open(CatalogConfig {
            package_roots: vec![fallback.path().into()],
            fallback_package_roots: vec![fallback.path().into()],
            limits: CatalogLimits {
                max_roots: 1,
                ..Default::default()
            },
            ..Default::default()
        }),
        Err(CatalogError::InvalidConfig)
    ));
}

#[cfg(unix)]
#[test]
fn fallback_symlink_cannot_escape_root_even_for_shadowed_identity() {
    let primary = tempfile::tempdir().unwrap();
    let fallback = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    descriptor(&primary.path().join("same.c4i"));
    let target = outside.path().join("original.c4i");
    descriptor(&target);
    std::os::unix::fs::symlink(target, fallback.path().join("same.c4i")).unwrap();
    assert!(matches!(
        DriverCatalog::open(CatalogConfig {
            package_roots: vec![primary.path().into()],
            fallback_package_roots: vec![fallback.path().into()],
            ..Default::default()
        }),
        Err(CatalogError::EscapedRoot)
    ));
}

#[test]
fn existing_serialized_config_defaults_to_no_fallback_roots() {
    let config: CatalogConfig = serde_json::from_str("{\"package_roots\":[]}").unwrap();
    assert!(config.fallback_package_roots.is_empty());
}

#[test]
fn descriptorless_native_agent_retains_authoritative_item_and_state_without_inventing_xml() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("original_native_agent.c4l");
    std::fs::write(&module, b"synthetic native module; never loaded").unwrap();
    let system = dir.path().join("system.db");
    let sql = rusqlite::Connection::open(&system).unwrap();
    sql.execute_batch(
        "CREATE TABLE agents(name TEXT NOT NULL UNIQUE,library TEXT);
        INSERT INTO agents VALUES('private item name','original_native_agent');",
    )
    .unwrap();
    drop(sql);
    let state = dir.path().join("state.db");
    let sql = rusqlite::Connection::open(&state).unwrap();
    sql.execute_batch("CREATE TABLE item_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,item_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(item_id,name));
        CREATE TABLE plugin_state(id INTEGER NOT NULL PRIMARY KEY UNIQUE,plugin_name TEXT NOT NULL,name TEXT NOT NULL,value TEXT,UNIQUE(plugin_name,name));
        INSERT INTO item_state(item_id,name,value) VALUES(42,'[:default:]','<native_state><private>original private seed</private></native_state>');").unwrap();
    drop(sql);
    let system_before = std::fs::read(&system).unwrap();
    let state_before = std::fs::read(&state).unwrap();
    let mut data = project("generated_native_identity.c4i");
    data.items[0].item_type = 9;
    data.items[0].created_datetime = Some("original timestamp".into());
    let catalog = DriverCatalog::open(CatalogConfig {
        native_roots: vec![dir.path().into()],
        ..Default::default()
    })
    .unwrap();
    let plan = catalog
        .plan_project(
            &data,
            &PlanOptions {
                system_database: Some(system.clone()),
                state_database: Some(state.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    let driver = &plan.drivers[0];
    assert!(driver.descriptor.is_none());
    assert!(driver.issues.is_empty());
    let agent = driver.native_agent.as_ref().unwrap();
    assert_eq!(agent.original_item, data.items[0]);
    assert_eq!(agent.library, "original_native_agent");
    assert_eq!(agent.registry_database_path, system);
    assert_eq!(
        agent.native_module_path.as_ref().unwrap(),
        &module.canonicalize().unwrap()
    );
    assert!(matches!(
        agent.implementation,
        DriverImplementation::Native { module: Some(_) }
    ));
    assert_eq!(
        driver.saved_default_state.as_deref(),
        Some(b"<native_state><private>original private seed</private></native_state>".as_slice())
    );
    let summary = plan.summary();
    assert_eq!(summary.schema_version, 2);
    assert_eq!(summary.descriptors_resolved, 0);
    assert_eq!(summary.descriptor_factory_inputs_complete, 0);
    assert_eq!(summary.native_agent_inputs, 1);
    assert_eq!(summary.native_agent_inputs_resolved, 1);
    assert_eq!(summary.factory_inputs_complete, 1);
    let public = serde_json::to_string(&summary).unwrap();
    let debug = format!("{agent:?}");
    for private in [
        "private item name",
        "original private seed",
        "original timestamp",
    ] {
        assert!(!public.contains(private));
        assert!(!debug.contains(private));
    }
    assert_eq!(std::fs::read(system).unwrap(), system_before);
    assert_eq!(std::fs::read(state).unwrap(), state_before);
}

#[test]
fn native_agent_selection_requires_exact_explicit_registry_and_type_nine() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("system.db");
    let sql = rusqlite::Connection::open(&system).unwrap();
    sql.execute_batch(
        "CREATE TABLE agents(name TEXT NOT NULL UNIQUE,library TEXT);
        INSERT INTO agents VALUES('private item name','original_native_agent');
        INSERT INTO agents VALUES('Lua agent','lua_gen');",
    )
    .unwrap();
    drop(sql);
    let catalog = DriverCatalog::open(CatalogConfig::default()).unwrap();
    let mut data = project("generated.c4i");
    for (kind, name, explicit_registry) in [
        (6, "private item name", true),
        (9, "Private item name", true),
        (9, "original_native_agent", true),
        (9, "private item name", false),
        (9, "Lua agent", true),
    ] {
        data.items[0].item_type = kind;
        data.items[0].name = name.into();
        let plan = catalog
            .plan_project(
                &data,
                &PlanOptions {
                    system_database: explicit_registry.then(|| system.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(plan.drivers[0].native_agent.is_none());
        assert_eq!(plan.drivers[0].issues, vec![CatalogIssue::MissingPackage]);
    }
    data.items[0].name = "private item name".into();
    let plan = catalog
        .plan_project(
            &data,
            &PlanOptions {
                system_database: Some(system),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(plan.drivers[0].native_agent.is_some());
    assert_eq!(
        plan.drivers[0].issues,
        vec![CatalogIssue::MissingNativeModule]
    );
    assert_eq!(plan.summary().native_agent_inputs, 1);
    assert_eq!(plan.summary().native_agent_inputs_resolved, 0);
    assert_eq!(plan.summary().factory_inputs_complete, 0);
}

#[test]
fn registered_native_agent_never_bypasses_invalid_available_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("registered.c4i"), b"invalid descriptor").unwrap();
    let system = dir.path().join("system.db");
    let sql = rusqlite::Connection::open(&system).unwrap();
    sql.execute_batch(
        "CREATE TABLE agents(name TEXT NOT NULL UNIQUE,library TEXT);
        INSERT INTO agents VALUES('private item name','original_native_agent');",
    )
    .unwrap();
    drop(sql);
    let mut data = project("registered.c4i");
    data.items[0].item_type = 9;
    let plan = DriverCatalog::open(CatalogConfig {
        package_roots: vec![dir.path().into()],
        ..Default::default()
    })
    .unwrap()
    .plan_project(
        &data,
        &PlanOptions {
            system_database: Some(system),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(plan.drivers[0].native_agent.is_none());
    assert_eq!(plan.drivers[0].issues, vec![CatalogIssue::InvalidPackage]);
}
