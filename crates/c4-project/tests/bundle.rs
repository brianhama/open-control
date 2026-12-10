use c4_project::{
    Database, Limits, SqlValue,
    bundle::{BundleError, BundleLimits, ProjectBundlePaths, export_bundle, restore_bundle},
};
use rusqlite::Connection;
use std::{cell::Cell, fs, path::Path};

fn fixture(directory: &Path) -> ProjectBundlePaths {
    let paths = ProjectBundlePaths {
        project: directory.join("source-project.db"),
        state: directory.join("source-state.db"),
        system: directory.join("source-system.db"),
    };
    for (version, path) in [(4, &paths.project), (1, &paths.state), (0, &paths.system)] {
        Connection::open(path)
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA user_version={version}; PRAGMA application_id=123;
                CREATE TABLE future(value,bytes BLOB);
                CREATE INDEX future_index ON future(value);
                CREATE TRIGGER future_trigger AFTER INSERT ON future BEGIN UPDATE future SET bytes=X'00FF' WHERE rowid=new.rowid; END;
                INSERT INTO future VALUES(CAST(X'FF00' AS TEXT), X'0001');"
            ))
            .unwrap();
    }
    paths
}

fn temporary() -> (tempfile::TempDir, std::path::PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    (temporary, root)
}

#[test]
fn offline_round_trip_retains_unknown_schema_values_and_committed_wal() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let writer = Connection::open(&paths.project).unwrap();
    writer
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; INSERT INTO future VALUES('committed WAL',X'04');")
        .unwrap();
    let before = [&paths.project, &paths.state, &paths.system].map(|p| {
        Database::open_read_only(p)
            .unwrap()
            .snapshot(Limits::default())
            .unwrap()
    });
    let bundle = root.join("bundle");
    let manifest = export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    assert_eq!(manifest.format_version, 1);
    assert_eq!(manifest.databases[0].name, "project.db");
    assert_eq!(manifest.databases[0].user_version, 4);
    assert_eq!(manifest.databases[0].application_id, 123);
    assert_eq!(manifest.databases[0].sha256.len(), 64);
    let restored = root.join("restored");
    let restored_manifest =
        restore_bundle(&bundle, &restored, BundleLimits::default(), || Ok(false)).unwrap();
    assert_eq!(restored_manifest, manifest);
    for (index, name) in ["project.db", "state.db", "system.db"]
        .into_iter()
        .enumerate()
    {
        let snapshot = Database::open_read_only(restored.join(name))
            .unwrap()
            .snapshot(Limits::default())
            .unwrap();
        assert_eq!(snapshot, before[index]);
        assert_eq!(
            snapshot.tables["future"].rows[0][0],
            SqlValue::Text(vec![0xff, 0])
        );
        assert_eq!(
            fs::read(bundle.join(name)).unwrap(),
            fs::read(restored.join(name)).unwrap()
        );
    }
    for (index, path) in [&paths.project, &paths.state, &paths.system]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            Database::open_read_only(path)
                .unwrap()
                .snapshot(Limits::default())
                .unwrap(),
            before[index]
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&bundle).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for entry in fs::read_dir(&restored).unwrap() {
            assert_eq!(
                entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn export_and_restore_never_merge_or_replace_existing_destinations() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let bundle = root.join("bundle");
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    let existing = root.join("existing");
    fs::create_dir(&existing).unwrap();
    assert!(export_bundle(&paths, &existing, BundleLimits::default(), || Ok(false)).is_err());
    assert!(restore_bundle(&bundle, &existing, BundleLimits::default(), || Ok(false)).is_err());
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 0);
    let content = fs::read(bundle.join("manifest.c4bundle")).unwrap();
    assert!(export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).is_err());
    assert_eq!(fs::read(bundle.join("manifest.c4bundle")).unwrap(), content);
}

#[test]
fn offline_guard_is_mandatory_and_rechecked_before_publication() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let bundle = root.join("running");
    assert!(matches!(
        export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(true)),
        Err(BundleError::DirectorRunning)
    ));
    assert!(!bundle.exists());
    let calls = Cell::new(0);
    assert!(matches!(
        export_bundle(&paths, &bundle, BundleLimits::default(), || {
            let n = calls.get() + 1;
            calls.set(n);
            Ok(n == 5)
        }),
        Err(BundleError::DirectorRunning)
    ));
    assert_eq!(calls.get(), 5);
    assert!(!bundle.exists());
    assert_eq!(
        fs::read_dir(&root)
            .unwrap()
            .filter(|entry| entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".c4-project-"))
            .count(),
        0
    );
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    let restored = root.join("restore-running");
    let calls = Cell::new(0);
    assert!(matches!(
        restore_bundle(&bundle, &restored, BundleLimits::default(), || {
            let n = calls.get() + 1;
            calls.set(n);
            Ok(n == 5)
        }),
        Err(BundleError::DirectorRunning)
    ));
    assert!(!restored.exists());
    assert!(
        export_bundle(
            &paths,
            &root.join("check-error"),
            BundleLimits::default(),
            || Err(std::io::Error::other("cannot inspect process"))
        )
        .is_err()
    );
}

#[test]
fn restored_files_must_match_digests_even_when_modified_database_is_valid() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let bundle = root.join("bundle");
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    let before_len = fs::metadata(bundle.join("state.db")).unwrap().len();
    Connection::open(bundle.join("state.db"))
        .unwrap()
        .execute("UPDATE future SET value='changed'", [])
        .unwrap();
    assert_eq!(
        fs::metadata(bundle.join("state.db")).unwrap().len(),
        before_len
    );
    let restored = root.join("restore");
    assert!(matches!(
        restore_bundle(&bundle, &restored, BundleLimits::default(), || Ok(false)),
        Err(BundleError::Invalid(_))
    ));
    assert!(!restored.exists());
}

#[test]
fn incomplete_unexpected_and_noncanonical_bundle_manifests_fail() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let bundle = root.join("bundle");
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    let manifest_path = bundle.join("manifest.c4bundle");
    let manifest = fs::read(&manifest_path).unwrap();
    fs::remove_file(&manifest_path).unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("missing"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    fs::write(&manifest_path, &manifest).unwrap();
    fs::write(bundle.join("project.db-wal"), b"untrusted sidecar").unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("sidecar"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    fs::remove_file(bundle.join("project.db-wal")).unwrap();
    fs::write(
        &manifest_path,
        String::from_utf8(manifest.clone())
            .unwrap()
            .replace("project.db", "../escape"),
    )
    .unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("traversal"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    let mut noncanonical = manifest.clone();
    noncanonical.pop();
    fs::write(&manifest_path, noncanonical).unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("noncanonical"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    fs::write(&manifest_path, vec![b'x'; 8193]).unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("oversized"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
}

#[test]
fn database_and_total_limits_fail_without_publishing() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    assert!(matches!(
        export_bundle(
            &paths,
            &root.join("too-large"),
            BundleLimits {
                max_database_bytes: 1,
                max_total_bytes: u64::MAX
            },
            || Ok(false)
        ),
        Err(BundleError::Limit {
            kind: "database",
            ..
        })
    ));
    assert!(!root.join("too-large").exists());
    assert!(matches!(
        export_bundle(
            &paths,
            &root.join("total-large"),
            BundleLimits {
                max_database_bytes: u64::MAX,
                max_total_bytes: 1
            },
            || Ok(false)
        ),
        Err(BundleError::Limit { kind: "total", .. })
    ));
    assert!(!root.join("total-large").exists());
    let bundle = root.join("bundle");
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    assert!(matches!(
        restore_bundle(
            &bundle,
            &root.join("restore-too-large"),
            BundleLimits {
                max_database_bytes: 1,
                max_total_bytes: u64::MAX
            },
            || Ok(false)
        ),
        Err(BundleError::Limit { .. })
    ));
}

#[test]
fn invalid_or_missing_database_sources_do_not_publish_or_change_other_sources() {
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let project_before = fs::read(&paths.project).unwrap();
    fs::write(&paths.state, b"invalid sqlite").unwrap();
    assert!(
        export_bundle(
            &paths,
            &root.join("invalid"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    assert!(!root.join("invalid").exists());
    assert_eq!(fs::read(&paths.project).unwrap(), project_before);
    fs::remove_file(&paths.state).unwrap();
    assert!(
        export_bundle(
            &paths,
            &root.join("missing"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    assert!(!paths.state.exists());
}

#[cfg(unix)]
#[test]
fn symlinks_parent_traversal_and_source_hardlink_aliases_are_refused() {
    use std::os::unix::fs::symlink;
    let (_temporary, root) = temporary();
    let paths = fixture(&root);
    let state_link = root.join("link.db");
    symlink(&paths.state, &state_link).unwrap();
    let links = ProjectBundlePaths {
        state: state_link,
        ..paths.clone()
    };
    assert!(
        export_bundle(
            &links,
            &root.join("symlink"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    let hardlink = root.join("hardlink.db");
    fs::hard_link(&paths.project, &hardlink).unwrap();
    let aliases = ProjectBundlePaths {
        state: hardlink,
        ..paths.clone()
    };
    assert!(
        export_bundle(
            &aliases,
            &root.join("alias"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    fs::create_dir(root.join("real")).unwrap();
    symlink(root.join("real"), root.join("parent-link")).unwrap();
    assert!(
        export_bundle(
            &paths,
            &root.join("parent-link/out"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    assert!(
        export_bundle(
            &paths,
            &root.join("real/../traversal"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
    let bundle = root.join("bundle");
    export_bundle(&paths, &bundle, BundleLimits::default(), || Ok(false)).unwrap();
    fs::remove_file(bundle.join("state.db")).unwrap();
    symlink(&paths.state, bundle.join("state.db")).unwrap();
    assert!(
        restore_bundle(
            &bundle,
            &root.join("restore-link"),
            BundleLimits::default(),
            || Ok(false)
        )
        .is_err()
    );
}
