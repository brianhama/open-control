//! Opt-in decryption audit. Emits hashes/lengths/formats only, never plaintext.
use c4_drivers::{DriverPackage, EncryptedDriverCredentials, PackageLimits, Script};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: audit_encrypted BACKUP_ROOT PRIVATE_CREDENTIALS_DIR OUTPUT_JSON".into(),
        );
    }
    let root = PathBuf::from(&args[0]);
    let private = PathBuf::from(&args[1]);
    let credentials = EncryptedDriverCredentials {
        legacy_aes_key_path: Some(private.join("legacy-aes.key")),
        pkcs12_path: Some(private.join("drivers.p12")),
        pkcs12_password_path: Some(private.join("drivers-password.bin")),
    };
    let mut entries = Vec::new();
    let mut successes = 0;
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    let mut schemes: BTreeMap<String, usize> = BTreeMap::new();
    let mut jit_requested = 0;
    for (directory, extension) in [
        ("deb/opt/control4/var/drivers/c4i", "c4i"),
        ("device/www/c4z", "c4z"),
    ] {
        let mut paths: Vec<_> = std::fs::read_dir(root.join(directory))?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<_, _>>()?;
        paths.sort();
        for path in paths {
            if path.extension() != Some(std::ffi::OsStr::new(extension)) {
                continue;
            }
            let package = DriverPackage::load(&path, PackageLimits::default())?;
            if let Script::Encrypted { scheme, .. } = &package.script {
                *schemes.entry(scheme.clone()).or_default() += 1;
                jit_requested += usize::from(package.metadata.script_jit);
                let relative = path
                    .strip_prefix(&root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let mut row = json!({"path":relative,"scheme":scheme,"jit_requested":package.metadata.script_jit});
                match package.inspect_encrypted_script(&credentials, 32 << 20) {
                    Ok(info) => {
                        successes += 1;
                        *formats.entry(info.payload_format.clone()).or_default() += 1;
                        row["decryption"] = json!("success");
                        row["payload"] = serde_json::to_value(info)?;
                    }
                    Err(error) => {
                        row["decryption"] = json!("failed");
                        row["error"] = json!(error.to_string());
                    }
                }
                entries.push(row);
            }
        }
    }
    let result: Value = json!({"schema_version":1,"scope":"All top-level encrypted scripts in 311 supplied C4I and71 supplied C4Z packages, private credentials explicitly supplied. Decrypt only: no Lua execution.","limitations":["Successful decryption/hash inspection does not establish callback/API compatibility.","No proprietary plaintext, keys, passwords or property values are exported."],"attempted":entries.len(),"successful":successes,"failed":entries.len()-successes,"schemes":schemes,"jit_requested":jit_requested,"payload_formats":formats,"entries":entries});
    let output = Path::new(&args[2]);
    std::fs::write(output, serde_json::to_vec_pretty(&result)?)?;
    println!(
        "encrypted packages: attempted={} successful={} failed={}",
        entries.len(),
        successes,
        entries.len() - successes
    );
    if successes != entries.len() {
        std::process::exit(1);
    }
    Ok(())
}
