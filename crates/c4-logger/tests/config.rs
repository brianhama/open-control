use c4_logger::config::*;
use c4_logger::{LogLevel, PatternLayout};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "c4-logger-config-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn discovery(&self) -> Discovery {
        let current_dir = self.0.join("checkout/build/bin");
        fs::create_dir_all(&current_dir).unwrap();
        Discovery {
            logging_dir: self.0.join("logging"),
            program_name: "director".into(),
            current_dir,
            environment_config: None,
        }
    }
    fn file(&self, path: impl AsRef<std::path::Path>, text: &str) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn discovery_uses_environment_then_program_then_default_then_nearest_debug() {
    let scratch = Scratch::new();
    let mut discovery = scratch.discovery();
    let debug = scratch.file("checkout/build/loggerDebug.conf", "");
    scratch.file("checkout/loggerDebug.conf", "");
    let default = scratch.file("logging/default.conf", "");
    let program = scratch.file("logging/director.conf", "");
    let environment = scratch.file("checkout/build/bin/override.conf", "");
    discovery.environment_config = Some("override.conf".into());
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.path, environment);
    assert_eq!(selected.source, ConfigSource::Environment);
    discovery.environment_config = Some("missing.conf".into());
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.path, program);
    assert_eq!(selected.source, ConfigSource::Program);
    fs::remove_file(program).unwrap();
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.path, default);
    assert_eq!(selected.source, ConfigSource::Default);
    fs::remove_file(default).unwrap();
    discovery.environment_config = Some(PathBuf::new());
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.path, debug);
    assert_eq!(selected.source, ConfigSource::Debug);
}

#[test]
fn development_search_stops_at_nearest_marker_and_debug_has_precedence() {
    let scratch = Scratch::new();
    let discovery = scratch.discovery();
    fs::create_dir(scratch.0.join("checkout/cmake-modules")).unwrap();
    let development = scratch.file("checkout/c4shared/loggerDebug.conf", "");
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.path, development);
    assert_eq!(selected.source, ConfigSource::Development);
    let debug = scratch.file("loggerDebug.conf", "");
    assert_eq!(discovery.discover().unwrap().unwrap().path, debug);
    fs::remove_file(debug).unwrap();
    fs::create_dir(scratch.0.join("checkout/build/cmake-modules")).unwrap();
    // The outer marker's valid configuration must not be selected past a nearer
    // marker that has no corresponding configuration.
    assert_eq!(discovery.discover().unwrap(), None);
}

#[test]
fn relative_logging_directory_resolves_against_explicit_current_directory() {
    let scratch = Scratch::new();
    let mut discovery = scratch.discovery();
    discovery.logging_dir = "configs".into();
    let path = discovery.current_dir.join("configs/director.conf");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();
    assert_eq!(discovery.discover().unwrap().unwrap().path, path);
}

#[test]
fn malformed_higher_priority_config_is_selected_without_silent_fallback() {
    let scratch = Scratch::new();
    let discovery = scratch.discovery();
    let selected = scratch.file("logging/director.conf", "broken");
    scratch.file("logging/default.conf", "log4cplus.rootLogger=OFF");
    assert_eq!(discovery.discover().unwrap().unwrap().path, selected);
    assert!(Configuration::load(&selected).is_err());
}

#[test]
fn discovery_accepts_existing_directory_but_configuration_load_rejects_it() {
    let scratch = Scratch::new();
    let mut discovery = scratch.discovery();
    discovery.environment_config = Some(discovery.current_dir.clone());
    let selected = discovery.discover().unwrap().unwrap();
    assert_eq!(selected.source, ConfigSource::Environment);
    assert!(Configuration::load(&selected.path).is_err());
}

#[test]
fn discovery_rejects_non_component_names_and_relative_current_directory() {
    let scratch = Scratch::new();
    let mut discovery = scratch.discovery();
    for name in ["", ".", "..", "../director", "/bin/director", "a/b", "a\0b"] {
        discovery.program_name = name.into();
        assert!(discovery.discover().is_err(), "{name:?}");
    }
    discovery.program_name = "director".into();
    discovery.current_dir = "relative".into();
    assert!(discovery.discover().is_err());
}

#[test]
fn properties_build_hierarchical_levels_appenders_and_additivity() {
    let config = Configuration::parse(concat!(
        "# bounded supported properties\n",
        "log4cplus.rootLogger=INFO, console\n",
        "log4cplus.threshold=DEBUG\n",
        "log4cplus.logger.device=WARN, errors\n",
        "log4cplus.category.device.radio=INHERITED\n",
        "log4cplus.additivity.device=false\n",
        "log4cplus.appender.console=log4cplus::ConsoleAppender\n",
        "log4cplus.appender.console.layout=log4cplus::PatternLayout\n",
        "log4cplus.appender.console.layout.ConversionPattern=%p %c %m%n\n",
        "log4cplus.appender.errors=log4cplus::ConsoleAppender\n",
        "log4cplus.appender.errors.LogToStdErr=TRUE\n",
        "log4cplus.appender.errors.Threshold=ERROR\n",
        "log4cplus.appender.errors.layout=log4cplus::SimpleLayout\n",
    ))
    .unwrap();
    assert_eq!(config.root_level, LogLevel::INFO);
    assert_eq!(config.root_appenders, ["console"]);
    assert_eq!(config.threshold, LogLevel::DEBUG);
    assert_eq!(config.loggers["device"].level, Some(LogLevel::WARN));
    assert_eq!(config.loggers["device"].appenders, ["errors"]);
    assert!(!config.loggers["device"].additive);
    assert_eq!(config.loggers["device.radio"].level, None);
    assert!(config.loggers["device.radio"].additive);
    assert_eq!(config.appenders["console"].output, Output::Stdout);
    assert_eq!(config.appenders["errors"].output, Output::Stderr);
    assert_eq!(config.appenders["errors"].threshold, LogLevel::ERROR);
    assert_eq!(
        config.appenders["console"].layout,
        PatternLayout::parse("%p %c %m%n").unwrap()
    );
    assert_eq!(
        config.appenders["errors"].layout,
        PatternLayout::parse("%p - %m%n").unwrap()
    );
}

#[test]
fn file_appender_retains_path_and_accepts_only_append_mode() {
    let config = Configuration::parse(concat!(
        "log4cplus.rootCategory=INFO, file\n",
        "log4cplus.appender.file=log4cplus::FileAppender\n",
        "log4cplus.appender.file.File=relative/path\\ name.log\n",
        "log4cplus.appender.file.Append=true\n",
    ))
    .unwrap();
    assert_eq!(
        config.appenders["file"].output,
        Output::File("relative/path name.log".into())
    );
    assert_eq!(
        config.appenders["file"].layout,
        PatternLayout::parse("%m%n").unwrap()
    );
    assert!(
        Configuration::parse(concat!(
            "log4cplus.appender.f=log4cplus::FileAppender\n",
            "log4cplus.appender.f.File=already-existing.log\n",
            "log4cplus.appender.f.Append=false\n",
        ))
        .is_err()
    );
}

#[test]
fn rolling_and_compressing_appenders_have_explicit_bounded_policies() {
    for (class, compressed) in [
        ("RollingFileAppender", false),
        ("CompressingFileAppender", true),
    ] {
        let command = if compressed {
            "log4cplus.appender.f.CompressionCmd=gzip\n"
        } else {
            ""
        };
        let config = Configuration::parse(&format!(
            "log4cplus.appender.f=log4cplus::{class}\n\
             log4cplus.appender.f.File=output.log\n\
             log4cplus.appender.f.MaxFileSize=1 MB\n\
             log4cplus.appender.f.MaxBackupIndex=15\n{command}"
        ))
        .unwrap();
        let Output::RollingFile { path, rotation } = &config.appenders["f"].output else {
            panic!("expected rolling output");
        };
        assert_eq!(path, &PathBuf::from("output.log"));
        assert_eq!(rotation.max_file_size(), 1024 * 1024);
        assert_eq!(rotation.max_backup_index(), 15);
        assert_eq!(rotation.compress(), compressed);
    }
}

#[test]
fn rollover_rejects_unbounded_sizes_counts_commands_and_conflicting_paths() {
    let base = "log4cplus.appender.f=log4cplus::RollingFileAppender\nlog4cplus.appender.f.File=output.log\n";
    for options in [
        "",
        "MaxFileSize=1 MB",
        "MaxBackupIndex=1",
        "MaxFileSize=0\nMaxBackupIndex=1",
        "MaxFileSize=-1\nMaxBackupIndex=1",
        "MaxFileSize=65 MB\nMaxBackupIndex=1",
        "MaxFileSize=1GB\nMaxBackupIndex=1",
        "MaxFileSize=18446744073709551615 MB\nMaxBackupIndex=1",
        "MaxFileSize=1\nMaxBackupIndex=0",
        "MaxFileSize=1\nMaxBackupIndex=1001",
        "MaxFileSize=1\nMaxBackupIndex=-1",
        "MaxFileSize=1\nMaxBackupIndex=word",
        "MaxFileSize=1\nMaxBackupIndex=1\nCompressionCmd=gzip",
    ] {
        let options = options
            .lines()
            .map(|line| format!("log4cplus.appender.f.{line}\n"))
            .collect::<String>();
        assert!(Configuration::parse(&format!("{base}{options}")).is_err());
    }
    let compress = base.replace("RollingFileAppender", "CompressingFileAppender");
    let sized = format!(
        "{compress}log4cplus.appender.f.MaxFileSize=1 MB\nlog4cplus.appender.f.MaxBackupIndex=1\n"
    );
    for command in [
        "",
        "gzip -f",
        "/bin/gzip",
        "gzip; touch /tmp/should-never-run",
    ] {
        assert!(
            Configuration::parse(&format!(
                "{sized}log4cplus.appender.f.CompressionCmd={command}\n"
            ))
            .is_err()
        );
    }
    assert!(Configuration::parse(&format!("{base}log4cplus.appender.f.MaxFileSize=1 MB\nlog4cplus.appender.f.MaxBackupIndex=1\nlog4cplus.appender.other=log4cplus::FileAppender\nlog4cplus.appender.other.File=output.log\n")).is_err());
    assert!(Rotation::new(MAX_ROTATION_BYTES + 1, 1, false).is_err());
    assert!(Rotation::new(1, MAX_BACKUP_INDEX + 1, false).is_err());
}

#[test]
fn comments_continuations_and_supported_escapes_are_parsed() {
    let config = Configuration::parse(concat!(
        "! comment\n",
        "log4cplus.rootLogger=INFO, \\\n",
        " console\n",
        "log4cplus.appender.console=log4cplus::ConsoleAppender\n",
        "log4cplus.appender.console.layout.ConversionPattern=prefix\\: %m%n\n",
    ))
    .unwrap();
    assert_eq!(config.root_appenders, ["console"]);
    assert_eq!(
        config.appenders["console"].layout,
        PatternLayout::parse("prefix: %m%n").unwrap()
    );
}

#[test]
fn unsupported_and_ambiguous_properties_fail_explicitly() {
    for text in [
        "broken",
        "unknown=value",
        "log4cplus.rootLogger=INVALID_LEVEL",
        "log4cplus.rootLogger=INHERITED",
        "log4cplus.rootLogger=NOTSET",
        "log4cplus.rootLogger=-1",
        "log4cplus.rootLogger=INFO, undefined",
        "log4cplus.rootLogger=INFO,",
        "log4cplus.rootLogger=INFO\nlog4cplus.rootLogger=WARN",
        "log4cplus.rootLogger=INFO\nlog4cplus.rootCategory=INFO",
        "log4cplus.logger.device=INFO\nlog4cplus.category.device=INFO",
        "log4cplus.additivity.device=maybe",
        "log4cplus.configDebug=true",
        "log4cplus.rootLogger=${LEVEL}",
        "log4cplus.rootLogger=INFO\\q",
        "log4cplus.rootLogger=INFO\\",
        "log4cplus.appender.a=log4cplus::RollingFileAppender",
        "log4cplus.appender.a=log4cplus::FileAppender",
        "log4cplus.appender.a=log4cplus::ConsoleAppender\nlog4cplus.appender.a.Unknown=true",
        "log4cplus.appender.a=log4cplus::ConsoleAppender\nlog4cplus.appender.a.LogToStdErr=yes",
        "log4cplus.appender.a=log4cplus::ConsoleAppender\nlog4cplus.appender.a.layout=unsupported",
        "log4cplus.appender.a=log4cplus::ConsoleAppender\nlog4cplus.appender.a.layout=log4cplus::SimpleLayout\nlog4cplus.appender.a.layout.ConversionPattern=%m%n",
        "log4cplus.appender.a.File=orphan.log",
        "log4cplus.logger.control\u{1}=INFO",
        "log4cplus.rootLogger=INFO\0",
    ] {
        assert!(Configuration::parse(text).is_err(), "{text:?}");
    }
}

#[test]
fn all_not_set_spellings_and_numeric_level_inherit_for_named_loggers() {
    for level in ["INHERITED", "NULL", "NOT_SET", "NOTSET", "-1", ""] {
        let config = Configuration::parse(&format!("log4cplus.logger.device={level}")).unwrap();
        assert_eq!(config.loggers["device"].level, None, "{level:?}");
    }
}

#[test]
fn empty_configuration_is_silent_and_loads_are_bounded() {
    let empty = Configuration::parse("# just a comment").unwrap();
    assert_eq!(empty, Configuration::default());
    assert!(empty.root_appenders.is_empty());
    assert!(Configuration::parse(&" ".repeat(MAX_CONFIG_BYTES + 1)).is_err());
    let scratch = Scratch::new();
    let large = scratch.file("large.conf", &"#".repeat(MAX_CONFIG_BYTES + 1));
    assert!(matches!(
        Configuration::load(&large),
        Err(ConfigError::TooLarge)
    ));
    let invalid_utf8 = scratch.0.join("invalid.conf");
    fs::write(&invalid_utf8, [0xff]).unwrap();
    assert!(Configuration::load(&invalid_utf8).is_err());
}
