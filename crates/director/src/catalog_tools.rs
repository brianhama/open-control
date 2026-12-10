//! Read-only project-to-package planning. The public summary intentionally
//! excludes descriptor XML and saved property, variable and persistence values.
use c4_drivers::{
    EncryptedDriverCredentials,
    catalog::{CatalogConfig, DriverCatalog, DriverPlanSummary, PlanOptions},
};
use clap::Args;
use std::path::PathBuf;

#[derive(Args)]
pub struct InspectDriverPlan {
    /// Existing project database, opened read-only.
    project: PathBuf,
    /// Explicit flat directories containing C4I/C4Z descriptors.
    #[arg(long = "package-root", required = true)]
    package_roots: Vec<PathBuf>,
    /// Used only for exact package names absent from every primary root.
    #[arg(long = "fallback-package-root")]
    fallback_package_roots: Vec<PathBuf>,
    /// Explicit flat directories containing native C4L modules.
    #[arg(long = "native-root")]
    native_roots: Vec<PathBuf>,
    /// Optional read-only source of saved driver properties/state.
    #[arg(long)]
    state_database: Option<PathBuf>,
    /// Optional read-only source of installed native-agent registrations.
    #[arg(long)]
    system_database: Option<PathBuf>,
    #[arg(long)]
    legacy_aes_key: Option<PathBuf>,
    #[arg(long)]
    driver_pkcs12: Option<PathBuf>,
    #[arg(long, requires = "driver_pkcs12")]
    driver_pkcs12_password: Option<PathBuf>,
}

pub fn inspect(args: InspectDriverPlan) -> crate::Result<()> {
    let summary = plan(args)?;
    crate::print_json(&summary)
}

fn plan(args: InspectDriverPlan) -> crate::Result<DriverPlanSummary> {
    // All filesystem reads are owned by the bounded package/project readers;
    // creating a load plan never starts a Lua/native worker or creates state.
    let project = c4_project::Project::load(&args.project)?;
    let catalog = DriverCatalog::open(CatalogConfig {
        package_roots: args.package_roots,
        fallback_package_roots: args.fallback_package_roots,
        native_roots: args.native_roots,
        ..Default::default()
    })?;
    let encryption = (args.legacy_aes_key.is_some() || args.driver_pkcs12.is_some()).then_some(
        EncryptedDriverCredentials {
            legacy_aes_key_path: args.legacy_aes_key,
            pkcs12_path: args.driver_pkcs12,
            pkcs12_password_path: args.driver_pkcs12_password,
        },
    );
    Ok(catalog
        .plan_project(
            &project,
            &PlanOptions {
                state_database: args.state_database,
                system_database: args.system_database,
                encryption,
            },
        )?
        .summary())
}
