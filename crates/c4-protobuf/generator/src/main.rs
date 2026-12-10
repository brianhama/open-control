use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .ok_or("generator must reside in crates/c4-protobuf/generator")?
        .to_path_buf();
    let proto_dir = root.join("docs/evidence/protobuf");
    let output = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("crates/c4-protobuf/src/generated"));
    fs::create_dir_all(&output)?;
    let names = [
        "C4DirectorTypesPBuf.proto",
        "C4MessagePBuf.proto",
        "C4TypesPBuf.proto",
        "DirectorEventPEnum.proto",
        "SystemEventDataPBuf.proto",
    ];
    let protos: Vec<_> = names.iter().map(|name| proto_dir.join(name)).collect();
    let mut config = prost_build::Config::new();
    config.out_dir(&output);
    config.file_descriptor_set_path(output.join("descriptor_set.bin"));
    config.compile_protos(&protos, &[proto_dir])?;
    println!(
        "Generated {} input schemas in {}",
        names.len(),
        output.display()
    );
    Ok(())
}
