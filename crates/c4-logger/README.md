# c4-logger

A Rust logging library providing lazy initialization, configuration discovery,
root levels, deferred reload, the stdout helper, and level-conversion
helpers. It includes a bounded subset of log4cplus properties and layouts so
those interfaces produce usable output. This is a library and example surface;
it does not install a global Rust logger, provide the native C++ ABI, or establish
complete log4cplus compatibility. Applications select and retain a handle for
their own diagnostics.

## Using the library

`Logger::from_env()` snapshots the executable invocation name, current directory,
and `C4_LOG_CONFIG`. `Logger::new(Discovery)` accepts explicit inputs, useful for
applications and synthetic tests. Neither constructor reads configuration,
opens a log destination, or registers a process signal handler. The first
operation initializes; repeated `initialize()` calls retain the active state.

```rust
use c4_logger::{
    Discovery, LogLevel, Logger, PatternLayout, Record,
    log_level_to_lx, log_lx_to_level,
};
use std::time::{SystemTime, UNIX_EPOCH};

// An explicitly selected, empty configuration for this example.
let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
let directory = std::env::temp_dir().join(format!(
    "c4-logger-readme-{}-{unique}", std::process::id()
));
std::fs::create_dir(&directory)?;
let config_path = directory.join("example.conf");
std::fs::write(&config_path, "")?;
let logger = Logger::new(Discovery {
    logging_dir: directory.join("logging"),
    program_name: "example".into(),
    current_dir: directory.clone(),
    environment_config: Some(config_path.clone()),
});
logger.initialize()?;
assert_eq!(logger.selected_config()?.unwrap().path, config_path);
logger.set_level(LogLevel::INFO)?;
assert!(!logger.enabled("example.device", LogLevel::DEBUG)?);
assert!(logger.enabled("example.device", LogLevel::INFO)?);

let record = Record {
    level: LogLevel::INFO,
    logger: "example.device",
    message: "ready",
    timestamp: UNIX_EPOCH,
    thread: "main",
};
let layout = PatternLayout::parse("%-5p %c{1}: %m%n")?;
assert_eq!(layout.format(&record)?, "INFO  device: ready\n");
assert_eq!(log_lx_to_level(4), 30_000);
assert_eq!(log_level_to_lx(30_000), 4);

// No appenders are configured, so this does not write anything.
assert_eq!(logger.log_record(&record)?.written, 0);
logger.shutdown()?;
std::fs::remove_dir_all(directory)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`get_level()` and `set_level(LogLevel)` read and change the root severity.
`LogLevel` retains raw `i32` values and provides `ALL`, `NOT_SET`, `TRACE`,
`DEBUG`, `INFO`, `WARN`, `ERROR`, `FATAL`, and `OFF`. Named loggers inherit the
nearest configured ancestor level, then the root level. Configuration and
appender thresholds also filter records. `enabled()` checks severity filtering;
it does not promise that a destination exists or that a write will succeed.

`log(level, category, message)` supplies the current time, thread name, actual
process ID, Rust thread identity, and the OS hostname on Unix.
`log_record(&Record)` accepts deterministic caller values and has no implicit
context. `log_record_with_context(&Record, &RecordContext)` additionally accepts
record-specific hostname, process ID, secondary thread identity, UTC offset and
timezone name. Cloned handles share
one configuration, file cache, and write mutex. Additive loggers send to their
own appenders and ancestors until a nonadditive logger stops propagation.
Attaching one appender at several levels can therefore write the same record
several times.

`Delivery.written` counts successful appender writes. `Delivery.failures`
reports output failures individually while later appenders are still tried.
Configuration, record, and layout errors return `LoggerError`; layouts are
rendered before any destination receives that record. Output writes can be
partial on an I/O failure, and delivery is not a transaction across files.

## Configuration selection and reload

Discovery follows the order:

1. An existing nonempty `C4_LOG_CONFIG` path.
2. `/etc/logging/<program_name>.conf`.
3. `/etc/logging/default.conf`.
4. The nearest `loggerDebug.conf` in the captured current directory or its
   ancestors, excluding the filesystem root.
5. Search upward again for the nearest existing `cmake-modules` marker, then
   probe that directory's `c4shared/loggerDebug.conf` once. A missing file beside
   the nearest marker does not continue searching farther outward. With no
   marker, the code still probes the filesystem root's
   `c4shared/loggerDebug.conf`.

Explicit `Discovery` values can replace the logging directory and program name.
The current directory must be absolute; relative override and logging-directory
paths resolve against it. Selection accepts an existing path of any type, but loading requires a regular UTF-8 file.
A missing override falls through. An unreadable or malformed selected file
returns an error; it does not silently fall through to a lower-priority file.
No selected file produces a silent configuration with root `DEBUG` and no
appenders. That empty fallback is local policy.

`request_reload()` marks initialization stale. The next operation repeats
discovery and reads file contents. `reload()` requests that work immediately.
The captured environment, invocation name, and directory are retained; changing
the process environment later does not change this `Logger`'s discovery inputs.
File contents and path existence are checked again. A successful reload replaces
levels, appenders, cached files, and any manually added stdout appender. A failed
reload returns its error and retains the previous active state. A later explicit
request can retry. This validation-before-replacement policy differs from the
native shutdown-before-configuration sequence.

`shutdown()` closes cached files and clears active configuration. A subsequent
operation initializes again. It does not permanently disable the handle.

On Unix, retain the guard returned by `logger.install_sighup()?` to opt in to
SIGHUP handling. The signal callback only marks an atomic reload flag; file and
configuration work occurs on the next ordinary operation. `signal-hook` chains an existing custom handler. Dropping the guard unregisters this flag
callback; it does not restore the original process signal dispatcher. An
application that owns signal handling can call `request_reload()` instead.

## Supported properties and output

`Configuration::parse()` parses text without filesystem access.
`Configuration::load()` adds read-only recursive `include PATH` support; paths
resolve against the containing file, while absolute paths remain absolute.
Statements apply in order, with later files/properties replacing earlier
included values. Duplicate keys within one physical file still fail. Replacing
an appender class retains generic layout/threshold options and removes inherited
class-specific options. This is the explicit subset policy for the supplied
default-to-application override structure. Missing includes, canonical cycles,
more than 64 loaded files, nesting beyond 16 include levels and more than 1 MiB
of aggregate source fail explicitly. No include is opened by `parse()`.

`Configuration::load_with_include_root(config, root)` validates an offline
filesystem tree: it maps absolute include paths below `root` and requires all
canonical files to remain there. The tree must be stable and trusted during
the read. Parsing/reload opens no output destinations. For example:

```properties
log4cplus.rootLogger=INFO, console
log4cplus.logger.device.radio=DEBUG
log4cplus.additivity.device.radio=true
log4cplus.appender.console=log4cplus::ConsoleAppender
log4cplus.appender.console.LogToStdErr=false
log4cplus.appender.console.layout=log4cplus::PatternLayout
log4cplus.appender.console.layout.ConversionPattern=%d{ISO8601} %-5p %c: %m%n
```

| Property | Supported values and behavior |
| --- | --- |
| `log4cplus.rootLogger` / `rootCategory` | `LEVEL[, appender...]`; root inheritance is rejected. |
| `log4cplus.logger.NAME` / `category.NAME` | Same list; omitted level, `INHERITED`, `NULL`, `NOT_SET`, `NOTSET`, or `-1` inherit. |
| `log4cplus.additivity.NAME` | `true` / `false`, default `true`. |
| `log4cplus.threshold` | Global minimum severity, default `ALL`. |
| `log4cplus.appender.ID` | `log4cplus::ConsoleAppender`, `log4cplus::FileAppender`, `log4cplus::RollingFileAppender`, `log4cplus::CompressingFileAppender`, or `log4cplus::SysLogAppender`. |
| `...appender.ID.LogToStdErr` | Console only: `true` selects stderr; default `false` selects stdout. |
| `...appender.ID.File` | File only: a nonempty path, required. |
| `...appender.ID.Append` | File only: `true`; default append mode. `false` is rejected. |
| `...appender.ID.MaxFileSize` | Rolling/compressing only, required: 1–67,108,864 bytes, with optional `B`, `KB` or `MB` suffix; a suffix uses powers of 1,024 and is case insensitive. |
| `...appender.ID.MaxBackupIndex` | Rolling/compressing only, required: 1–1,000 retained backups. |
| `...appender.ID.CompressionCmd` | Compressing only, required: exactly `gzip`. Encoding runs in process; no external command executes. |
| `...appender.ID.ident` | Syslog only, required: 1–48 printable ASCII bytes without spaces. |
| `...appender.ID.facility` | Syslog only: conventional `user`, `uucp`, `daemon`, `local0`–`local7` and other named facilities; default `user`. Unknown names fail. |
| `...appender.ID.Socket` | Syslog local Unix socket; absolute path required. Default `/dev/log` on Linux or `/var/run/syslog` on macOS. This property is a Rust extension. |
| `...appender.ID.host` / `SyslogHost` | Syslog numeric unicast UDP address; no DNS lookups. Omit for local output. Conflicting aliases or a simultaneous `Socket` fail. |
| `...appender.ID.port` | Remote syslog only: 1–65,535, default 514. |
| `...appender.ID.udp` | Syslog only: `true` (default). TCP syslog remains unsupported. |
| `...appender.ID.Threshold` | Appender minimum severity, default `ALL`. |
| `...appender.ID.layout` | `log4cplus::PatternLayout` or `log4cplus::SimpleLayout`. |
| `...appender.ID.layout.ConversionPattern` | PatternLayout only; default `%m%n`. SimpleLayout uses `%p - %m%n`. |

Severity names and booleans are case insensitive; severity integers are also
accepted. Property names and class names are case sensitive. Appender IDs do
not contain dots. Property lines use `key=value`; blank lines and whole-line
`#`/`!` comments are supported, as are backslash continuations and the escapes
`\\`, `\n`, `\r`, `\t`, `\=`, `\:`, `\ `, `\#`, and `\!`.
Duplicate keys within one file, conflicting aliases, unsupported escapes, interpolation,
undefined appenders, and unknown properties/classes/options fail explicitly.
This strict subset is local policy, not a replacement for every permissive
log4cplus configuration feature.

Files open lazily on their first eligible record. They append without truncating,
request mode `0600` for new Unix files, preserve permissions on existing files,
and require existing parent directories. Relative output paths follow the
process's current directory at open time; absolute paths are preferable when
the application can change directories. The file cache survives until successful
reload or shutdown. The crate flushes each appender write, without claiming
`fsync` durability for each record or cross-process record atomicity.
Filesystem checks assume directories are not
concurrently redirected by untrusted writers.

Rolling appenders check the file's byte length before each eligible write and
rotate when that record would exceed `MaxFileSize`. A record that exactly fills
the file stays there. An oversized record remains whole in an empty file; the
following record triggers its rollover. Backups use `.1`, `.2`, and so on, with
`.1` containing the most recently archived file. Compressing appenders use
`.1.gz`, `.2.gz`, and so on; they stream gzip with a zero timestamp and do not
include source filenames. Rotation retains at most `MaxBackupIndex` archives.
Reload and shutdown do not themselves rotate. Policies must be explicit;
native default sizes/counts and precise rotation timing have not been measured.

The active path and every configured archive slot must be regular files or
absent; rolling appenders reject symlinks. The implementation prepares private
scratch files before shifting backups, flushes and syncs prepared files, and
cleans scratch paths after errors. A gzip input larger than 65 MiB is rejected,
including an existing unexpectedly large file. The write mutex orders rollover
and records across cloned handles. Different appenders using the same literal
file path must use the same policy. Path aliases, other processes, and external
rotation require separate coordination. Backup shifts and active-file replacement
are separate renames; a mid-rotation error can leave partially shifted archives.
It reports an appender failure, retains a copy of the active contents, clears
the cached handle, and allows other appenders to proceed. No crash-atomic
multi-file transaction or retention guarantee across external file changes is
claimed.

Syslog opens a datagram socket lazily for each eligible delivery, with a 200 ms
write timeout. Local output uses a minimal `<PRI>ident: MESSAGE` Unix datagram;
the local daemon supplies its own receive metadata. Remote UDP output uses an
RFC 5424 header with the record's UTC timestamp, hostname, process ID and category.
Remote header fields require explicit record context or context captured by
`log()`; missing values fail that appender. Packets reject NUL and exceedance of
65,507 bytes. A successful send confirms socket acceptance, without promising
daemon processing or network receipt. There is no retry queue. The local framing
is a Rust policy; no byte parity with native libc syslog is claimed. Tests use
private Unix and loopback UDP receivers, never the system logging endpoint.

`use_stdout(true, pattern)` initializes and adds one root stdout appender only
when the root has no console appender of either stream. Repeated calls preserve
the existing console and its layout; `false` initializes but removes nothing.
Only a newly added appender parses the supplied pattern. Its return value is
`true` when an appender was added.

## Layouts, helpers, and bounds

PatternLayout supports `%%`, `%m` (message), `%p` (severity), `%c` (category),
`%c{N}` (last N category components), `%n` (LF), `%t` (caller thread name),
`%h` (short hostname), `%i` (process ID), `%T` (secondary thread identity), and
`%d` / `%d{FORMAT}` / `%D` / `%D{FORMAT}`. Fields accept minimum width, `-` for left alignment, and
`.N` for maximum width. Maximum width retains the rightmost Unicode scalar
values; widths count scalar values rather than display columns.

`%d` uses UTC. `%D` requires the record's UTC offset in seconds, strictly between
-24 and +24 hours. `%D{%Z}` also requires a timezone name. There is no guessed
timezone, implicit conversion of historical records using today's offset, or
automatic DST computation. `%h`, `%i`, and `%T` require their corresponding
context values. `PatternLayout::format_with_context()` supplies them directly;
missing/invalid context raises `LayoutError::MissingContext` before output.
`log()` captures the actual OS hostname/process ID and Rust `ThreadId` spelling,
which is not claimed to match the native secondary thread representation. Use
`log_record_with_context()` when a local-time pattern requires an offset.
All date formats use English month/day abbreviations. Named formats are
`ISO8601` (the default), `ABSOLUTE`, and `DATE`. Explicit date patterns support
`%%`, `%Y`, `%y`, `%m`, `%d`, `%H`, `%M`, `%S`, `%q` (milliseconds), `%z`, `%Z`,
`%b`, `%a`, and `%j`. Native locale and timezone behavior remains unverified.
Other conversions fail rather than silently producing plausible output.

`log_lx_to_level`, `log_level_to_lx`, and `log_level_to_string` implement the
integer mappings and exact `l4c::..._LOG_LEVEL` strings. The two
numeric helpers are asymmetric and preserve selected raw values; they are not
inverse enum conversions. Ordinary `%p` formatting uses the severity name or
raw integer, separately from the symbolic native helper.

Local bounds are 1 MiB across the complete configuration include graph, 16 KiB per layout pattern,
1,024 for field widths and category precision, 4,096 bytes per category or
configured logger/appender name, 1 MiB for combined category, message, and
thread input, 1 MiB per string context value, 1 MiB per rendered appender output,
and 8 MiB for all rendered
destinations for one delivery. The combined delivery bound is checked before
writing any destination. Categories reject control characters. These are
implementation limits, not controller limits. Synchronous stdout/file
writes can block on the destination;
the crate does not provide asynchronous queues or write deadlines.

## Validation

The selected upstream [log4cplus 1.2.1 pattern conversions](https://github.com/log4cplus/log4cplus/blob/REL_1_2_1/src/patternlayout.cxx)
and [syslog configuration/priority mapping](https://github.com/log4cplus/log4cplus/blob/REL_1_2_1/src/syslogappender.cxx)
guide this explicit subset. They do not prove that the vendor library uses that
exact upstream revision or establishes full runtime equivalence.

```sh
cargo test -p c4-logger --locked
cargo clippy -p c4-logger --all-targets --locked -- -D warnings
cargo run -p c4-logger --example validate --locked -- CONFIG [OFFLINE_ROOT]
printf 'hello\n' | C4_LOG_CONFIG=examples/logging.conf \
  cargo run -p c4-logger --example console --locked
```

Tests cover synthetic configuration selection and parsing, literal helper and
layout vectors, filtering/delivery, reload behavior, output failures, stdout
semantics, Unix SIGHUP handling, byte-boundary rollover, backup eviction,
gzip round trips, failed rollover recovery, symlink rejection, concurrent
record retention, recursive include bounds/root containment, explicit local
time metadata, and real private syslog receivers. Native runtime parity,
deployed effective output and
full log4cplus behavior remain separate work.
