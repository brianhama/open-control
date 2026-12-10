//! Read-only project/driver resolution audit. No source or seed values emitted.
use c4_drivers::{
    EncryptedDriverCredentials,
    catalog::{CatalogConfig, DriverCatalog, PlanOptions},
};
use c4_project::Project;
use std::path::PathBuf;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if !(2..=3).contains(&args.len()) {
        return Err(
            "usage: audit_project_plan BACKUP_ROOT OUTPUT_JSON [PRIVATE_CREDENTIAL_DIRECTORY]"
                .into(),
        );
    }
    let root = PathBuf::from(&args[0]);
    let source_hash = |name: &str| -> Result<String, std::io::Error> {
        let bytes = std::fs::read(root.join(name))?;
        Ok(openssl::sha::sha256(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    };
    let project_before = source_hash("project.db")?;
    let state_before = source_hash("state.db")?;
    let system_before = source_hash("system.db")?;
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: vec![
            root.join("deb/opt/control4/var/drivers/c4i"),
            root.join("device/www/c4z"),
        ],
        native_roots: vec![root.join("deb/control4/drivers")],
        ..Default::default()
    })?;
    let project = Project::load(root.join("project.db"))?;
    let plan = catalog.plan_project(
        &project,
        &PlanOptions {
            state_database: Some(root.join("state.db")),
            system_database: Some(root.join("system.db")),
            encryption: args.get(2).map(|path| {
                let root = PathBuf::from(path);
                EncryptedDriverCredentials {
                    legacy_aes_key_path: Some(root.join("legacy-aes.key")),
                    pkcs12_path: Some(root.join("drivers.p12")),
                    pkcs12_password_path: Some(root.join("drivers-password.bin")),
                }
            }),
        },
    )?;
    let summary = plan.summary();
    let project_after = source_hash("project.db")?;
    let state_after = source_hash("state.db")?;
    let system_after = source_hash("system.db")?;
    if project_before != project_after
        || state_before != state_after
        || system_before != system_after
    {
        return Err("source database changed during read-only audit".into());
    }
    let report = serde_json::json!({
        "schema_version":1,
        "source":{"project_db_sha256":project_after,"state_db_sha256":state_after,"system_db_sha256":system_after,"database_bytes_unchanged":true},
        "source_roots":{"packages":["deb/opt/control4/var/drivers/c4i","device/www/c4z"],"native":["deb/control4/drivers"]},
        "credentials_explicitly_selected":args.len()==3,
        "summary":summary,
    });
    std::fs::write(&args[1], serde_json::to_vec_pretty(&report)?)?;
    println!(
        "driver items={} descriptors resolved={} non-driver items={} global/orphan variable seeds={}",
        summary.driver_items,
        summary.descriptors_resolved,
        summary.items_without_driver,
        summary.variables_without_driver
    );
    Ok(())
}
