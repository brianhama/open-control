use c4_logger::config::{MAX_CONFIG_BYTES, MAX_INCLUDE_DEPTH, MAX_INCLUDE_FILES};
use c4_logger::syslog::{MAX_SYSLOG_BYTES, SyslogConfig, SyslogEndpoint};
use c4_logger::{
    Configuration, Discovery, LayoutError, LogLevel, Logger, Output, PatternLayout, Record,
    RecordContext,
};
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};
use tempfile::TempDir;

fn logger(path: &Path) -> Logger {
    Logger::new(Discovery {
        logging_dir: path.parent().unwrap().join("unused"),
        program_name: "test".into(),
        current_dir: path.parent().unwrap().into(),
        environment_config: Some(path.into()),
    })
}

#[test]
fn includes_use_statement_order_and_override_inherited_classes_without_opening_destinations() {
    let dir = TempDir::new().unwrap();
    let base = dir.path().join("base.conf");
    fs::write(&base, "log4cplus.rootLogger=INFO, ROOT\nlog4cplus.appender.ROOT=log4cplus::CompressingFileAppender\nlog4cplus.appender.ROOT.MaxFileSize=1 MB\nlog4cplus.appender.ROOT.MaxBackupIndex=15\nlog4cplus.appender.ROOT.CompressionCmd=gzip\nlog4cplus.appender.ROOT.layout=log4cplus::PatternLayout\nlog4cplus.appender.ROOT.layout.ConversionPattern=%D{%Y-%m-%d %H:%M:%S.%q %z} %h [%i] (%T) %p: %m%n\n").unwrap();
    let app = dir.path().join("application.conf");
    fs::write(&app, "include base.conf\nlog4cplus.rootLogger=WARN, ROOT\nlog4cplus.appender.ROOT=log4cplus::SysLogAppender\nlog4cplus.appender.ROOT.ident=director\nlog4cplus.appender.ROOT.facility=uucp\n").unwrap();
    let config = Configuration::load(&app).unwrap();
    assert_eq!(config.root_level, LogLevel::WARN);
    let Output::Syslog(output) = &config.appenders["ROOT"].output else {
        panic!("expected syslog");
    };
    assert_eq!(output.ident(), "director");
    assert_eq!(output.facility(), 8);
    assert!(matches!(output.endpoint(), SyslogEndpoint::Local(_)));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert!(Configuration::parse("include base.conf").is_err());
    // Includes are inserted where written; the included file can override an
    // earlier parent property, while a later parent property takes precedence.
    fs::write(&app, "log4cplus.rootLogger=ERROR\ninclude minimal.conf\n").unwrap();
    fs::write(
        dir.path().join("minimal.conf"),
        "log4cplus.rootLogger=DEBUG\n",
    )
    .unwrap();
    assert_eq!(
        Configuration::load(&app).unwrap().root_level,
        LogLevel::DEBUG
    );
}

#[test]
fn recursive_include_cycles_depth_file_count_and_aggregate_bytes_are_bounded() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("root.conf");
    fs::write(&root, "include next.conf\n").unwrap();
    fs::write(dir.path().join("next.conf"), "include root.conf\n").unwrap();
    assert!(
        Configuration::load(&root)
            .unwrap_err()
            .to_string()
            .contains("cycle")
    );
    for depth in 0..=MAX_INCLUDE_DEPTH + 1 {
        fs::write(
            dir.path().join(format!("depth{depth}.conf")),
            if depth <= MAX_INCLUDE_DEPTH {
                format!("include depth{}.conf\n", depth + 1)
            } else {
                "".into()
            },
        )
        .unwrap();
    }
    assert!(
        Configuration::load(&dir.path().join("depth0.conf"))
            .unwrap_err()
            .to_string()
            .contains("depth/file")
    );
    fs::write(dir.path().join("empty.conf"), "").unwrap();
    fs::write(&root, "include empty.conf\n".repeat(MAX_INCLUDE_FILES)).unwrap();
    assert!(
        Configuration::load(&root)
            .unwrap_err()
            .to_string()
            .contains("depth/file")
    );
    fs::write(
        dir.path().join("big.conf"),
        "#".repeat(MAX_CONFIG_BYTES / 2 + 1),
    )
    .unwrap();
    fs::write(&root, "include big.conf\ninclude big.conf\n").unwrap();
    assert!(matches!(
        Configuration::load(&root),
        Err(c4_logger::ConfigError::TooLarge)
    ));
}

#[test]
fn rooted_loading_remaps_absolute_paths_and_rejects_escapes_and_missing_files() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("etc/logging")).unwrap();
    let root = dir.path().join("etc/logging/director.conf");
    fs::write(&root, "include /etc/logging/default.conf\n").unwrap();
    fs::write(
        dir.path().join("etc/logging/default.conf"),
        "log4cplus.rootLogger=FATAL\n",
    )
    .unwrap();
    assert_eq!(
        Configuration::load_with_include_root(&root, dir.path())
            .unwrap()
            .root_level,
        LogLevel::FATAL
    );
    fs::write(&root, "include ../../../missing.conf\n").unwrap();
    assert!(Configuration::load_with_include_root(&root, dir.path()).is_err());
    #[cfg(unix)]
    {
        let other = TempDir::new().unwrap();
        fs::write(
            other.path().join("outside.conf"),
            "log4cplus.rootLogger=OFF\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            other.path().join("outside.conf"),
            dir.path().join("etc/logging/linked.conf"),
        )
        .unwrap();
        fs::write(&root, "include linked.conf\n").unwrap();
        assert!(
            Configuration::load_with_include_root(&root, dir.path())
                .unwrap_err()
                .to_string()
                .contains("escapes")
        );
    }
}

#[test]
fn explicit_record_context_formats_local_time_host_process_and_secondary_thread() {
    let record = Record {
        level: LogLevel::INFO,
        logger: "director",
        message: "ready",
        timestamp: UNIX_EPOCH + Duration::from_millis(123),
        thread: "named",
    };
    let context = RecordContext {
        hostname: Some("controller.example"),
        process_id: Some(1234),
        thread_id: Some("secondary-99"),
        utc_offset_seconds: Some(-8 * 3600),
        timezone_name: Some("PST"),
    };
    let layout = PatternLayout::parse(
        "%d{%Y-%m-%d %H:%M:%S %z}|%D{%Y-%m-%d %H:%M:%S.%q %z %Z} %h [%i] (%T/%t)",
    )
    .unwrap();
    assert_eq!(
        layout.format_with_context(&record, &context).unwrap(),
        "1970-01-01 00:00:00 +0000|1969-12-31 16:00:00.123 -0800 PST controller [1234] (secondary-99/named)"
    );
    for pattern in ["%D", "%h", "%i", "%T"] {
        assert!(matches!(
            PatternLayout::parse(pattern).unwrap().format(&record),
            Err(LayoutError::MissingContext(_))
        ));
    }
    assert!(matches!(
        PatternLayout::parse("%D{%Z}").unwrap().format_with_context(
            &record,
            &RecordContext {
                utc_offset_seconds: Some(0),
                ..RecordContext::default()
            }
        ),
        Err(LayoutError::MissingContext(_))
    ));
    assert!(
        PatternLayout::parse("%D")
            .unwrap()
            .format_with_context(
                &record,
                &RecordContext {
                    utc_offset_seconds: Some(86_400),
                    ..context
                }
            )
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn logger_current_context_uses_actual_process_host_and_thread_identity() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("logger.conf");
    let output = dir.path().join("output.log");
    fs::write(&config, format!("log4cplus.rootLogger=INFO, f\nlog4cplus.appender.f=log4cplus::FileAppender\nlog4cplus.appender.f.File={}\nlog4cplus.appender.f.layout.ConversionPattern=%h|%i|%T|%m%n\n", output.display())).unwrap();
    assert_eq!(
        logger(&config)
            .log(LogLevel::INFO, "test", "live")
            .unwrap()
            .written,
        1
    );
    let host = nix::unistd::gethostname().unwrap().into_string().unwrap();
    assert_eq!(
        fs::read_to_string(&output).unwrap(),
        format!(
            "{}|{}|{:?}|live\n",
            host.split('.').next().unwrap(),
            std::process::id(),
            std::thread::current().id()
        )
    );
}

#[test]
fn udp_syslog_sends_literal_rfc5424_packet_to_private_receiver() {
    let receiver = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("logger.conf");
    fs::write(&config, format!("log4cplus.rootLogger=INFO, s\nlog4cplus.appender.s=log4cplus::SysLogAppender\nlog4cplus.appender.s.ident=director\nlog4cplus.appender.s.facility=uucp\nlog4cplus.appender.s.host=127.0.0.1\nlog4cplus.appender.s.port={}\nlog4cplus.appender.s.layout.ConversionPattern=%p: %m%n\n", receiver.local_addr().unwrap().port())).unwrap();
    let logger = logger(&config);
    let record = Record {
        level: LogLevel::WARN,
        logger: "radio",
        message: "receiver check",
        timestamp: UNIX_EPOCH + Duration::from_millis(123),
        thread: "caller",
    };
    let context = RecordContext {
        hostname: Some("synthetic-host"),
        process_id: Some(42),
        ..RecordContext::default()
    };
    let receipt = logger.log_record_with_context(&record, &context).unwrap();
    assert_eq!(receipt.written, 1);
    assert!(receipt.failures.is_empty());
    let mut bytes = [0; 1024];
    let length = receiver.recv(&mut bytes).unwrap();
    assert_eq!(
        &bytes[..length],
        b"<68>1 1970-01-01T00:00:00.123Z synthetic-host director 42 radio - WARN: receiver check\n"
    );
    let absent = logger.log_record(&record).unwrap();
    assert_eq!(absent.written, 0);
    assert_eq!(absent.failures.len(), 1);
}

#[cfg(unix)]
#[test]
fn local_syslog_uses_explicit_private_socket_and_reports_missing_receiver() {
    use std::os::unix::net::UnixDatagram;
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("syslog.sock");
    let receiver = UnixDatagram::bind(&socket).unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let config = dir.path().join("logger.conf");
    fs::write(&config, format!("log4cplus.rootLogger=INFO, s\nlog4cplus.appender.s=log4cplus::SysLogAppender\nlog4cplus.appender.s.ident=director\nlog4cplus.appender.s.facility=local5\nlog4cplus.appender.s.Socket={}\n", socket.display())).unwrap();
    let logger = logger(&config);
    assert_eq!(
        logger
            .log(LogLevel::ERROR, "test", "local receiver")
            .unwrap()
            .written,
        1
    );
    let mut bytes = [0; 1024];
    let length = receiver.recv(&mut bytes).unwrap();
    assert_eq!(&bytes[..length], b"<171>director: local receiver\n");
    fs::remove_file(&socket).unwrap();
    let receipt = logger.log(LogLevel::ERROR, "test", "failed").unwrap();
    assert_eq!(receipt.written, 0);
    assert_eq!(receipt.failures.len(), 1);
}

#[test]
fn syslog_bounds_invalid_headers_and_configuration_fail_explicitly() {
    let endpoint = SyslogEndpoint::Udp("127.0.0.1:1514".parse().unwrap());
    assert!(SyslogConfig::new(endpoint.clone(), "bad ident".into(), 1).is_err());
    assert!(SyslogConfig::new(endpoint.clone(), "valid".into(), 24).is_err());
    let output = SyslogConfig::new(endpoint, "director".into(), 8).unwrap();
    let record = Record {
        level: LogLevel::INFO,
        logger: "radio",
        message: "",
        timestamp: UNIX_EPOCH,
        thread: "",
    };
    let context = RecordContext {
        hostname: Some("host"),
        process_id: Some(42),
        ..RecordContext::default()
    };
    assert!(
        output
            .encode(&record, &context, &"x".repeat(MAX_SYSLOG_BYTES))
            .is_err()
    );
    assert!(output.encode(&record, &context, "NUL\0message").is_err());
    for properties in [
        "host=example.com",
        "facility=unknown",
        "udp=false",
        "host=127.0.0.1\nport=0",
        "host=127.0.0.1\nSyslogHost=127.0.0.2",
        "host=127.0.0.1\nSocket=/tmp/never-open",
        "port=514",
        "Socket=relative",
    ] {
        let extra = properties
            .lines()
            .map(|line| format!("log4cplus.appender.s.{line}\n"))
            .collect::<String>();
        assert!(Configuration::parse(&format!("log4cplus.appender.s=log4cplus::SysLogAppender\nlog4cplus.appender.s.ident=director\n{extra}")).is_err(), "{properties}");
    }
}
