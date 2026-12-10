use rusqlite::Connection;
use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn command(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dman"))
        .arg("--state-dir")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
}
fn success(output: Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn temporary() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn command_help_and_aliases_are_valid() {
    for args in [
        vec!["--help"],
        vec!["project", "import", "--help"],
        vec!["project", "disable", "--help"],
        vec!["vars", "list", "--help"],
        vec!["diagnostics", "memory", "--help"],
        vec!["networkbindings", "list", "--help"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_dman"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn initialize_export_import_check_and_no_clobber() {
    let temp = temporary();
    let source = temp.path().join("source");
    let output = temp.path().join("project.xml");
    success(command(
        &source,
        &["--offline-confirmed", "project", "init"],
    ));
    success(command(&source, &["project", "check"]));
    success(command(
        &source,
        &[
            "--offline-confirmed",
            "project",
            "export",
            "--file",
            output.to_str().unwrap(),
        ],
    ));
    let before = std::fs::read(&output).unwrap();
    assert!(
        !command(
            &source,
            &[
                "--offline-confirmed",
                "project",
                "export",
                "--file",
                output.to_str().unwrap()
            ]
        )
        .status
        .success()
    );
    assert_eq!(std::fs::read(&output).unwrap(), before);
    let target = temp.path().join("imported");
    success(command(
        &target,
        &[
            "--offline-confirmed",
            "project",
            "import",
            "--file",
            output.to_str().unwrap(),
        ],
    ));
    let items = success(command(&target, &["project", "list"]));
    assert!(
        items["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == 100001)
    );
    assert!(
        !command(
            &target,
            &[
                "--offline-confirmed",
                "project",
                "import",
                "--file",
                output.to_str().unwrap()
            ]
        )
        .status
        .success()
    );
    assert!(
        !command(
            &target,
            &[
                "--offline-confirmed",
                "project",
                "import",
                "--coerce",
                "--file",
                output.to_str().unwrap()
            ]
        )
        .status
        .success()
    );
    success(command(&target, &["project", "check"]));
}

#[test]
fn initialization_preserves_existing_data_and_refuses_schema_migration() {
    let temp = temporary();
    let dir = temp.path().join("profile");
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    let db = Connection::open(dir.join("system.db")).unwrap();
    db.execute(
        "INSERT INTO system_properties VALUES(1,'test','preserve')",
        [],
    )
    .unwrap();
    drop(db);
    let original = std::fs::read(dir.join("system.db")).unwrap();
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    assert_eq!(std::fs::read(dir.join("system.db")).unwrap(), original);
    Connection::open(dir.join("project.db"))
        .unwrap()
        .execute_batch("PRAGMA user_version=99")
        .unwrap();
    std::fs::remove_file(dir.join("state.db")).unwrap();
    assert!(
        !command(&dir, &["--offline-confirmed", "project", "init"])
            .status
            .success()
    );
    assert!(!dir.join("state.db").exists());
}

#[test]
fn c4p_import_checks_archive_and_rejects_unsupported_xml_without_publication() {
    let temp = temporary();
    let source = temp.path().join("source");
    success(command(
        &source,
        &["--offline-confirmed", "project", "init"],
    ));
    let xml = temp.path().join("project.xml");
    success(command(
        &source,
        &[
            "--offline-confirmed",
            "project",
            "export",
            "--file",
            xml.to_str().unwrap(),
        ],
    ));
    let archive = temp.path().join("project.c4p");
    let file = std::fs::File::create(&archive).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file(
            "project.xml",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
    writer.write_all(&std::fs::read(&xml).unwrap()).unwrap();
    writer.finish().unwrap();
    let imported = temp.path().join("from-archive");
    success(command(
        &imported,
        &[
            "--offline-confirmed",
            "project",
            "import",
            "--file",
            archive.to_str().unwrap(),
        ],
    ));
    success(command(&imported, &["project", "check"]));

    let invalid = temp.path().join("invalid.xml");
    std::fs::write(
        &invalid,
        "<currentstate><unrecovered-data>keep me</unrecovered-data></currentstate>",
    )
    .unwrap();
    let destination = temp.path().join("must-not-exist");
    assert!(
        !command(
            &destination,
            &[
                "--offline-confirmed",
                "project",
                "import",
                "--file",
                invalid.to_str().unwrap()
            ]
        )
        .status
        .success()
    );
    assert!(!destination.exists());
}

#[test]
fn clear_preserves_system_removes_identity_and_reinitializes() {
    let temp = temporary();
    let dir = temp.path().join("profile");
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    let original = std::fs::read(dir.join("system.db")).unwrap();
    Connection::open(dir.join("project.db"))
        .unwrap()
        .execute(
            "INSERT INTO items VALUES(10,0,'device',6,1,'a.c4i',1,NULL,NULL)",
            [],
        )
        .unwrap();
    std::fs::write(dir.join("identity.db"), b"synthetic identity").unwrap();
    assert!(
        !command(&dir, &["project", "clear", "--quiet"])
            .status
            .success()
    );
    assert!(dir.join("identity.db").exists());
    success(command(
        &dir,
        &["--offline-confirmed", "project", "clear", "--quiet"],
    ));
    assert!(!dir.join("identity.db").exists());
    assert_eq!(std::fs::read(dir.join("system.db")).unwrap(), original);
    assert!(
        success(command(&dir, &["project", "list"]))["rows"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    success(command(&dir, &["project", "check"]));
}

#[test]
fn confirmation_decline_and_sidecars_prevent_changes() {
    let temp = temporary();
    let dir = temp.path().join("profile");
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    std::fs::write(dir.join("identity.db"), b"preserve").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_dman"))
        .arg("--state-dir")
        .arg(&dir)
        .args(["--offline-confirmed", "project", "clear"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"n\n").unwrap();
    assert_eq!(success(child.wait_with_output().unwrap())["changed"], false);
    assert!(dir.join("identity.db").exists());
    std::fs::write(dir.join("project.db-wal"), b"not a valid WAL").unwrap();
    assert!(
        !command(
            &dir,
            &["--offline-confirmed", "project", "clear", "--quiet"]
        )
        .status
        .success()
    );
    assert!(dir.join("identity.db").exists());
    std::fs::remove_file(dir.join("project.db-wal")).unwrap();
    let originals: Vec<_> = ["project.db", "state.db", "system.db", "identity.db"]
        .into_iter()
        .map(|name| (name, std::fs::read(dir.join(name)).unwrap()))
        .collect();
    std::fs::write(dir.join("identity.db-wal"), b"pending identity data").unwrap();
    assert!(
        !command(
            &dir,
            &["--offline-confirmed", "project", "clear", "--quiet"]
        )
        .status
        .success()
    );
    for (name, bytes) in originals {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), bytes);
    }
}

#[test]
fn config_selects_state_and_explicit_flags_override_it() {
    let temp = temporary();
    let dir = temp.path().join("profile");
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    let config = temp.path().join("config.xml");
    std::fs::write(&config, format!("<directorconfig><settings><setting name=\"state-dir\" type=\"string\">{}</setting></settings></directorconfig>", dir.display())).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dman"))
        .arg("--config-file")
        .arg(&config)
        .args(["agents", "list"])
        .output()
        .unwrap();
    assert!(success(output)["rows"].as_array().unwrap().is_empty());
    let output = Command::new(env!("CARGO_BIN_EXE_dman"))
        .arg("--config-file")
        .arg(&config)
        .arg("--state-dir")
        .arg(temp.path())
        .args(["agents", "list"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!temp.path().join("system.db").exists());
}

#[test]
fn xml_diff_preserves_text_and_ignores_only_formatting() {
    let temp = temporary();
    let left = temp.path().join("a.xml");
    let right = temp.path().join("b.xml");
    std::fs::write(
        &left,
        "<currentstate a=\"1\" b=\"2\"><value> text </value></currentstate>",
    )
    .unwrap();
    std::fs::write(
        &right,
        "<currentstate b=\"2\" a=\"1\">\n <value> text </value>\n</currentstate>",
    )
    .unwrap();
    let args = [
        "project",
        "diff",
        left.to_str().unwrap(),
        right.to_str().unwrap(),
    ];
    assert_eq!(success(command(temp.path(), &args))["equivalent"], true);
    std::fs::write(
        &right,
        "<currentstate a=\"1\" b=\"2\"><value>text</value></currentstate>",
    )
    .unwrap();
    assert_eq!(success(command(temp.path(), &args))["equivalent"], false);
}

#[cfg(unix)]
#[test]
fn active_director_socket_refuses_offline_mutations() {
    use std::os::unix::net::UnixListener;
    let temp = temporary();
    let dir = temp.path().join("profile");
    success(command(&dir, &["--offline-confirmed", "project", "init"]));
    let _listener = UnixListener::bind(dir.join("director.socket")).unwrap();
    let output = command(
        &dir,
        &["--offline-confirmed", "project", "clear", "--quiet"],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Director is running"));
}
