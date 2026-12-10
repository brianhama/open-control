# Registry utility

The `c4-project` package builds a standalone Rust `registry` executable using
the SQLite registry implementation. It provides get, set, remove, list and import
commands.

```sh
cargo build -p c4-project --bin registry

target/debug/registry --file /tmp/example-registry.db set --key example --value hello
target/debug/registry --file /tmp/example-registry.db get --key example
target/debug/registry --file /tmp/example-registry.db list
target/debug/registry --file /tmp/example-registry.db import --source /tmp/vault.xml --verbose
target/debug/registry --file /tmp/example-registry.db remove --key example
```

`-f`, `-k`, `-v` (set value/import verbose), `-s`, and `-h` are supported.
The global `--file` option also accepts `--file=PATH` and can occur after the
command. Keys and values use named options; they are not positional arguments.
Quote shell arguments containing spaces, punctuation, or shell metacharacters.

When `--file` is omitted, the utility uses `/opt/control4/etc/registry.db`.
Import defaults to `/etc/url_vault.xml`. Commands initialize a missing database
and its parent directories on first use, including `get` and `list`. They do
not replace existing files. Help and invalid arguments never open a database;
invalid XML is rejected before the destination is opened or created.

## Behavior

- `set` updates existing rows in place, preserving IDs and unknown columns.
  Empty values are accepted; empty keys are rejected.
- `remove` is silent, including when the key is absent.
- `get` prints the requested key and its value. A missing key or SQL NULL is
  displayed as an empty value, without inserting a row.
- `list` prints all rows in deterministic ID order.
- `get` and `list` use `key`/`value` headers, byte-counted widths, centered
  headers, dash separators, left-aligned data, and trailing tabs. The native
  header formatter's extra-space behavior for a one-byte width difference is
  retained. Empty lists still print the header and separator.
- `import` examines direct children of the document element for `name` and
  `value` children. Missing or empty pairs are skipped. Existing keys,
  including NULL-valued keys, are retained. The first occurrence of a new key
  wins. XML entities and CDATA are decoded. Text is not trimmed.
- Successful mutations are silent unless `import --verbose` is used. Verbose
  output follows document order: `importing "KEY" as "VALUE"` or
  `"KEY" already exists -- skipping`. Empty pairs produce no message.
- Successful commands exit 0. Help, missing/invalid commands, parse failures,
  and database errors exit 1. Errors go to stderr; tables, help, and verbose
  import messages go to stdout.

Example XML:

```xml
<vault>
  <entry><name>example</name><value>hello</value></entry>
  <entry><name>url</name><value>https://example.invalid/?a=1&amp;b=2</value></entry>
</vault>
```

## Director and library access

The existing Director interface remains available with explicit file paths and
JSON output:

```sh
director registry init /tmp/example-registry.db
director registry set /tmp/example-registry.db example hello
director registry get /tmp/example-registry.db example
director registry list /tmp/example-registry.db
director registry import /tmp/example-registry.db /tmp/vault.xml
director registry remove /tmp/example-registry.db example
```

Director requires an existing database except for `init`, which refuses an
existing destination. Its read commands use read-only connections and distinguish
missing entries from NULL values in JSON. The standalone utility provides the
command spelling, defaults, and human-readable presentation.

`Registry::import_xml_report` exposes committed import counts and ordered
`RegistryImportEvent` values for callers that need verbose output.
`Registry::import_xml` retains its existing counts-only API and does not allocate
the event strings.

## Compatibility limits

Deliberate local policies and remaining differences:

- Imports are atomic. Verbose messages are emitted only after commit, so failed
  imports cannot announce rolled-back writes.
- XML input is limited to 16 MiB, must be UTF-8, and rejects DTDs. Full pugixml encoding, namespace, and whitespace
  compatibility is not claimed; the Rust library preserves whitespace-only text.
- Existing databases must satisfy the schema and are never migrated
  implicitly. Invalid schemas, I/O failures and failed SQL statements are
  reported as errors instead of reproducing native logging/assertion behavior.
- List ordering is an explicit local policy. NULL rendering as empty text is
  also a local compatibility choice; the library keeps NULL distinct internally.
- Help and argument diagnostics use Clap, not Boost's exact text/layout.
  Unambiguous Boost long-option abbreviations and every parser edge case are
  not reproduced. Global `--file` placement is more flexible.
- The CLI does not access physical controllers, restore a backup, or change
  Director service configuration.

Validation:

```sh
cargo test -p c4-project --test registry --test registry_cli
```

Process tests cover persistence across invocations, stable IDs, removals,
missing/NULL values, literal and Unicode data, table formatting, XML duplicate
handling and verbose order, rollback without success output, invalid arguments,
help, malformed/DTD XML, and preservation of incompatible existing files.
