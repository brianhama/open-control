//! Finite Rust VM/lifecycle audit. Never prints decrypted source or effects.
use c4_drivers::{
    DriverPackage, EncryptedDriverCredentials, PackageLimits, RuntimeConfig, SupervisedDriver,
    WorkerLimits, WorkerResponse,
};
use serde::Serialize;
use std::{collections::BTreeMap, error::Error, path::PathBuf, time::Duration};
#[derive(Serialize)]
struct Phase {
    name: String,
    ok: bool,
    callback_invoked: Option<bool>,
    effect_count: usize,
    error_kind: Option<String>,
}
#[derive(Serialize)]
struct Entry {
    path: String,
    script: String,
    vm: String,
    phases: Vec<Phase>,
}
fn error_kind(error: &str) -> String {
    if let Some(api) = error.split("unsupported Control4 API: C4:").nth(1) {
        let api: String = api
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        return format!("unsupported_api:{api}");
    }
    if error.contains("requires") && error.contains("credential") {
        "missing_credential"
    } else if error.contains("PKCS7") {
        "pkcs7"
    } else if error.contains("PKCS12") {
        "pkcs12"
    } else if error.contains("deadline") {
        "deadline"
    } else if error.contains("module ") {
        "module"
    } else {
        "lua_or_worker"
    }
    .into()
}
fn phase(name: &str, response: WorkerResponse) -> Phase {
    Phase {
        name: name.into(),
        ok: response.ok,
        callback_invoked: response.callback_invoked,
        effect_count: response.effects.len(),
        error_kind: response.error.as_deref().map(error_kind),
    }
}
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(4..=5).contains(&args.len()) {
        return Err(
            "usage: audit_execution BACKUP_ROOT PRIVATE_CREDENTIALS WORKER_DIR OUTPUT_JSON [BUILTIN_LUA_DIRECTORY]".into(),
        );
    }
    let root = PathBuf::from(&args[0]);
    let private = PathBuf::from(&args[1]);
    let workers = PathBuf::from(&args[2]);
    let inventory: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/driver-package-validation.json"
    ))?;
    let mut entries = vec![];
    for entry in inventory["entries"].as_array().ok_or("inventory entries")? {
        if entry["script"] == "none" {
            continue;
        }
        let relative = entry["path"].as_str().ok_or("inventory path")?;
        let package = DriverPackage::load(root.join(relative), PackageLimits::default())?;
        let jit = package.metadata.script_jit;
        drop(package);
        let config = RuntimeConfig {
            device_id: 1000,
            builtin_module_directories: args.get(4).map(PathBuf::from).into_iter().collect(),
            version_info: c4_drivers::DriverVersionInfo::reference_profile(),
            encryption: Some(EncryptedDriverCredentials {
                legacy_aes_key_path: Some(private.join("legacy-aes.key")),
                pkcs12_path: Some(private.join("drivers.p12")),
                pkcs12_password_path: Some(private.join("drivers-password.bin")),
            }),
            ..Default::default()
        };
        let worker = workers.join(if jit {
            "c4-driver-worker-jit"
        } else {
            "c4-driver-worker"
        });
        let mut phases = vec![];
        match SupervisedDriver::spawn(
            worker,
            root.join(relative),
            config,
            WorkerLimits {
                deadline: Duration::from_secs(3),
                ..Default::default()
            },
        ) {
            Ok((mut driver, response)) => {
                let ok = response.ok;
                phases.push(phase("load", response));
                if ok {
                    for callback in ["OnDriverInit", "OnDriverLateInit"] {
                        match driver.lifecycle(callback) {
                            Ok(response) => {
                                let ok = response.ok;
                                phases.push(phase(callback, response));
                                if !ok {
                                    break;
                                }
                            }
                            Err(error) => {
                                phases.push(Phase {
                                    name: callback.into(),
                                    ok: false,
                                    callback_invoked: None,
                                    effect_count: 0,
                                    error_kind: Some(error_kind(&error.to_string())),
                                });
                                break;
                            }
                        }
                    }
                }
            }
            Err(error) => phases.push(Phase {
                name: "load".into(),
                ok: false,
                callback_invoked: None,
                effect_count: 0,
                error_kind: Some(error_kind(&error.to_string())),
            }),
        }
        entries.push(Entry {
            path: relative.into(),
            script: entry["script"].as_str().unwrap_or("unknown").into(),
            vm: if jit { "LuaJIT" } else { "Lua 5.1" }.into(),
            phases,
        });
        if entries.len() % 25 == 0 {
            eprintln!("audited {} executable packages", entries.len());
        }
    }
    let mut failures = BTreeMap::<String, usize>::new();
    let mut loaded = 0;
    let mut lifecycle = 0;
    for entry in &entries {
        if entry.phases[0].ok {
            loaded += 1;
        }
        if entry.phases.iter().all(|p| p.ok) {
            lifecycle += 1;
        }
        for phase in &entry.phases {
            if let Some(kind) = &phase.error_kind {
                *failures.entry(kind.clone()).or_default() += 1;
            }
        }
    }
    let report = serde_json::json!({"schema":1,"implementation":"Rust supervised PUC/LuaJIT workers","reference_equivalence":false,"physical_delivery":false,"native_manifests_excluded":257,"attempted":entries.len(),"top_level_loaded":loaded,"selected_lifecycle_without_errors":lifecycle,"failure_classes":failures,"entries":entries,"limitations":["Driver IDs and project context are synthetic.","Top-level load and optional init/late-init only; no complete device behavior claim.","Explicit missing host API, module, project or environment requirements are retained.","No source, private keys, property values or captured effects are published."]});
    std::fs::write(
        PathBuf::from(&args[3]),
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    eprintln!(
        "attempted {}, loaded {}, selected lifecycle {}",
        entries.len(),
        loaded,
        lifecycle
    );
    Ok(())
}
