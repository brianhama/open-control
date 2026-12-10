use c4_project::Registry;
use rusqlite::Connection;
use std::{
    path::Path,
    process::{Command, Output},
};

fn run(path: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_registry"))
        .arg("--file")
        .arg(path)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn native_commands_persist_and_update_without_changing_row_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/registry.db");
    assert_eq!(success(run(&path, &["set", "-k", "abc", "-v", "one"])), "");
    let id = Registry::open_read_only(&path)
        .unwrap()
        .entry("abc")
        .unwrap()
        .unwrap()
        .id;
    assert_eq!(
        success(run(&path, &["get", "--key=abc"])),
        "key\tvalue\t\n---\t-----\t\nabc\tone  \t\n"
    );
    success(run(&path, &["set", "--key", "abc", "--value", "two"]));
    let registry = Registry::open_read_only(&path).unwrap();
    let entry = registry.entry("abc").unwrap().unwrap();
    assert_eq!(entry.id, id);
    assert_eq!(entry.value.as_deref(), Some("two"));
    assert_eq!(success(run(&path, &["remove", "-k", "abc"])), "");
    assert_eq!(success(run(&path, &["remove", "-k", "abc"])), "");
    assert_eq!(
        success(run(&path, &["list"])),
        "key\tvalue\t\n---\t-----\t\n"
    );
}

#[test]
fn missing_key_and_null_render_empty_without_inserting_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    assert_eq!(
        success(run(&path, &["get", "-k", "absent"])),
        " key  \tvalue\t\n------\t-----\t\nabsent\t     \t\n"
    );
    let registry = Registry::open_read_only(&path).unwrap();
    assert!(registry.list().unwrap().is_empty());
    Connection::open(&path)
        .unwrap()
        .execute("INSERT INTO registry(key,value) VALUES('nil',NULL)", [])
        .unwrap();
    assert_eq!(
        success(run(&path, &["get", "-k", "nil"])),
        "key\tvalue\t\n---\t-----\t\nnil\t     \t\n"
    );
}

#[test]
fn table_widths_use_bytes_and_native_header_padding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    success(run(&path, &["set", "-k", "abcd", "-v", "123456"]));
    success(run(&path, &["set", "-k", "é", "-v", ""]));
    assert_eq!(
        success(run(&path, &["list"])),
        " key \t value \t\n----\t------\t\nabcd\t123456\t\né  \t      \t\n"
    );
}

#[test]
fn literal_values_and_global_file_option_forms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    let key = "-'quoted'; DROP TABLE registry; -- 🏠";
    let value = "--literal=<&>\nnext line";
    success(
        Command::new(env!("CARGO_BIN_EXE_registry"))
            .args(["set", "-k", key, "-v", value, "-f"])
            .arg(&path)
            .output()
            .unwrap(),
    );
    assert_eq!(
        Registry::open_read_only(&path)
            .unwrap()
            .get(key)
            .unwrap()
            .as_deref(),
        Some(value)
    );
    let output = Command::new(env!("CARGO_BIN_EXE_registry"))
        .arg(format!("--file={}", path.display()))
        .args(["get", "-k", key])
        .output()
        .unwrap();
    assert!(success(output).contains(value));
}

#[test]
fn import_preserves_keys_and_reports_decisions_in_document_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    let xml_path = dir.path().join("vault.xml");
    success(run(&path, &["set", "-k", "keep", "-v", "original"]));
    std::fs::write(
        &xml_path,
        r#"<vault>
      <entry><name>keep</name><value>replacement</value></entry>
      <entry><name>new</name><value><![CDATA[<one>&two]]></value></entry>
      <entry><name>new</name><value>later</value></entry>
      <entry><name>empty</name><value/></entry>
      <entry><value>no name</value></entry>
    </vault>"#,
    )
    .unwrap();
    assert_eq!(
        success(run(
            &path,
            &["import", "-s", xml_path.to_str().unwrap(), "-v"]
        )),
        "\"keep\" already exists -- skipping\nimporting \"new\" as \"<one>&two\"\n\"new\" already exists -- skipping\n"
    );
    let registry = Registry::open_read_only(&path).unwrap();
    assert_eq!(registry.get("keep").unwrap().as_deref(), Some("original"));
    assert_eq!(registry.get("new").unwrap().as_deref(), Some("<one>&two"));
    assert_eq!(registry.list().unwrap().len(), 2);
    assert_eq!(
        success(run(
            &path,
            &["import", "--source", xml_path.to_str().unwrap()]
        )),
        ""
    );
}

#[test]
fn invalid_arguments_help_and_bad_xml_do_not_create_a_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    for args in [
        vec![],
        vec!["--help"],
        vec!["get", "--help"],
        vec!["unknown"],
        vec!["get"],
        vec!["set", "-k", "foo"],
        vec!["set", "-k", "", "-v", "foo"],
        vec!["list", "--unexpected"],
        vec!["get", "-k", "a", "-k", "b"],
    ] {
        let output = run(&path, &args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(!path.exists(), "{args:?}");
    }
    let xml_path = dir.path().join("bad.xml");
    for xml in [
        None,
        Some("<vault>"),
        Some("<!DOCTYPE v [<!ENTITY x 'hi'>]><v>&x;</v>"),
    ] {
        if let Some(xml) = xml {
            std::fs::write(&xml_path, xml).unwrap();
        }
        let output = run(&path, &["import", "-s", xml_path.to_str().unwrap()]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!(
                "ERROR: could not parse source file: {}\n",
                xml_path.display()
            )
        );
        assert!(!path.exists());
    }
}

#[test]
fn import_failure_rolls_back_and_emits_no_success_messages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    Registry::create(&path).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_bad BEFORE INSERT ON registry
        WHEN new.key='bad' BEGIN SELECT RAISE(ABORT,'rejected'); END;",
        )
        .unwrap();
    let xml_path = dir.path().join("vault.xml");
    std::fs::write(
        &xml_path,
        "<v><e><name>good</name><value>1</value></e><e><name>bad</name><value>2</value></e></v>",
    )
    .unwrap();
    let output = run(&path, &["import", "-s", xml_path.to_str().unwrap(), "-v"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
    assert!(
        Registry::open_read_only(&path)
            .unwrap()
            .list()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn incompatible_existing_files_are_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry.db");
    std::fs::write(&path, b"unrelated data").unwrap();
    let output = run(&path, &["set", "-k", "key", "-v", "value"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read(&path).unwrap(), b"unrelated data");
}
