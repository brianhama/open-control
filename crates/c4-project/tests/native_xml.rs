use c4_project::native_xml::{
    IMPORT_MARKER, NativeXmlDocument, NativeXmlLimits, import_native_xml,
};
use rusqlite::{Connection, types::ValueRef};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const SYNTHETIC: &str = include_str!("../../../docs/evidence/project-format/native-synthetic.xml");
const EMPTY: &str = include_str!("../../../docs/evidence/project-format/native-empty.xml");
const NATIVE: &str = include_str!("../../../docs/evidence/project-format/native-roundtrip.json");
fn temporary() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    (temp, parent.join("imported"))
}
fn rows(path: &Path, table: &str) -> Value {
    let db = Connection::open(path).unwrap();
    let mut statement = db
        .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))
        .unwrap();
    let count = statement.column_count();
    let data = statement
        .query_map([], |row| {
            let mut result = Vec::new();
            for index in 0..count {
                result.push(match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(v) => json!(v),
                    ValueRef::Real(v) => json!(v),
                    ValueRef::Text(v) => json!(std::str::from_utf8(v).unwrap()),
                    ValueRef::Blob(v) => json!(v),
                });
            }
            Ok(Value::Array(result))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    Value::Array(data)
}
fn normalize_items(value: &mut Value) {
    for row in value.as_array_mut().unwrap() {
        if row[0] == json!(100001) {
            row[7] = json!("DYNAMIC_TIMESTAMP");
        }
    }
}

#[test]
fn native_xml_import_matches_all_measured_native_rows_and_private_publication() {
    let (_temp, destination) = temporary();
    let receipt = import_native_xml(SYNTHETIC, &destination, NativeXmlLimits::default()).unwrap();
    assert_eq!(receipt.summary.items, 7);
    assert_eq!(receipt.summary.variables, 2);
    let expected: Value = serde_json::from_str(NATIVE).unwrap();
    for name in ["project.db", "state.db", "system.db"] {
        for (table, expected_rows) in expected["roundtrip_rows"][name].as_object().unwrap() {
            let mut expected_rows = expected_rows.clone();
            let mut actual = rows(&destination.join(name), table);
            if table == "items" {
                normalize_items(&mut expected_rows);
                normalize_items(&mut actual);
            }
            assert_eq!(actual, expected_rows, "{name}/{table}");
        }
    }
    assert!(receipt.completion_marker.exists());
    assert!(
        !destination
            .join(c4_project::initialize::COMPLETION_MARKER)
            .exists()
    );
    let marker = fs::read_to_string(receipt.completion_marker).unwrap();
    assert!(!marker.contains("before") && !marker.contains("Synthetic"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for name in ["project.db", "state.db", "system.db", IMPORT_MARKER] {
            assert_eq!(
                fs::metadata(destination.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn empty_import_materializes_only_native_reserved_agent_and_current_counter() {
    let (_temp, destination) = temporary();
    let receipt = import_native_xml(EMPTY, &destination, NativeXmlLimits::default()).unwrap();
    assert_eq!(receipt.summary.items, 1);
    let db = Connection::open(&receipt.paths.project).unwrap();
    let row: (i64, String, i64, String) = db
        .query_row("SELECT id,name,type,driver_file FROM items", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap();
    assert_eq!(
        row,
        (100001, "Fake Variable Agent".into(), 9, String::new())
    );
    assert_eq!(
        rows(&receipt.paths.project, "project_settings"),
        json!([[1, "current_item_id", "1"]])
    );
}

#[test]
fn native_import_sibling_order_uses_measured_odd_positions() {
    let source = include_str!("../../../docs/evidence/project-format/native-siblings.xml");
    let expected: Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/project-format/native-edge-cases.json"
    ))
    .unwrap();
    let (_temp, destination) = temporary();
    let receipt = import_native_xml(source, &destination, NativeXmlLimits::default()).unwrap();
    let actual = rows(&receipt.paths.project, "items")
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row[1] == json!(10))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(Value::Array(actual), expected["imported_siblings"]);
}

#[test]
fn unsupported_and_ambiguous_xml_never_creates_destination() {
    let cases=[
        SYNTHETIC.replace("<plugins/>","<plugins>private payload</plugins>"),
        SYNTHETIC.replacen("<itemdata/>","<itemdata>private payload</itemdata>",1),
        SYNTHETIC.replace("<variables>","<variables>private payload"),
        SYNTHETIC.replace("<project_info/>","<project_info>unmodeled info</project_info>"),
        SYNTHETIC.replace("<uuid>","<project_name>unrepresented</project_name><uuid>"),
        SYNTHETIC.replace("<nominal_voltage>120</nominal_voltage>","<nominal_voltage>invalid</nominal_voltage>"),
        SYNTHETIC.replace("<type>2</type>","<type>2</type><state>unmodeled</state>"),
        SYNTHETIC.replace("<c4i>synthetic.c4i</c4i>","<c4i/>"),
        SYNTHETIC.replace("<addresstype>1</addresstype>","<addresstype>0</addresstype>"),
        SYNTHETIC.replace("majorversion=\"3\"","majorversion=\"4\""),
        SYNTHETIC.replace("<plugins/>","<plugins><plugin/></plugins>"),
        SYNTHETIC.replace("<eventid>38</eventid>","<eventid>38</eventid><codeitem/>"),
        SYNTHETIC.replace("<state>","<state binary=\"1\">"),
        SYNTHETIC.replace("<name>Synthetic site</name>","<name>Synthetic site</name><unknown/>"),
        SYNTHETIC.replace("<id>2</id>","<id>1</id>"),
        SYNTHETIC.replace("<id>2</id>","<id>100001</id>"),
        SYNTHETIC.replace("<iditemcurrent>250</iditemcurrent>","<iditemcurrent>250</iditemcurrent><iditemcurrent>251</iditemcurrent>"),
        SYNTHETIC.replace("<boundclass>CLASS_A CLASS_B</boundclass>","<boundclass>A</boundclass><boundclass>B</boundclass>"),
        SYNTHETIC.replace("<currentstate>","<currentstate xmlns=\"urn:unmeasured\">"),
        "<!DOCTYPE currentstate [<!ENTITY e SYSTEM 'file:///etc/passwd'>]><currentstate>&e;</currentstate>".into(),
    ];
    for xml in cases {
        let (_temp, destination) = temporary();
        assert!(import_native_xml(&xml, &destination, NativeXmlLimits::default()).is_err());
        assert!(!destination.exists());
    }
}

#[test]
fn strict_limits_apply_before_filesystem_mutation() {
    for limits in [
        NativeXmlLimits {
            max_bytes: 32,
            ..Default::default()
        },
        NativeXmlLimits {
            max_nodes: 4,
            ..Default::default()
        },
        NativeXmlLimits {
            max_depth: 3,
            ..Default::default()
        },
        NativeXmlLimits {
            max_items: 2,
            ..Default::default()
        },
        NativeXmlLimits {
            max_depth: 129,
            ..Default::default()
        },
    ] {
        let (_temp, destination) = temporary();
        assert!(import_native_xml(SYNTHETIC, &destination, limits).is_err());
        assert!(!destination.exists());
    }
}

#[test]
fn no_clobber_and_symbolic_link_ancestors_are_rejected() {
    let (temp, destination) = temporary();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("retain"), "unchanged").unwrap();
    assert!(import_native_xml(EMPTY, &destination, NativeXmlLimits::default()).is_err());
    assert_eq!(
        fs::read_to_string(destination.join("retain")).unwrap(),
        "unchanged"
    );
    #[cfg(unix)]
    {
        let parent = temp.path().canonicalize().unwrap();
        let alias = parent.join("alias");
        std::os::unix::fs::symlink(&destination, &alias).unwrap();
        assert!(import_native_xml(EMPTY, alias.join("new"), NativeXmlLimits::default()).is_err());
        assert!(!destination.join("new").exists());
    }
}

#[test]
fn concurrent_importers_publish_one_complete_profile_without_merging() {
    let (_temp, destination) = temporary();
    let results = std::thread::scope(|scope| {
        let first =
            scope.spawn(|| import_native_xml(SYNTHETIC, &destination, NativeXmlLimits::default()));
        let second =
            scope.spawn(|| import_native_xml(EMPTY, &destination, NativeXmlLimits::default()));
        [
            first.join().unwrap().is_ok(),
            second.join().unwrap().is_ok(),
        ]
    });
    assert_ne!(results[0], results[1]);
    assert!(destination.join(IMPORT_MARKER).is_file());
    for name in ["project.db", "state.db", "system.db"] {
        let db = Connection::open(destination.join(name)).unwrap();
        assert_eq!(
            db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
    }
}

#[test]
fn parsing_does_not_run_driver_or_programming_sources() {
    let document = NativeXmlDocument::parse(SYNTHETIC, NativeXmlLimits::default()).unwrap();
    assert_eq!(document.summary().state_values, 2);
    let with_comment =
        SYNTHETIC.replace("before &lt;&amp;&gt;", "before<!--ignored--> &lt;&amp;&gt;");
    let (_temp, destination) = temporary();
    let receipt =
        import_native_xml(&with_comment, &destination, NativeXmlLimits::default()).unwrap();
    assert_eq!(
        rows(&receipt.paths.project, "variables")[0][4],
        json!("before <&>")
    );
}
