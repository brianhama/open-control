use c4_logger::{
    ConfigSource, Discovery, LogLevel, Logger, LoggerError, MAX_CATEGORY_BYTES, MAX_DELIVERY_BYTES,
    MAX_RECORD_BYTES,
};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};
use tempfile::TempDir;

struct Fixture {
    directory: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            directory: tempfile::Builder::new()
                .prefix("c4-logger-runtime-")
                .tempdir()
                .unwrap(),
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.directory.path().join(name)
    }

    fn logger(&self) -> Logger {
        logger_for(&self.path("logger.conf"))
    }

    fn configure(&self, text: &str) {
        fs::write(self.path("logger.conf"), text).unwrap();
    }

    fn file_configuration(&self, level: &str, pattern: &str) -> String {
        format!(
            "log4cplus.rootLogger={level}, FILE\n{}",
            file_appender("FILE", &self.path("output.log"), pattern)
        )
    }
}

fn logger_for(config: &Path) -> Logger {
    let directory = config.parent().unwrap().to_owned();
    Logger::new(Discovery {
        logging_dir: directory.join("logging"),
        program_name: "logger-runtime-test".into(),
        current_dir: directory,
        environment_config: Some(config.to_owned()),
    })
}

fn file_appender(name: &str, path: &Path, pattern: &str) -> String {
    format!(
        "log4cplus.appender.{name}=log4cplus::FileAppender\n\
         log4cplus.appender.{name}.File={}\n\
         log4cplus.appender.{name}.layout=log4cplus::PatternLayout\n\
         log4cplus.appender.{name}.layout.ConversionPattern={pattern}\n",
        path.display()
    )
}

#[test]
fn initialization_is_lazy_and_idempotent_until_explicit_reload() {
    let fixture = Fixture::new();
    let logger = fixture.logger();
    // Construction predates the configuration: the first operation must read it.
    fixture.configure(&fixture.file_configuration("INFO", "old:%m%n"));
    logger.initialize().unwrap();
    assert!(!fixture.path("output.log").exists());
    assert_eq!(logger.get_level().unwrap(), LogLevel::INFO);
    assert_eq!(
        logger.selected_config().unwrap().unwrap().source,
        ConfigSource::Environment
    );

    fixture.configure(&fixture.file_configuration("ERROR", "new:%m%n"));
    logger.initialize().unwrap();
    assert_eq!(logger.get_level().unwrap(), LogLevel::INFO);
    assert_eq!(
        logger
            .log(LogLevel::INFO, "camera", "before")
            .unwrap()
            .written,
        1
    );

    logger.request_reload();
    assert_eq!(logger.get_level().unwrap(), LogLevel::ERROR);
    assert_eq!(
        logger
            .log(LogLevel::INFO, "camera", "filtered")
            .unwrap()
            .written,
        0
    );
    assert_eq!(
        logger
            .log(LogLevel::ERROR, "camera", "after")
            .unwrap()
            .written,
        1
    );
    assert_eq!(
        fs::read_to_string(fixture.path("output.log")).unwrap(),
        "old:before\nnew:after\n"
    );
}

#[test]
fn malformed_reload_retains_the_previous_configuration_and_can_retry() {
    let fixture = Fixture::new();
    fixture.configure(&fixture.file_configuration("INFO", "kept:%m%n"));
    let logger = fixture.logger();
    logger.initialize().unwrap();
    fixture.configure("log4cplus.rootLogger=BOGUS\n");
    assert!(matches!(logger.reload(), Err(LoggerError::Config(_))));
    assert_eq!(logger.get_level().unwrap(), LogLevel::INFO);
    assert_eq!(
        logger
            .log(LogLevel::INFO, "camera", "usable")
            .unwrap()
            .written,
        1
    );

    fixture.configure(&fixture.file_configuration("DEBUG", "fixed:%m%n"));
    logger.reload().unwrap();
    assert_eq!(logger.get_level().unwrap(), LogLevel::DEBUG);
    logger.log(LogLevel::DEBUG, "camera", "retried").unwrap();
    assert_eq!(
        fs::read_to_string(fixture.path("output.log")).unwrap(),
        "kept:usable\nfixed:retried\n"
    );
}

#[test]
fn categories_inherit_levels_and_route_additive_and_private_outputs() {
    let fixture = Fixture::new();
    fixture.configure(&format!(
        "log4cplus.rootLogger=WARN, ROOT\n\
         log4cplus.logger.camera=DEBUG, DETAIL\n\
         log4cplus.logger.camera.private=INHERITED, PRIVATE\n\
         log4cplus.additivity.camera.private=false\n\
         log4cplus.appender.ROOT.Threshold=WARN\n{}{}{}",
        file_appender("ROOT", &fixture.path("root.log"), "root:%p:%c:%m%n"),
        file_appender("DETAIL", &fixture.path("detail.log"), "detail:%p:%c:%m%n"),
        file_appender(
            "PRIVATE",
            &fixture.path("private.log"),
            "private:%p:%c:%m%n"
        ),
    ));
    let logger = fixture.logger();
    assert!(logger.enabled("camera.front", LogLevel::DEBUG).unwrap());
    assert!(!logger.enabled("other", LogLevel::INFO).unwrap());
    assert!(!logger.enabled("cameraish", LogLevel::DEBUG).unwrap());
    assert_eq!(
        logger
            .log(LogLevel::DEBUG, "camera.front", "detail")
            .unwrap()
            .written,
        1
    );
    assert_eq!(
        logger
            .log(LogLevel::ERROR, "camera.front", "both")
            .unwrap()
            .written,
        2
    );
    assert_eq!(
        logger
            .log(LogLevel::DEBUG, "camera.private.front", "isolated")
            .unwrap()
            .written,
        1
    );
    assert_eq!(
        logger
            .log(LogLevel::INFO, "other", "dropped")
            .unwrap()
            .written,
        0
    );
    assert_eq!(
        fs::read_to_string(fixture.path("root.log")).unwrap(),
        "root:ERROR:camera.front:both\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.path("detail.log")).unwrap(),
        "detail:DEBUG:camera.front:detail\ndetail:ERROR:camera.front:both\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.path("private.log")).unwrap(),
        "private:DEBUG:camera.private.front:isolated\n"
    );
}

#[test]
fn global_threshold_and_root_level_updates_filter_real_output() {
    let fixture = Fixture::new();
    fixture.configure(&format!(
        "log4cplus.threshold=WARN\n{}",
        fixture.file_configuration("DEBUG", "%p:%m%n")
    ));
    let logger = fixture.logger();
    assert!(!logger.enabled("camera", LogLevel::INFO).unwrap());
    assert_eq!(
        logger
            .log(LogLevel::INFO, "camera", "dropped")
            .unwrap()
            .written,
        0
    );
    logger.set_level(LogLevel::ERROR).unwrap();
    assert_eq!(
        logger
            .log(LogLevel::WARN, "camera", "also-dropped")
            .unwrap()
            .written,
        0
    );
    logger.log(LogLevel::ERROR, "camera", "written").unwrap();
    logger.set_level(LogLevel::OFF).unwrap();
    assert_eq!(
        logger
            .log(LogLevel::FATAL, "camera", "off")
            .unwrap()
            .written,
        0
    );
    assert_eq!(
        fs::read_to_string(fixture.path("output.log")).unwrap(),
        "ERROR:written\n"
    );
}

#[test]
fn shared_appender_is_called_for_each_attachment_without_ancestor_level_refiltering() {
    let fixture = Fixture::new();
    fixture.configure(&format!(
        "log4cplus.rootLogger=FATAL, SHARED\n\
         log4cplus.logger.camera=FATAL\n\
         log4cplus.logger.camera.front=DEBUG, SHARED\n{}",
        file_appender("SHARED", &fixture.path("shared.log"), "%p:%c:%m%n"),
    ));
    let logger = fixture.logger();
    assert!(
        logger
            .enabled("camera.front.pixel", LogLevel::DEBUG)
            .unwrap()
    );
    assert!(!logger.enabled("camera.other", LogLevel::DEBUG).unwrap());
    let delivery = logger
        .log(LogLevel::DEBUG, "camera.front.pixel", "twice")
        .unwrap();
    assert_eq!(delivery.written, 2);
    assert!(delivery.failures.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.path("shared.log")).unwrap(),
        "DEBUG:camera.front.pixel:twice\nDEBUG:camera.front.pixel:twice\n"
    );
}

#[test]
fn excessive_aggregate_layout_expansion_fails_before_creating_any_output() {
    let fixture = Fixture::new();
    let names: Vec<_> = (0..10).map(|index| format!("FILE{index}")).collect();
    let mut configuration = format!("log4cplus.rootLogger=INFO, {}\n", names.join(", "));
    for name in &names {
        configuration.push_str(&file_appender(
            name,
            &fixture.path(&format!("{name}.log")),
            "%m",
        ));
    }
    fixture.configure(&configuration);
    let logger = fixture.logger();
    let message = "x".repeat(900_000);
    assert!(message.len() < MAX_RECORD_BYTES);
    assert!(message.len() * names.len() > MAX_DELIVERY_BYTES);
    assert!(matches!(
        logger.log(LogLevel::INFO, "camera", &message),
        Err(LoggerError::DeliveryTooLarge)
    ));
    for name in names {
        assert!(!fixture.path(&format!("{name}.log")).exists());
    }
    assert_eq!(fs::read_dir(fixture.directory.path()).unwrap().count(), 1);
}

#[test]
fn a_failed_destination_is_reported_while_later_destinations_are_written() {
    let fixture = Fixture::new();
    fixture.configure(&format!(
        "log4cplus.rootLogger=DEBUG, BAD, GOOD\n{}{}",
        file_appender("BAD", &fixture.path("missing/failed.log"), "%m%n"),
        file_appender("GOOD", &fixture.path("good.log"), "%m%n"),
    ));
    let logger = fixture.logger();
    let delivery = logger.log(LogLevel::INFO, "camera", "delivered").unwrap();
    assert_eq!(delivery.written, 1);
    assert_eq!(delivery.failures.len(), 1);
    assert_eq!(delivery.failures[0].appender, "BAD");
    assert!(!delivery.failures[0].error.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.path("good.log")).unwrap(),
        "delivered\n"
    );
    assert!(!fixture.path("missing").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(fixture.path("good.log"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn cloned_handles_serialize_complete_lines_from_concurrent_threads() {
    let fixture = Fixture::new();
    fixture.configure(&fixture.file_configuration("INFO", "%m%n"));
    let logger = Arc::new(fixture.logger());
    let workers: Vec<_> = (0..8)
        .map(|worker| {
            let logger = logger.clone();
            std::thread::spawn(move || {
                for sequence in 0..50 {
                    let receipt = logger
                        .log(
                            LogLevel::INFO,
                            "concurrent",
                            &format!("worker-{worker}:{sequence:03}:世界"),
                        )
                        .unwrap();
                    assert_eq!(receipt.written, 1);
                    assert!(receipt.failures.is_empty());
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let text = fs::read_to_string(fixture.path("output.log")).unwrap();
    let actual: BTreeSet<_> = text.lines().map(str::to_owned).collect();
    let expected: BTreeSet<_> = (0..8)
        .flat_map(|worker| {
            (0..50).map(move |sequence| format!("worker-{worker}:{sequence:03}:世界"))
        })
        .collect();
    assert_eq!(text.lines().count(), 400);
    assert_eq!(actual, expected);
}

#[test]
fn shutdown_discards_manual_level_and_reinitializes_on_next_access() {
    let fixture = Fixture::new();
    fixture.configure(&fixture.file_configuration("INFO", "first:%m%n"));
    let logger = fixture.logger();
    logger.log(LogLevel::INFO, "camera", "one").unwrap();
    logger.set_level(LogLevel::OFF).unwrap();
    fixture.configure(&fixture.file_configuration("DEBUG", "second:%m%n"));
    logger.shutdown().unwrap();
    assert_eq!(logger.get_level().unwrap(), LogLevel::DEBUG);
    logger.log(LogLevel::DEBUG, "camera", "two").unwrap();
    assert_eq!(
        fs::read_to_string(fixture.path("output.log")).unwrap(),
        "first:one\nsecond:two\n"
    );
}

#[test]
fn stdout_false_initializes_and_preserves_existing_console_layout() {
    let fixture = Fixture::new();
    fixture.configure("log4cplus.rootLogger=ERROR, CONSOLE\nlog4cplus.appender.CONSOLE=log4cplus::ConsoleAppender\nlog4cplus.appender.CONSOLE.LogToStdErr=true\nlog4cplus.appender.CONSOLE.layout=log4cplus::PatternLayout\nlog4cplus.appender.CONSOLE.layout.ConversionPattern=original:%m%n\n");
    let logger = fixture.logger();
    assert!(!logger.use_stdout(false, "%unsupported").unwrap());
    fixture.configure("log4cplus.rootLogger=DEBUG\n");
    assert_eq!(logger.get_level().unwrap(), LogLevel::ERROR);
    let original = logger.configuration().unwrap();
    assert!(!logger.use_stdout(true, "%unsupported").unwrap());
    assert_eq!(logger.configuration().unwrap(), original);
    assert!(!logger.use_stdout(false, "%m%n").unwrap());
    assert!(!logger.use_stdout(true, "%m%n").unwrap());
}

#[test]
fn manually_added_stdout_is_idempotent_and_reload_discards_it() {
    let fixture = Fixture::new();
    fixture.configure("log4cplus.rootLogger=INFO\n");
    let logger = fixture.logger();
    assert!(!logger.use_stdout(false, "%unsupported").unwrap());
    assert!(logger.use_stdout(true, "%m%n").unwrap());
    assert!(!logger.use_stdout(true, "%unsupported").unwrap());
    assert!(!logger.use_stdout(false, "%unsupported").unwrap());
    assert!(!logger.use_stdout(true, "%unsupported").unwrap());
    logger.reload().unwrap();
    assert!(logger.use_stdout(true, "%m%n").unwrap());
}

#[test]
fn invalid_records_fail_before_creating_output() {
    let fixture = Fixture::new();
    fixture.configure(&fixture.file_configuration("INFO", "%m%n"));
    let logger = fixture.logger();
    assert!(matches!(
        logger.log(LogLevel::INFO, "bad\ncategory", "message"),
        Err(LoggerError::InvalidRecord)
    ));
    assert!(matches!(
        logger.log(LogLevel::INFO, "camera", &"x".repeat(MAX_RECORD_BYTES + 1)),
        Err(LoggerError::InvalidRecord)
    ));
    assert!(matches!(
        logger.log(
            LogLevel::INFO,
            &"c".repeat(MAX_CATEGORY_BYTES + 1),
            "message"
        ),
        Err(LoggerError::InvalidRecord)
    ));
    assert!(!fixture.path("output.log").exists());
}

#[cfg(unix)]
mod signals {
    use super::*;
    use std::{
        io::{self, BufRead, Write},
        process::{Child, Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };

    struct ManagedChild(Child);

    impl Drop for ManagedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn await_marker(receiver: &mpsc::Receiver<String>, marker: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let line = receiver
                .recv_timeout(remaining)
                .unwrap_or_else(|error| panic!("child did not report {marker}: {error}"));
            if line.ends_with(marker) {
                return;
            }
        }
    }

    #[test]
    fn sighup_child() {
        let Some(config) = std::env::var_os("C4_LOGGER_SIGHUP_CHILD_CONFIG") else {
            return;
        };
        let logger = logger_for(Path::new(&config));
        let _guard = logger.install_sighup().unwrap();
        logger.initialize().unwrap();
        println!("READY");
        io::stdout().flush().unwrap();
        for line in io::stdin().lock().lines() {
            match line.unwrap().as_str() {
                "log" => {
                    let receipt = logger.log(LogLevel::INFO, "child", "pulse").unwrap();
                    assert_eq!(receipt.written, 1);
                    assert!(receipt.failures.is_empty());
                    println!("LOGGED");
                    io::stdout().flush().unwrap();
                }
                "quit" => return,
                other => panic!("unexpected command {other}"),
            }
        }
    }

    #[test]
    fn actual_sighup_reloads_lazily_in_an_isolated_process() {
        let fixture = Fixture::new();
        fixture.configure(&fixture.file_configuration("INFO", "old:%m%n"));
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "signals::sighup_child", "--nocapture"])
            .env("C4_LOGGER_SIGHUP_CHILD_CONFIG", fixture.path("logger.conf"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut child = ManagedChild(child);
        let mut input = child.0.stdin.take().unwrap();
        let output = child.0.stdout.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in io::BufReader::new(output).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        await_marker(&receiver, "READY");
        assert!(!fixture.path("output.log").exists());
        fixture.configure(&fixture.file_configuration("INFO", "new:%m%n"));
        writeln!(input, "log").unwrap();
        input.flush().unwrap();
        await_marker(&receiver, "LOGGED");
        assert_eq!(
            fs::read_to_string(fixture.path("output.log")).unwrap(),
            "old:pulse\n"
        );

        assert!(
            Command::new("/bin/kill")
                .args(["-HUP", &child.0.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        // Signal delivery is asynchronous. Each acknowledged command is bounded;
        // retry until one observes the flag, rather than relying on a fixed sleep.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            writeln!(input, "log").unwrap();
            input.flush().unwrap();
            await_marker(&receiver, "LOGGED");
            let text = fs::read_to_string(fixture.path("output.log")).unwrap();
            if text.ends_with("new:pulse\n") {
                break;
            }
            assert!(Instant::now() < deadline, "SIGHUP did not request reload");
        }
        writeln!(input, "quit").unwrap();
        input.flush().unwrap();
        drop(input);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(status.success(), "child status {status}");
                break;
            }
            assert!(Instant::now() < deadline, "child did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        reader.join().unwrap();
    }
}
