use c4_project::{
    bundle::ProjectBundlePaths,
    initialize::create_native_profile,
    native_xml::{NativeXmlLimits, import_native_xml},
    native_xml_export::{NativeXmlExportError, export_native_xml},
};
use rusqlite::{Connection, params_from_iter, types::Value as Sql};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn fixture(parent: &Path, populated: bool) -> ProjectBundlePaths {
    let directory = parent.join("native");
    let created = create_native_profile(&directory).unwrap();
    let paths = ProjectBundlePaths {
        project: created.paths.project,
        state: created.paths.state,
        system: created.paths.system,
    };
    if populated {
        let native: Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/project-format/native-roundtrip.json"
        ))
        .unwrap();
        for (name, path) in [
            ("project.db", &paths.project),
            ("state.db", &paths.state),
            ("system.db", &paths.system),
        ] {
            let connection = Connection::open(path).unwrap();
            // Fixture rows are grouped alphabetically in the fixture report;
            // defer relationship validation until every fixture table is filled.
            connection
                .execute_batch("PRAGMA foreign_keys=OFF;")
                .unwrap();
            for (table, rows) in native["roundtrip_rows"][name].as_object().unwrap() {
                for row in rows.as_array().unwrap() {
                    let values: Vec<Sql> = row
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|value| match value {
                            Value::Null => Sql::Null,
                            Value::String(value) => Sql::Text(value.clone()),
                            Value::Number(value) => Sql::Integer(value.as_i64().unwrap()),
                            _ => panic!("unexpected synthetic fixture cell"),
                        })
                        .collect();
                    let table = table.replace('"', "\"\"");
                    let placeholders = std::iter::repeat_n("?", values.len())
                        .collect::<Vec<_>>()
                        .join(",");
                    connection
                        .execute(
                            &format!("INSERT INTO \"{table}\" VALUES({placeholders})"),
                            params_from_iter(values),
                        )
                        .unwrap();
                }
            }
            let violations: i64 = connection
                .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(violations, 0);
        }
    }
    paths
}
fn temporary() -> (tempfile::TempDir, std::path::PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    (temporary, root)
}

#[test]
fn empty_export_matches_actual_original_bytes_and_does_not_create_any_source_rows() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root, false);
    let exported = export_native_xml(&paths, NativeXmlLimits::default()).unwrap();
    assert_eq!(
        exported.xml,
        include_str!("../../../docs/evidence/project-format/native-empty.xml")
    );
    assert_eq!(exported.items, 0);
    assert_eq!(exported.reference_profile, "3.3.3.660628-res");
    assert_eq!(
        Connection::open(paths.project)
            .unwrap()
            .query_row("SELECT count(*) FROM project_settings", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn representative_export_matches_native_bytes_and_keeps_all_source_files_unchanged() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root, true);
    let hashes = [&paths.project, &paths.state, &paths.system]
        .map(|path| Sha256::digest(fs::read(path).unwrap()));
    let exported = export_native_xml(&paths, NativeXmlLimits::default()).unwrap();
    assert_eq!(
        exported.xml,
        include_str!("../../../docs/evidence/project-format/native-reexport.xml")
    );
    assert_eq!(exported.items, 6);
    for (index, path) in [&paths.project, &paths.state, &paths.system]
        .into_iter()
        .enumerate()
    {
        assert_eq!(Sha256::digest(fs::read(path).unwrap()), hashes[index]);
    }
    assert_eq!(fs::read_dir(root.join("native")).unwrap().count(), 4);
}

#[test]
fn unsupported_programming_plugin_and_system_rows_are_never_silently_discarded() {
    for (name, sql) in [
        (
            "project",
            "INSERT INTO code_items(id,code_item_id,event_id,parent_id,position,item_id,type) VALUES(1,1,1,0,0,10,1)",
        ),
        (
            "state",
            "INSERT INTO plugin_state(id,plugin_name,name,value) VALUES(1,'plugin','key','value')",
        ),
        (
            "system",
            "INSERT INTO agents(id,name,library) VALUES(1,'Synthetic agent','agent.c4l')",
        ),
    ] {
        let (_temporary, root) = temporary();
        let paths = fixture(&root, true);
        let path = match name {
            "project" => &paths.project,
            "state" => &paths.state,
            _ => &paths.system,
        };
        Connection::open(path).unwrap().execute_batch(sql).unwrap();
        assert!(matches!(
            export_native_xml(&paths, NativeXmlLimits::default()),
            Err(NativeXmlExportError::Unsupported(_))
        ));
    }
}

#[test]
fn unknown_columns_tables_settings_and_unmeasured_item_types_fail_explicitly() {
    for sql in [
        "ALTER TABLE items ADD COLUMN future TEXT",
        "CREATE TABLE future(value TEXT)",
        "INSERT INTO project_settings(name,value) VALUES('future','retained source')",
        "UPDATE project_settings SET value='unrepresented name' WHERE name='project_name'",
        "UPDATE items SET type=8 WHERE id=10",
        "UPDATE items SET parent_id=999 WHERE id=10",
        "UPDATE items SET parent_id=10 WHERE id=4",
    ] {
        let (_temporary, root) = temporary();
        let paths = fixture(&root, true);
        Connection::open(&paths.project)
            .unwrap()
            .execute_batch(&format!("PRAGMA foreign_keys=OFF;{sql}"))
            .unwrap();
        assert!(
            export_native_xml(&paths, NativeXmlLimits::default()).is_err(),
            "{sql}"
        );
    }
}

#[test]
fn invalid_property_names_xml_controls_non_utf8_and_orphans_cannot_produce_an_export() {
    for (name, sql) in [
        ("project", "UPDATE item_properties SET name='bad name'"),
        ("project", "UPDATE item_properties SET name='bad:name'"),
        (
            "project",
            "UPDATE item_properties SET name='x injected=\"value\"'",
        ),
        (
            "project",
            "UPDATE item_properties SET name=replace(hex(zeroblob(128)), '0', 'x')",
        ),
        (
            "project",
            "UPDATE item_properties SET value=CAST(X'FF' AS TEXT)",
        ),
        ("project", "UPDATE item_properties SET value=char(0)"),
        ("project", "UPDATE item_properties SET value=NULL"),
        ("project", "UPDATE bound_consumers SET bound_classes=''"),
        ("project", "UPDATE events SET item_id=999"),
        ("project", "UPDATE bound_consumers SET parent_id=999"),
        ("state", "UPDATE item_state SET item_id=999"),
        ("state", "UPDATE item_state SET value=X'00FF'"),
    ] {
        let (_temporary, root) = temporary();
        let paths = fixture(&root, true);
        let path = if name == "project" {
            &paths.project
        } else {
            &paths.state
        };
        Connection::open(path)
            .unwrap()
            .execute_batch(&format!("PRAGMA foreign_keys=OFF;{sql}"))
            .unwrap();
        assert!(
            export_native_xml(&paths, NativeXmlLimits::default()).is_err(),
            "{sql}"
        );
    }
}

#[test]
fn byte_node_item_and_depth_limits_fail_without_partial_output() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root, true);
    for limits in [
        NativeXmlLimits {
            max_bytes: 128,
            ..Default::default()
        },
        NativeXmlLimits {
            max_nodes: 3,
            ..Default::default()
        },
        NativeXmlLimits {
            max_items: 1,
            ..Default::default()
        },
        NativeXmlLimits {
            max_items: 6,
            ..Default::default()
        },
        NativeXmlLimits {
            max_depth: 4,
            ..Default::default()
        },
        NativeXmlLimits {
            max_depth: 129,
            ..Default::default()
        },
    ] {
        assert!(export_native_xml(&paths, limits).is_err());
    }
}

#[test]
fn text_and_attribute_escaping_preserve_valid_unicode_quotes_and_line_controls() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root, true);
    let value = "quote\" & <🦀>\r\n\t";
    Connection::open(&paths.project)
        .unwrap()
        .execute(
            "UPDATE variables SET name=?1,value=?1,description=?1 WHERE id=1",
            [value],
        )
        .unwrap();
    let result = export_native_xml(&paths, NativeXmlLimits::default()).unwrap();
    let document = roxmltree::Document::parse(&result.xml).unwrap();
    let variable = document
        .descendants()
        .find(|node| node.has_tag_name("variable") && node.attribute("deviceid") == Some("100001"))
        .unwrap();
    assert_eq!(variable.attribute("name"), Some(value));
    assert_eq!(variable.attribute("description"), Some(value));
    assert_eq!(variable.text(), Some(value));
}

#[test]
fn unicode_property_element_names_survive_export_and_import() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root, true);
    let name = "温度_é";
    Connection::open(&paths.project)
        .unwrap()
        .execute("UPDATE item_properties SET name=?1", [name])
        .unwrap();
    let exported = export_native_xml(&paths, NativeXmlLimits::default()).unwrap();
    let document = roxmltree::Document::parse(&exported.xml).unwrap();
    assert!(document.descendants().any(|node| node.has_tag_name(name)));
    let restored = import_native_xml(
        &exported.xml,
        root.join("restored"),
        NativeXmlLimits::default(),
    )
    .unwrap();
    let restored_paths = ProjectBundlePaths {
        project: restored.paths.project,
        state: restored.paths.state,
        system: restored.paths.system,
    };
    let property: String = Connection::open(&restored_paths.project)
        .unwrap()
        .query_row("SELECT name FROM item_properties", [], |row| row.get(0))
        .unwrap();
    assert_eq!(property, name);
    assert_eq!(
        export_native_xml(&restored_paths, NativeXmlLimits::default())
            .unwrap()
            .xml,
        exported.xml
    );
}
