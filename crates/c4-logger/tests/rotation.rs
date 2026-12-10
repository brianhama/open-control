use c4_logger::{Discovery, LogLevel, Logger};
use flate2::read::GzDecoder;
use std::{fs, io::Read, path::Path};
use tempfile::TempDir;

fn configuration(path: &Path, size: u64, count: u32, compressed: bool) -> String {
    let class = if compressed {
        "CompressingFileAppender"
    } else {
        "RollingFileAppender"
    };
    format!(
        "log4cplus.rootLogger=INFO, f\n\
         log4cplus.appender.f=log4cplus::{class}\n\
         log4cplus.appender.f.File={}\n\
         log4cplus.appender.f.MaxFileSize={size}\n\
         log4cplus.appender.f.MaxBackupIndex={count}\n\
         log4cplus.appender.f.layout.ConversionPattern=%m%n\n{}",
        path.display(),
        if compressed {
            "log4cplus.appender.f.CompressionCmd=gzip\n"
        } else {
            ""
        },
    )
}

fn logger(directory: &Path, configuration: &str) -> Logger {
    let file = directory.join("logger.conf");
    fs::write(&file, configuration).unwrap();
    Logger::new(Discovery {
        logging_dir: directory.join("unused"),
        program_name: "logger-rollover-test".into(),
        current_dir: directory.into(),
        environment_config: Some(file),
    })
}

fn write(logger: &Logger, message: &str) {
    let receipt = logger.log(LogLevel::INFO, "test", message).unwrap();
    assert_eq!(receipt.written, 1, "{receipt:?}");
    assert!(receipt.failures.is_empty(), "{receipt:?}");
}

#[test]
fn exact_boundary_rotation_retains_newest_backups_and_appends_existing_records() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    fs::write(&path, "old\n").unwrap();
    let logger = logger(directory.path(), &configuration(&path, 8, 2, false));
    write(&logger, "one");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\none\n");
    assert!(!directory.path().join("output.log.1").exists());
    write(&logger, "two");
    write(&logger, "three");
    write(&logger, "four");
    assert_eq!(fs::read_to_string(&path).unwrap(), "four\n");
    assert_eq!(
        fs::read_to_string(directory.path().join("output.log.1")).unwrap(),
        "three\n"
    );
    assert_eq!(
        fs::read_to_string(directory.path().join("output.log.2")).unwrap(),
        "two\n"
    );
    assert!(!directory.path().join("output.log.3").exists());
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 4);
}

#[test]
fn large_record_stays_whole_and_rotates_before_the_next_record() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    let logger = logger(directory.path(), &configuration(&path, 3, 1, false));
    write(&logger, "a longer record");
    assert!(!directory.path().join("output.log.1").exists());
    write(&logger, "x");
    assert_eq!(
        fs::read_to_string(directory.path().join("output.log.1")).unwrap(),
        "a longer record\n"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "x\n");
}

fn gunzip(path: &Path) -> String {
    let compressed = fs::read(path).unwrap();
    assert_eq!(&compressed[..4], &[0x1f, 0x8b, 8, 0]);
    assert_eq!(&compressed[4..8], &[0, 0, 0, 0]);
    let mut output = String::new();
    GzDecoder::new(compressed.as_slice())
        .read_to_string(&mut output)
        .unwrap();
    output
}

#[test]
fn gzip_rollover_archives_streams_with_literal_data_and_bounded_retention() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    let logger = logger(directory.path(), &configuration(&path, 7, 2, true));
    for message in ["first", "second", "third", "世界"] {
        write(&logger, message);
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "世界\n");
    assert_eq!(gunzip(&directory.path().join("output.log.1.gz")), "third\n");
    assert_eq!(
        gunzip(&directory.path().join("output.log.2.gz")),
        "second\n"
    );
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 4);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["output.log", "output.log.1.gz", "output.log.2.gz"] {
            assert_eq!(
                fs::metadata(directory.path().join(name))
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
fn failed_rollover_preserves_active_data_and_reports_failure_without_blocking_other_appenders() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    fs::write(&path, "old\n").unwrap();
    fs::create_dir(directory.path().join("output.log.2")).unwrap();
    let mut config = configuration(&path, 4, 2, false).replace("INFO, f", "INFO, f, good");
    config.push_str(&format!(
        "log4cplus.appender.good=log4cplus::FileAppender\nlog4cplus.appender.good.File={}\n",
        directory.path().join("good.log").display()
    ));
    let logger = logger(directory.path(), &config);
    let receipt = logger.log(LogLevel::INFO, "test", "new").unwrap();
    assert_eq!(receipt.written, 1);
    assert_eq!(receipt.failures.len(), 1);
    assert_eq!(receipt.failures[0].appender, "f");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(
        fs::read_to_string(directory.path().join("good.log")).unwrap(),
        "new\n"
    );
    fs::remove_dir(directory.path().join("output.log.2")).unwrap();
    let receipt = logger.log(LogLevel::INFO, "test", "retry").unwrap();
    assert_eq!(receipt.written, 2);
    assert_eq!(
        fs::read_to_string(directory.path().join("output.log.1")).unwrap(),
        "old\n"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "retry\n");
}

#[cfg(unix)]
#[test]
fn symlink_backups_and_active_paths_are_rejected_without_following_them() {
    use std::os::unix::fs::symlink;
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    let target = directory.path().join("unrelated");
    fs::write(&target, "private unrelated data").unwrap();
    symlink(&target, &path).unwrap();
    let logger = logger(directory.path(), &configuration(&path, 4, 2, false));
    assert_eq!(
        logger
            .log(LogLevel::INFO, "test", "new")
            .unwrap()
            .failures
            .len(),
        1
    );
    fs::remove_file(&path).unwrap();
    fs::write(&path, "old\n").unwrap();
    symlink(&target, directory.path().join("output.log.1")).unwrap();
    assert_eq!(
        logger
            .log(LogLevel::INFO, "test", "new")
            .unwrap()
            .failures
            .len(),
        1
    );
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "private unrelated data"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
}

#[test]
fn gzip_refuses_unbounded_existing_files_without_creating_archives_or_scratch_files() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    fs::File::create(&path)
        .unwrap()
        .set_len(c4_logger::MAX_ROTATION_BYTES + c4_logger::MAX_RECORD_BYTES as u64 + 1)
        .unwrap();
    let logger = logger(directory.path(), &configuration(&path, 4, 1, true));
    let receipt = logger.log(LogLevel::INFO, "test", "new").unwrap();
    assert_eq!(receipt.failures.len(), 1);
    assert_eq!(receipt.written, 0);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
}

#[test]
fn concurrent_rollover_keeps_every_complete_record_within_retention() {
    use std::collections::BTreeSet;
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("output.log");
    let logger = logger(directory.path(), &configuration(&path, 128, 100, false));
    let handles: Vec<_> = (0..4)
        .map(|worker| {
            let logger = logger.clone();
            std::thread::spawn(move || {
                for sequence in 0..50 {
                    write(&logger, &format!("worker{worker}:{sequence:03}:世界"));
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let mut lines = Vec::new();
    for entry in fs::read_dir(directory.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == "logger.conf" {
            continue;
        }
        let content = fs::read_to_string(entry.path()).unwrap();
        assert!(content.ends_with('\n'));
        assert!(content.len() <= 128);
        lines.extend(content.lines().map(str::to_owned));
    }
    assert_eq!(lines.len(), 200);
    let actual: BTreeSet<_> = lines.into_iter().collect();
    let expected: BTreeSet<_> = (0..4)
        .flat_map(|worker| {
            (0..50).map(move |sequence| format!("worker{worker}:{sequence:03}:世界"))
        })
        .collect();
    assert_eq!(actual, expected);
}
