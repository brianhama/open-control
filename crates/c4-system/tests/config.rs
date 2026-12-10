use c4_system::config::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "c4-system-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> TransportConfigStore {
        TransportConfigStore::new(
            self.0.join("transport.ini"),
            self.0.join("transport.ini.bak"),
        )
        .unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn ini_preserves_unknown_values_sections_and_equal_signs() {
    let text = "; comment\nroot = value\n[Transport]\nport=5116\nunknown = a=b;c#d\n";
    let parsed = IniDocument::parse(text).unwrap();
    assert_eq!(parsed.sections["Transport"]["unknown"], "a=b;c#d");
    assert_eq!(
        IniDocument::parse(&parsed.encode().unwrap()).unwrap(),
        parsed
    );
}
#[test]
fn ini_rejects_duplicates_control_and_size_bound() {
    for text in [
        "x=1\nx=2",
        "[a]\nx=1\n[a]\ny=2",
        "not a property",
        "[]=1",
        "x=\0",
    ] {
        assert!(IniDocument::parse(text).is_err(), "{text:?}");
    }
    assert!(IniDocument::parse(&"x".repeat(MAX_CONFIG_BYTES + 1)).is_err());
}
#[test]
fn primary_backup_default_selection_and_save_recovery_are_functional() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let defaults = IniDocument::parse("[transport]\nport=5116\nunknown=kept\n").unwrap();
    assert_eq!(
        store.load_or_initialize(&defaults).unwrap().source,
        ConfigSource::Defaults
    );
    let changed = IniDocument::parse("[transport]\nport=15116\nunknown=kept\n").unwrap();
    store.save(&changed).unwrap();
    assert_eq!(
        store.load_or_initialize(&defaults).unwrap().document,
        changed
    );
    assert_eq!(
        IniDocument::parse(&fs::read_to_string(&store.backup).unwrap()).unwrap(),
        defaults
    );
    fs::write(&store.primary, "broken").unwrap();
    let recovered = store.load_or_initialize(&changed).unwrap();
    assert_eq!(recovered.source, ConfigSource::Backup);
    assert_eq!(recovered.document, defaults);
    assert_eq!(
        store.load_or_initialize(&changed).unwrap().source,
        ConfigSource::Primary
    );
}
#[test]
fn invalid_save_preserves_primary_and_backup_without_temp_leaks() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let defaults = IniDocument::parse("x=1\n").unwrap();
    store.load_or_initialize(&defaults).unwrap();
    let mut invalid = defaults.clone();
    invalid
        .sections
        .get_mut("")
        .unwrap()
        .insert("bad\nkey".into(), "value".into());
    assert!(store.save(&invalid).is_err());
    assert_eq!(fs::read_to_string(&store.primary).unwrap(), "x=1\n");
    assert_eq!(fs::read_to_string(&store.backup).unwrap(), "x=1\n");
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
}
#[cfg(unix)]
#[test]
fn atomic_save_refuses_symlink_destination() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let actual = scratch.0.join("other.ini");
    fs::write(&actual, "x=old\n").unwrap();
    std::os::unix::fs::symlink(&actual, &store.primary).unwrap();
    assert!(store.save(&IniDocument::parse("x=new\n").unwrap()).is_err());
    assert_eq!(fs::read_to_string(actual).unwrap(), "x=old\n");
}

#[test]
fn paths_reject_traversal_and_normalize_dot_aliases() {
    let scratch = Scratch::new();
    assert!(TransportConfigStore::new(scratch.0.join("x.ini"), scratch.0.join("./x.ini")).is_err());
    assert!(
        TransportConfigStore::new(scratch.0.join("unused/../x.ini"), scratch.0.join("x.ini"))
            .is_err()
    );
    let store =
        TransportConfigStore::new(scratch.0.join("new/a/x.ini"), scratch.0.join("new/a/x.bak"))
            .unwrap();
    store
        .load_or_initialize(&IniDocument::parse("x=1").unwrap())
        .unwrap();
    assert!(store.primary.exists());
}

#[cfg(unix)]
#[test]
fn existing_hard_links_and_parent_symlink_aliases_are_rejected() {
    let scratch = Scratch::new();
    let original = scratch.0.join("primary.ini");
    let hard = scratch.0.join("hard.ini");
    fs::write(&original, "x=old\n").unwrap();
    fs::hard_link(&original, &hard).unwrap();
    assert!(TransportConfigStore::new(&original, &hard).is_err());
    let alias = scratch.0.join("alias");
    std::os::unix::fs::symlink(&scratch.0, &alias).unwrap();
    assert!(TransportConfigStore::new(&original, alias.join("primary.ini")).is_err());
    assert_eq!(fs::read_to_string(original).unwrap(), "x=old\n");
}

#[cfg(unix)]
#[test]
fn path_identity_is_rechecked_before_replacing_backup() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let defaults = IniDocument::parse("x=old\n").unwrap();
    store.load_or_initialize(&defaults).unwrap();
    fs::remove_file(&store.backup).unwrap();
    fs::hard_link(&store.primary, &store.backup).unwrap();
    assert!(store.save(&IniDocument::parse("x=new").unwrap()).is_err());
    assert_eq!(fs::read_to_string(&store.primary).unwrap(), "x=old\n");
    assert_eq!(fs::read_to_string(&store.backup).unwrap(), "x=old\n");
}
