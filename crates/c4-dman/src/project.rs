use crate::{Result, config::Config, read_bounded};
use c4_project::{Database, Project, initialize, maintenance, native_xml, native_xml_export};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

const DATABASES: [&str; 3] = ["project.db", "state.db", "system.db"];

pub fn initialize(config: &Config) -> Result<Value> {
    if !config.state_dir.exists() {
        return Ok(serde_json::to_value(initialize::create_native_profile(
            &config.state_dir,
        )?)?);
    }
    // Validate all existing databases before publishing any missing ones.
    for name in DATABASES {
        let path = config.state_dir.join(name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_file() {
                    return Err(
                        format!("{} must be a regular working database", path.display()).into(),
                    );
                }
                validate_schema(&path, name)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let staging = tempfile::Builder::new()
        .prefix(".dman-init-")
        .tempdir_in(&config.state_dir)?;
    let profile = staging.path().join("profile");
    initialize::create_native_profile(&profile)?;
    let mut created = Vec::new();
    for name in DATABASES {
        let target = config.state_dir.join(name);
        if target.try_exists()? {
            continue;
        }
        if let Err(error) = fs::hard_link(profile.join(name), &target) {
            return Err(format!(
                "initialization failed publishing {name}: {error}; already published: {created:?}"
            )
            .into());
        }
        created.push(name);
    }
    File::open(&config.state_dir)?.sync_all()?;
    Ok(
        json!({"scope":"native_empty_schema", "created":created, "directory":config.state_dir,
        "reference_profile":initialize::REFERENCE_PROFILE}),
    )
}

fn validate_schema(path: &Path, name: &str) -> Result<()> {
    let db = Database::open_read_only(path)?;
    let summary = db.inspect()?;
    let expected = if name == "project.db" { 4 } else { 0 };
    if summary.user_version != expected || summary.application_id != 0 {
        return Err(
            format!("unsupported schema identity in {name}; migration is not implemented").into(),
        );
    }
    // Check the complete schema against the supported profile. Existing data is
    // preserved; unsupported extensions or migrations are never guessed.
    let sql = match name {
        "project.db" => include_str!("../../c4-project/src/schema/native_3_3_3/project.sql"),
        "state.db" => include_str!("../../c4-project/src/schema/native_3_3_3/state.sql"),
        "system.db" => include_str!("../../c4-project/src/schema/native_3_3_3/system.sql"),
        _ => unreachable!(),
    };
    let expected_db = Connection::open_in_memory()?;
    expected_db.execute_batch(sql)?;
    let existing = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let schema = |db: &Connection| -> rusqlite::Result<Vec<(String, String, String)>> {
        db.prepare("SELECT type,name,coalesce(sql,'') FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
    };
    if schema(&existing)? != schema(&expected_db)? {
        return Err(
            format!("unsupported schema in {name}; existing database was not modified").into(),
        );
    }
    Ok(())
}

pub fn clear(config: &Config) -> Result<Value> {
    // Prepare replacements before destructive work and validate preserved system.
    validate_schema(&config.system(), "system.db")?;
    let staging = tempfile::Builder::new()
        .prefix(".dman-clear-")
        .tempdir_in(&config.state_dir)?;
    let profile = staging.path().join("profile");
    initialize::create_native_profile(&profile)?;
    let paths = maintenance::ProjectClearPaths {
        system: config.system(),
        project: config.project(),
        state: config.state(),
        identity: config.state_dir.join("identity.db"),
    };
    let report = maintenance::clear_project(
        &paths,
        || config.director_running(),
        |_| Ok(true),
        |paths| -> Result<()> {
            fs::hard_link(profile.join("project.db"), &paths.project)?;
            fs::hard_link(profile.join("state.db"), &paths.state)?;
            File::open(&config.state_dir)?.sync_all()?;
            Ok(())
        },
    );
    if !report.succeeded() {
        return Err(format!("project clear failed: {}", serde_json::to_string(&report)?).into());
    }
    // Old completion markers describe old content; do not leave misleading
    // import/initialization receipts after successfully replacing databases.
    for marker in [initialize::COMPLETION_MARKER, "imported.c4state"] {
        let path = config.state_dir.join(marker);
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(
                    format!("project cleared but obsolete marker cleanup failed: {e}").into(),
                );
            }
        }
    }
    Ok(serde_json::to_value(report)?)
}

pub fn export(config: &Config, output: &Path) -> Result<Value> {
    let exported = native_xml_export::export_native_xml(
        &config.paths(),
        native_xml::NativeXmlLimits::default(),
    )?;
    // Stage in the output directory and publish without replacing an existing file.
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(exported.xml.as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(output)?;
    Ok(
        json!({"written_to":output,"bytes":exported.xml.len(),"items":exported.items,
        "reference_profile":exported.reference_profile}),
    )
}

pub fn import(config: &Config, input: &Path, coerce: bool) -> Result<Value> {
    if coerce {
        return Err("in-place/coerced import is not implemented; select a new --state-dir to preserve the existing project".into());
    }
    let limits = native_xml::NativeXmlLimits::default();
    let bytes = read_bounded(input, limits.max_bytes)?;
    if bytes.starts_with(b"PK\x03\x04") {
        Ok(serde_json::to_value(native_xml::import_native_c4p(
            &bytes,
            &config.state_dir,
            limits,
        )?)?)
    } else {
        Ok(serde_json::to_value(native_xml::import_native_xml(
            std::str::from_utf8(&bytes)?,
            &config.state_dir,
            limits,
        )?)?)
    }
}

pub fn check(config: &Config) -> Result<Value> {
    let mut databases = Vec::new();
    for name in DATABASES {
        let path = config.state_dir.join(name);
        let db = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        let mut integrity = db.prepare("PRAGMA integrity_check(100)")?;
        let findings: Vec<String> = integrity
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let foreign_key_errors: usize =
            db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        if findings != ["ok"] || foreign_key_errors != 0 {
            return Err(format!("{name} failed integrity checks: {findings:?}; foreign-key errors: {foreign_key_errors}").into());
        }
        databases.push(json!({"database":name,"integrity":"ok","foreign_key_errors":0}));
    }
    let programming = Project::load(config.project())?.audit_programming()?;
    Ok(json!({"scope":"offline_sqlite_check", "databases":databases,"programming":programming}))
}

#[derive(Debug, PartialEq, Eq)]
enum XmlNode {
    Element(String, Vec<(String, String)>, Vec<XmlNode>),
    Text(String),
}

fn normalized(node: roxmltree::Node<'_, '_>, depth: usize) -> Result<XmlNode> {
    if depth > 64 {
        return Err("XML comparison exceeds 64 levels".into());
    }
    if node.tag_name().namespace().is_some() || node.attributes().any(|a| a.namespace().is_some()) {
        return Err("namespaced XML comparison is unsupported".into());
    }
    let mut attributes: Vec<_> = node
        .attributes()
        .map(|a| (a.name().to_owned(), a.value().to_owned()))
        .collect();
    attributes.sort();
    let has_elements = node.children().any(|n| n.is_element());
    let mut children = Vec::new();
    for child in node.children() {
        if child.is_element() {
            children.push(normalized(child, depth + 1)?);
        } else if child.is_text() {
            let text = child.text().unwrap_or("");
            if has_elements && text.trim().is_empty() {
                continue;
            }
            if let Some(XmlNode::Text(previous)) = children.last_mut() {
                previous.push_str(text);
            } else {
                children.push(XmlNode::Text(text.to_owned()));
            }
        }
    }
    Ok(XmlNode::Element(
        node.tag_name().name().to_owned(),
        attributes,
        children,
    ))
}

pub fn diff(left: &Path, right: &Path) -> Result<Value> {
    let parse = |path: &Path| -> Result<XmlNode> {
        let bytes = read_bounded(path, 16 * 1024 * 1024)?;
        let doc = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
        if doc.descendants().count() > 500_000 {
            return Err("XML comparison exceeds node limit".into());
        }
        if !doc.root_element().has_tag_name("currentstate") {
            return Err("expected currentstate XML".into());
        }
        normalized(doc.root_element(), 0)
    };
    Ok(
        json!({"scope":"structural_xml_comparison", "equivalent":parse(left)? == parse(right)?,
        "left":left,"right":right,"native_diff_exclusions_applied":false}),
    )
}
