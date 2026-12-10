use c4_project::{
    DEFAULT_REGISTRY_IMPORT_PATH, DEFAULT_REGISTRY_PATH, Registry, RegistryImport,
    registry::REGISTRY_SCHEMA,
};
use rusqlite::{Connection, params};

#[test]
fn recovered_schema_and_crud_preserve_literal_keys_and_values() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested/registry.db");
    let mut registry = Registry::create(&path).unwrap();
    assert!(!registry.is_read_only());
    assert_eq!(DEFAULT_REGISTRY_PATH, "/opt/control4/etc/registry.db");
    assert_eq!(DEFAULT_REGISTRY_IMPORT_PATH, "/etc/url_vault.xml");
    assert!(registry.list().unwrap().is_empty());
    assert_eq!(registry.get("missing").unwrap(), None);
    assert_eq!(registry.entry("missing").unwrap(), None);
    assert!(!registry.remove("missing").unwrap());

    let key = "quoted' key; DROP TABLE registry; -- 🏠";
    let value = "https://example.invalid/a?x='&y=<tag>\n\0raw";
    let initial = registry.set(key, value).unwrap();
    assert_eq!(initial.key, key);
    assert_eq!(initial.value.as_deref(), Some(value));
    assert_eq!(registry.get(key).unwrap().as_deref(), Some(value));
    assert!(registry.contains(key).unwrap());
    assert!(!registry.contains("QUOTED' key").unwrap());
    let changed = registry.set(key, "").unwrap();
    assert_eq!(changed.id, initial.id);
    assert_eq!(changed.value.as_deref(), Some(""));
    assert!(registry.set("", "not accepted").is_err());
    assert_eq!(registry.list().unwrap(), vec![changed]);

    let sql = Connection::open(&path).unwrap();
    let schema: String = sql
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='registry'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        schema.trim_end_matches(';'),
        REGISTRY_SCHEMA.trim_end_matches(';')
    );
    let columns = sql
        .prepare("SELECT name,type,\"notnull\",pk FROM pragma_table_info('registry')")
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        columns,
        vec![
            ("id".into(), "INTEGER".into(), 1, 1),
            ("key".into(), "TEXT".into(), 1, 0),
            ("value".into(), "TEXT".into(), 0, 0),
        ]
    );
    assert!(registry.remove(key).unwrap());
    assert!(!registry.contains(key).unwrap());
    assert!(!registry.remove(key).unwrap());
}

#[test]
fn updates_keep_row_identity_unknown_columns_foreign_keys_and_native_update_path() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(REGISTRY_SCHEMA).unwrap();
    sql.execute_batch(
        "ALTER TABLE registry ADD COLUMN future BLOB DEFAULT X'00FF';
        CREATE TABLE consumers(registry_id INTEGER REFERENCES registry(id));
        CREATE TABLE unrelated(value BLOB);
        INSERT INTO unrelated VALUES(X'ABCDEF');
        INSERT INTO registry(id,key,value) VALUES(41,'original',NULL);
        INSERT INTO consumers VALUES(41);
        CREATE TRIGGER reject_duplicate_insert BEFORE INSERT ON registry
        WHEN new.key='original' BEGIN SELECT RAISE(ABORT,'must update in place'); END;",
    )
    .unwrap();
    let mut registry = Registry::open_existing(&path).unwrap();
    assert!(registry.contains("original").unwrap());
    assert_eq!(registry.get("original").unwrap(), None);
    assert_eq!(registry.entry("original").unwrap().unwrap().value, None);
    let result = registry.set("original", "updated").unwrap();
    assert_eq!(result.id, 41);
    assert_eq!(result.value.as_deref(), Some("updated"));
    assert_eq!(
        sql.query_row("SELECT future FROM registry WHERE id=41", [], |row| row
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        [0, 255]
    );
    assert_eq!(
        sql.query_row("SELECT value FROM unrelated", [], |row| row
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        [0xab, 0xcd, 0xef]
    );
    assert!(registry.remove("original").is_err());
    assert_eq!(registry.entry("original").unwrap().unwrap().id, 41);
    let inserted = registry.set("next", "value").unwrap();
    assert!(inserted.id > 41);
    assert_eq!(
        registry
            .list()
            .unwrap()
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        [41, inserted.id]
    );
}

#[test]
fn xml_merge_decodes_text_skips_empty_and_existing_and_keeps_first_duplicate() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    let mut registry = Registry::create(&path).unwrap();
    let original = registry.set("keep", "original").unwrap();
    let imported = registry
        .import_xml(
            r#"<vault>
        <entry><name>keep</name><value>replacement</value></entry>
        <anything><name>new &amp; ' quoted</name><value><![CDATA[x<y&&z]]></value></anything>
        <entry><name>new &amp; ' quoted</name><value>later</value></entry>
        <entry><name></name><value>missing key</value></entry>
        <entry><name>missing-value</name></entry>
        <entry><name>  </name><value> </value></entry>
        <entry><name>empty-value</name><value/></entry>
        <outer><entry><name>nested</name><value>ignored</value></entry></outer>
    </vault>"#,
        )
        .unwrap();
    assert_eq!(
        imported,
        RegistryImport {
            inserted: 2,
            skipped_existing: 2,
            skipped_empty: 4
        }
    );
    assert_eq!(registry.entry("keep").unwrap(), Some(original));
    assert_eq!(
        registry.get("new & ' quoted").unwrap().as_deref(),
        Some("x<y&&z")
    );
    assert_eq!(registry.get("  ").unwrap().as_deref(), Some(" "));
    assert!(!registry.contains("nested").unwrap());
    assert!(!registry.contains("empty-value").unwrap());
    let repeat = registry
        .import_xml("<vault><entry><name>keep</name><value>new</value></entry></vault>")
        .unwrap();
    assert_eq!(repeat.skipped_existing, 1);
    assert_eq!(repeat.inserted, 0);
}

#[test]
fn existing_non_text_values_are_not_decoded_to_test_presence_or_import() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    let mut registry = Registry::create(&path).unwrap();
    let sql = Connection::open(&path).unwrap();
    sql.execute(
        "INSERT INTO registry(key,value) VALUES(?1,?2)",
        params!["opaque", vec![0xff_u8, 0x00]],
    )
    .unwrap();
    assert!(registry.contains("opaque").unwrap());
    assert!(registry.get("opaque").is_err());
    let result = registry
        .import_xml("<vault><entry><name>opaque</name><value>replace?</value></entry></vault>")
        .unwrap();
    assert_eq!(result.skipped_existing, 1);
    assert_eq!(
        sql.query_row("SELECT value FROM registry WHERE key='opaque'", [], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .unwrap(),
        [0xff, 0]
    );
    assert_eq!(
        registry
            .set("opaque", "deliberately changed")
            .unwrap()
            .value
            .as_deref(),
        Some("deliberately changed")
    );
}

#[test]
fn import_database_failure_rolls_back_all_rows_and_trigger_effects() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    let mut registry = Registry::create(&path).unwrap();
    registry.set("keep", "unchanged").unwrap();
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TABLE audit(key TEXT);
        CREATE TRIGGER audit_insert AFTER INSERT ON registry BEGIN INSERT INTO audit VALUES(new.key); END;
        CREATE TRIGGER reject_import BEFORE INSERT ON registry WHEN new.key='reject'
        BEGIN SELECT RAISE(ABORT,'synthetic import constraint'); END;").unwrap();
    assert!(
        registry
            .import_xml(
                "<vault>
        <entry><name>first</name><value>must roll back</value></entry>
        <entry><name>reject</name><value>constraint</value></entry>
        </vault>"
            )
            .is_err()
    );
    assert!(!registry.contains("first").unwrap());
    assert!(!registry.contains("reject").unwrap());
    assert_eq!(registry.get("keep").unwrap().as_deref(), Some("unchanged"));
    assert_eq!(
        sql.query_row("SELECT count(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(
        registry
            .import_xml("<vault><entry><name>bad</name><value>x</value></entry>")
            .is_err()
    );
    assert!(!registry.contains("bad").unwrap());
    assert!(
        registry
            .import_xml("<!DOCTYPE vault [<!ENTITY value 'external policy'>]><vault/>")
            .is_err()
    );
}

#[test]
fn read_only_and_missing_opens_preserve_sources_and_never_create_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    {
        let mut registry = Registry::create(&path).unwrap();
        registry.set("key", "value").unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    let mut registry = Registry::open_read_only(&path).unwrap();
    assert!(registry.is_read_only());
    assert_eq!(registry.get("key").unwrap().as_deref(), Some("value"));
    assert_eq!(registry.list().unwrap().len(), 1);
    assert!(registry.set("key", "changed").is_err());
    assert!(registry.remove("key").is_err());
    assert!(registry.import_xml("<vault/>").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let missing = directory.path().join("missing.db");
    assert!(Registry::open_read_only(&missing).is_err());
    assert!(Registry::open_existing(&missing).is_err());
    assert!(!missing.exists());
    assert!(Registry::open_existing("").is_err());
    assert!(Registry::create(":memory:").is_err());
}

#[test]
fn creation_refuses_existing_destination_and_schema_validation_never_migrates() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("existing.db");
    std::fs::write(&path, b"deliberately not SQLite").unwrap();
    assert!(Registry::create(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"deliberately not SQLite");
    for (index, schema) in [
        "CREATE TABLE other(value TEXT); CREATE VIEW registry AS SELECT 1 id,'key' key,'value' value;",
        "CREATE TABLE registry(id INTEGER NOT NULL PRIMARY KEY,key TEXT NOT NULL,value TEXT);",
        "CREATE TABLE registry(id INTEGER NOT NULL PRIMARY KEY,key TEXT NOT NULL UNIQUE,value TEXT NOT NULL);",
        "CREATE TABLE registry(id INTEGER NOT NULL PRIMARY KEY,key TEXT COLLATE NOCASE NOT NULL UNIQUE,value TEXT);",
    ].iter().enumerate() {
        let path = directory.path().join(format!("unsupported-{index}.db"));
        Connection::open(&path).unwrap().execute_batch(schema).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(Registry::open_existing(&path).is_err());
        assert!(Registry::open_read_only(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn explicit_xml_file_import_does_not_fall_back_to_native_default() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registry.db");
    let xml = directory.path().join("chosen.xml");
    std::fs::write(
        &xml,
        "<vault><entry><name>file</name><value>&lt;chosen&gt;</value></entry></vault>",
    )
    .unwrap();
    let mut registry = Registry::create(&path).unwrap();
    assert_eq!(registry.import_xml_file(&xml).unwrap().inserted, 1);
    assert_eq!(registry.get("file").unwrap().as_deref(), Some("<chosen>"));
    assert!(
        registry
            .import_xml_file(directory.path().join("missing.xml"))
            .is_err()
    );
    std::fs::write(&xml, [0xff]).unwrap();
    assert!(registry.import_xml_file(&xml).is_err());
    assert_eq!(registry.list().unwrap().len(), 1);
}
