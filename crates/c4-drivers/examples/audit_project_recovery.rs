use c4_drivers::{
    EncryptedDriverCredentials,
    catalog::{CatalogConfig, CatalogIssue, DriverCatalog, DriverImplementation, PlanOptions},
};
use c4_project::Project;
use std::{collections::BTreeMap, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if !(2..=3).contains(&args.len()) {
        return Err(
            "usage: audit_project_recovery BACKUP_ROOT OUTPUT_JSON [PRIVATE_CREDENTIAL_DIRECTORY]"
                .into(),
        );
    }
    let root = PathBuf::from(&args[0]);
    let source_hashes = || -> Result<BTreeMap<&str, String>, std::io::Error> {
        ["project.db", "state.db", "system.db"]
            .into_iter()
            .map(|name| {
                Ok((
                    name,
                    openssl::sha::sha256(&std::fs::read(root.join(name))?)
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect(),
                ))
            })
            .collect()
    };
    let before_hashes = source_hashes()?;
    let project = Project::load(root.join("project.db"))?;
    let config = CatalogConfig {
        package_roots: vec![
            root.join("deb/opt/control4/var/drivers/c4i"),
            root.join("device/www/c4z"),
        ],
        native_roots: vec![
            root.join("deb/control4/drivers"),
            root.join("device/control4/lib"),
        ],
        ..Default::default()
    };
    let options = PlanOptions {
        state_database: Some(root.join("state.db")),
        system_database: Some(root.join("system.db")),
        encryption: args.get(2).map(|path| {
            let credentials = PathBuf::from(path);
            EncryptedDriverCredentials {
                legacy_aes_key_path: Some(credentials.join("legacy-aes.key")),
                pkcs12_path: Some(credentials.join("drivers.p12")),
                pkcs12_password_path: Some(credentials.join("drivers-password.bin")),
            }
        }),
    };
    let baseline = DriverCatalog::open(config.clone())?
        .plan_project(&project, &options)?
        .summary();
    let mut config = config;
    config.fallback_package_roots = vec![root.join("device/etc/c4i")];
    let recovered = DriverCatalog::open(config)?
        .plan_project(&project, &options)?
        .summary();
    let mut recovered_packages = BTreeMap::new();
    let mut unresolved_packages = BTreeMap::<&str, usize>::new();
    let mut recovered_instances = 0;
    let mut original_selections_unchanged = true;
    let mut lua_instances = 0;
    let mut native_instances = 0;
    for (before, after) in baseline.entries.iter().zip(&recovered.entries) {
        if before.device_id != after.device_id {
            return Err("project identities changed during audit".into());
        }
        if before.artifact.is_some() {
            original_selections_unchanged &=
                before.artifact == after.artifact && before.implementation == after.implementation;
        } else if let Some(artifact) = &after.artifact {
            recovered_instances += 1;
            let record = recovered_packages
                .entry(after.source_driver_file.as_str())
                .or_insert_with(|| {
                    serde_json::json!({
                        "artifact":artifact,
                        "source_relative_path":format!("device/etc/c4i/{}",after.source_driver_file),
                        "instance_count":0,
                    })
                });
            record["instance_count"] =
                serde_json::json!(record["instance_count"].as_u64().unwrap() + 1);
        }
        if after.issues.contains(&CatalogIssue::MissingPackage) {
            *unresolved_packages
                .entry(after.source_driver_file.as_str())
                .or_default() += 1;
        }
        match after.implementation {
            Some(DriverImplementation::Lua { .. }) => lua_instances += 1,
            Some(DriverImplementation::Native { .. }) => native_instances += 1,
            _ => {}
        }
    }
    if !original_selections_unchanged {
        return Err("fallback unexpectedly changed primary package selections".into());
    }
    let after_hashes = source_hashes()?;
    if before_hashes != after_hashes {
        return Err("source database changed during read-only audit".into());
    }
    let report = serde_json::json!({
        "schema_version":1,
        "method":"bounded read-only Rust catalogue planning; no driver execution",
        "source_databases_sha256":after_hashes,
        "source_database_bytes_unchanged":true,
        "source_roots":{
            "primary_packages":["deb/opt/control4/var/drivers/c4i","device/www/c4z"],
            "fallback_packages":["device/etc/c4i"],
            "native":["deb/control4/drivers","device/control4/lib"],
        },
        "credentials_explicitly_selected":args.len()==3,
        "baseline_descriptor_instances":baseline.descriptors_resolved,
        "baseline_registered_native_agent_inputs":baseline.native_agent_inputs,
        "recovered_descriptor_instances":recovered_instances,
        "recovered_distinct_packages":recovered_packages.len(),
        "primary_artifact_and_implementation_selections_unchanged":true,
        "resolved_lua_instances":lua_instances,
        "resolved_native_instances":native_instances,
        "recovered_packages":recovered_packages,
        "unresolved_package_references":unresolved_packages,
        "summary":recovered,
    });
    std::fs::write(&args[1], serde_json::to_vec_pretty(&report)?)?;
    println!(
        "resolved={} recovered instances={} packages={} native={} lua={}",
        recovered.descriptors_resolved,
        recovered_instances,
        recovered_packages.len(),
        native_instances,
        lua_instances
    );
    Ok(())
}
