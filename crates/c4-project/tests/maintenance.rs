#![cfg(unix)]

use c4_project::maintenance::{
    ClearStage, ClearState, InitializationOutcome, ProjectClearPaths, RemovalOutcome, clear_project,
};
use std::{cell::Cell, fs, io, path::PathBuf};

struct Fixture {
    _directory: tempfile::TempDir,
    paths: ProjectClearPaths,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        // macOS's temporary-directory prefix can itself contain OS symlinks.
        // Supply explicit resolved working-copy paths to the strict API.
        let root = directory.path().canonicalize().unwrap();
        let paths = ProjectClearPaths {
            system: root.join("system.db"),
            project: root.join("project.db"),
            state: root.join("state.db"),
            identity: root.join("identity.db"),
        };
        for (path, bytes) in [
            (&paths.system, b"system working copy".as_slice()),
            (&paths.project, b"project working copy".as_slice()),
            (&paths.state, b"state working copy".as_slice()),
            (&paths.identity, b"identity working copy".as_slice()),
        ] {
            fs::write(path, bytes).unwrap();
        }
        Self {
            _directory: directory,
            paths,
        }
    }

    fn bytes(&self) -> Vec<Vec<u8>> {
        [
            &self.paths.system,
            &self.paths.project,
            &self.paths.state,
            &self.paths.identity,
        ]
        .map(|path| fs::read(path).unwrap())
        .to_vec()
    }
}

#[test]
fn running_director_and_unconfirmed_or_failed_policies_never_remove_files() {
    let fixture = Fixture::new();
    let before = fixture.bytes();
    let confirmed = Cell::new(false);
    let report = clear_project(
        &fixture.paths,
        || Ok(true),
        |_| {
            confirmed.set(true);
            Ok(true)
        },
        |_| -> io::Result<()> { panic!("initializer must not run") },
    );
    assert_eq!(report.state, ClearState::Refused);
    assert_eq!(report.failure.unwrap().stage, ClearStage::ProcessCheck);
    assert!(!confirmed.get());
    assert_eq!(fixture.bytes(), before);

    let report = clear_project(
        &fixture.paths,
        || Ok(false),
        |_| Ok(false),
        |_| -> io::Result<()> { panic!("initializer must not run") },
    );
    assert_eq!(report.state, ClearState::Refused);
    assert_eq!(report.failure.unwrap().stage, ClearStage::Confirmation);
    assert!(
        report
            .removals
            .iter()
            .all(|receipt| receipt.outcome == RemovalOutcome::NotAttempted)
    );
    assert_eq!(fixture.bytes(), before);

    let report = clear_project(
        &fixture.paths,
        || Err(io::Error::other("process probe failed")),
        |_| panic!("confirmation must not run"),
        |_| -> io::Result<()> { panic!("initializer must not run") },
    );
    assert_eq!(report.state, ClearState::Refused);
    assert_eq!(report.failure.unwrap().stage, ClearStage::ProcessCheck);
    let report = clear_project(
        &fixture.paths,
        || Ok(false),
        |_| Err(io::Error::other("confirmation failed")),
        |_| -> io::Result<()> { panic!("initializer must not run") },
    );
    assert_eq!(report.state, ClearState::Refused);
    assert_eq!(report.failure.unwrap().stage, ClearStage::Confirmation);
    assert_eq!(fixture.bytes(), before);
}

#[test]
fn removes_three_working_files_in_order_retains_system_and_then_calls_initializer() {
    let fixture = Fixture::new();
    let checks = Cell::new(0);
    let initialized = Cell::new(false);
    let report = clear_project(
        &fixture.paths,
        || {
            checks.set(checks.get() + 1);
            Ok(false)
        },
        |paths| {
            assert_eq!(paths, &fixture.paths);
            Ok(true)
        },
        |paths| -> io::Result<()> {
            assert!(!paths.project.exists());
            assert!(!paths.state.exists());
            assert!(!paths.identity.exists());
            assert_eq!(fs::read(&paths.system)?, b"system working copy");
            initialized.set(true);
            // This marker is explicitly the test caller's initializer, not a
            // guessed native database schema supplied by the library.
            fs::write(&paths.project, b"caller initialized")
        },
    );
    assert!(report.succeeded());
    assert_eq!(report.state, ClearState::Complete);
    assert_eq!(report.initialization, InitializationOutcome::Succeeded);
    assert!(report.failure.is_none());
    assert_eq!(
        report
            .removals
            .iter()
            .map(|r| r.path.clone())
            .collect::<Vec<_>>(),
        [
            fixture.paths.project.clone(),
            fixture.paths.state.clone(),
            fixture.paths.identity.clone()
        ]
    );
    assert!(
        report
            .removals
            .iter()
            .all(|r| r.outcome == RemovalOutcome::Removed)
    );
    assert!(initialized.get());
    assert_eq!(checks.get(), 5);
    assert_eq!(
        fs::read(&fixture.paths.system).unwrap(),
        b"system working copy"
    );
    assert_eq!(
        fs::read(&fixture.paths.project).unwrap(),
        b"caller initialized"
    );
}

#[test]
fn missing_working_files_are_reported_and_do_not_prevent_explicit_initialization() {
    let fixture = Fixture::new();
    fs::remove_file(&fixture.paths.state).unwrap();
    fs::remove_file(&fixture.paths.identity).unwrap();
    let called = Cell::new(false);
    let report = clear_project(
        &fixture.paths,
        || Ok(false),
        |_| Ok(true),
        |_| {
            called.set(true);
            Ok::<_, io::Error>(())
        },
    );
    assert!(report.succeeded());
    assert_eq!(
        report
            .removals
            .iter()
            .map(|r| r.outcome)
            .collect::<Vec<_>>(),
        [
            RemovalOutcome::Removed,
            RemovalOutcome::Missing,
            RemovalOutcome::Missing
        ]
    );
    assert!(called.get());
    assert!(fixture.paths.system.is_file());
    assert!(!fixture.paths.project.exists());
}

#[test]
fn changed_target_midway_reports_partial_indeterminate_state_and_skips_initializer() {
    let fixture = Fixture::new();
    let checks = Cell::new(0);
    let called = Cell::new(false);
    let report = clear_project(
        &fixture.paths,
        || {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                // Simulate another actor changing the next target after the first
                // removal. The replacement is never unlinked by the orchestrator.
                assert!(!fixture.paths.project.exists());
                fs::remove_file(&fixture.paths.state)?;
                fs::create_dir(&fixture.paths.state)?;
            }
            Ok(false)
        },
        |_| Ok(true),
        |_| {
            called.set(true);
            Ok::<_, io::Error>(())
        },
    );
    assert_eq!(report.state, ClearState::Indeterminate);
    assert_eq!(report.failure.unwrap().stage, ClearStage::RemoveState);
    assert_eq!(
        report
            .removals
            .iter()
            .map(|r| r.outcome)
            .collect::<Vec<_>>(),
        [
            RemovalOutcome::Removed,
            RemovalOutcome::Failed,
            RemovalOutcome::NotAttempted
        ]
    );
    assert_eq!(report.initialization, InitializationOutcome::NotAttempted);
    assert!(!called.get());
    assert!(fixture.paths.state.is_dir());
    assert_eq!(
        fs::read(&fixture.paths.identity).unwrap(),
        b"identity working copy"
    );
    assert_eq!(
        fs::read(&fixture.paths.system).unwrap(),
        b"system working copy"
    );
}

#[test]
fn initializer_error_reports_completed_removals_without_fabricating_schema_or_rollback() {
    let fixture = Fixture::new();
    let report = clear_project(
        &fixture.paths,
        || Ok(false),
        |_| Ok(true),
        |_| Err::<(), _>("native initializer is not provided by this caller"),
    );
    assert_eq!(report.state, ClearState::Indeterminate);
    assert_eq!(report.initialization, InitializationOutcome::Failed);
    let failure = report.failure.unwrap();
    assert_eq!(failure.stage, ClearStage::Initialize);
    assert!(failure.message.contains("initializer"));
    assert!(
        report
            .removals
            .iter()
            .all(|r| r.outcome == RemovalOutcome::Removed)
    );
    assert!(!fixture.paths.project.exists());
    assert!(!fixture.paths.state.exists());
    assert!(!fixture.paths.identity.exists());
    assert_eq!(
        fs::read(&fixture.paths.system).unwrap(),
        b"system working copy"
    );
}

#[test]
fn preflight_rejects_equal_dot_missing_hardlink_and_symlink_aliases_before_mutation() {
    use std::os::unix::fs::symlink;
    for kind in [
        "equal",
        "dot",
        "missing",
        "hardlink",
        "symlink",
        "parent-symlink",
        "broken-symlink",
    ] {
        let fixture = Fixture::new();
        let mut paths = fixture.paths.clone();
        match kind {
            "equal" => paths.state = paths.project.clone(),
            "dot" => paths.state = paths.project.parent().unwrap().join(".").join("project.db"),
            "missing" => {
                paths.project = paths
                    .project
                    .parent()
                    .unwrap()
                    .join("not-created/absent.db");
                paths.state = paths.project.clone();
            }
            "hardlink" => {
                fs::remove_file(&paths.project).unwrap();
                fs::hard_link(&paths.system, &paths.project).unwrap();
            }
            "symlink" => {
                fs::remove_file(&paths.project).unwrap();
                symlink(&paths.system, &paths.project).unwrap();
            }
            "parent-symlink" => {
                let root = paths.state.parent().unwrap();
                symlink(root, root.join("alias")).unwrap();
                paths.state = root.join("alias/state.db");
            }
            "broken-symlink" => {
                fs::remove_file(&paths.project).unwrap();
                symlink("missing-target", &paths.project).unwrap();
            }
            _ => unreachable!(),
        }
        let before_system = fs::read(&fixture.paths.system).unwrap();
        let before_state = fs::read(&fixture.paths.state).unwrap();
        let before_identity = fs::read(&fixture.paths.identity).unwrap();
        let report = clear_project(
            &paths,
            || panic!("bad paths must fail preflight"),
            |_| panic!("must not confirm"),
            |_| -> io::Result<()> { panic!("must not initialize") },
        );
        assert_eq!(report.state, ClearState::Refused, "{kind}");
        assert_eq!(
            report.failure.unwrap().stage,
            ClearStage::Preflight,
            "{kind}"
        );
        assert!(
            report
                .removals
                .iter()
                .all(|r| r.outcome == RemovalOutcome::NotAttempted)
        );
        assert_eq!(fs::read(&fixture.paths.system).unwrap(), before_system);
        assert_eq!(fs::read(&fixture.paths.state).unwrap(), before_state);
        assert_eq!(fs::read(&fixture.paths.identity).unwrap(), before_identity);
        assert!(fs::symlink_metadata(&fixture.paths.project).is_ok());
    }
}

#[test]
fn relative_traversal_and_directory_targets_are_refused_before_removals() {
    for kind in ["relative", "traversal", "directory"] {
        let fixture = Fixture::new();
        let mut paths = fixture.paths.clone();
        match kind {
            "relative" => paths.project = PathBuf::from("project.db"),
            "traversal" => {
                paths.project = paths.project.parent().unwrap().join("inner/../project.db")
            }
            "directory" => paths.project = paths.project.parent().unwrap().to_owned(),
            _ => unreachable!(),
        }
        let before = fixture.bytes();
        let report = clear_project(
            &paths,
            || Ok(false),
            |_| Ok(true),
            |_| Ok::<_, io::Error>(()),
        );
        assert_eq!(report.state, ClearState::Refused);
        assert_eq!(report.failure.unwrap().stage, ClearStage::Preflight);
        assert_eq!(fixture.bytes(), before);
    }
}

#[test]
fn a_restarted_director_or_new_unconfirmed_file_stops_partial_work() {
    let fixture = Fixture::new();
    let checks = Cell::new(0);
    let report = clear_project(
        &fixture.paths,
        || {
            checks.set(checks.get() + 1);
            Ok(checks.get() == 3)
        },
        |_| Ok(true),
        |_| -> io::Result<()> { panic!("must not initialize") },
    );
    assert_eq!(report.state, ClearState::Indeterminate);
    assert_eq!(report.failure.unwrap().stage, ClearStage::ProcessCheck);
    assert_eq!(
        report
            .removals
            .iter()
            .map(|r| r.outcome)
            .collect::<Vec<_>>(),
        [
            RemovalOutcome::Removed,
            RemovalOutcome::NotAttempted,
            RemovalOutcome::NotAttempted
        ]
    );
    assert!(fixture.paths.state.exists());
    assert!(fixture.paths.identity.exists());

    let fixture = Fixture::new();
    fs::remove_file(&fixture.paths.state).unwrap();
    let checks = Cell::new(0);
    let report = clear_project(
        &fixture.paths,
        || {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                fs::write(&fixture.paths.state, b"new, unconfirmed file")?;
            }
            Ok(false)
        },
        |_| Ok(true),
        |_| -> io::Result<()> { panic!("must not initialize") },
    );
    assert_eq!(report.state, ClearState::Indeterminate);
    assert_eq!(report.failure.unwrap().stage, ClearStage::RemoveState);
    assert_eq!(
        fs::read(&fixture.paths.state).unwrap(),
        b"new, unconfirmed file"
    );
    assert!(fixture.paths.identity.exists());
}
