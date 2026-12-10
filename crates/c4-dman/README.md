# Rust dman

`c4-dman` implements database inspection, offline maintenance, native XML/C4P
transfer, and an explicit Unix-socket diagnostics client. The same implementation
is available as the standalone `dman` executable and `director dman`.

```sh
cargo build --locked -p c4-dman -p director
target/debug/dman --help
target/debug/director dman --help
```

The implemented commands and remaining limitations are listed below.

## Selecting a working project

The Rust default state directory is the current directory. Set `--state-dir`
explicitly for an existing working copy. `--config-file` / `-c` (before the
command group) reads `state-dir` and `socket-path` string settings from the native
`directorconfig/settings/setting` XML format. Explicit command-line paths win;
relative paths resolve from the current working directory. Other configuration
settings are ignored because this tool does not load drivers.

The socket defaults to `STATE_DIR/director.socket`. To address another
installation, supply its state, configuration and socket paths explicitly.

```sh
dman --state-dir /private/tmp/working-project project list
director dman --state-dir /private/tmp/working-project vars list
dman --config-file ./DirectorConfig.xml agents list
```

Successful commands emit JSON. Errors go to stderr with a nonzero exit status.
Listings preserve SQL NULL and use deterministic ordering; filtering uses literal
equality with SQL parameters. Irrelevant filters fail rather than being ignored.
Listings are bounded to 100,000 rows and 16 MiB; exceeding a limit fails without
returning a partial result. Database reads do not create missing files.

## Commands

| Command | Behavior |
| --- | --- |
| `agents list` | Read `system.db` agent catalog; does not discover loaded agents |
| `bindings list` | Join binding providers to bound consumers |
| `events list` | Join event code items to the owning device/event |
| `nb list` / `networkbindings list` | Read persisted network bindings |
| `variables list` / `vars list` | Default: persisted user variables belonging to item 100001 |
| `variables list --all` / `--system` | Explicitly labeled persisted rows; these may differ from live runtime variables |
| `variables list --live` | Get live user variables; `--all`, `--item`, and `--variable` select RPC forms |
| `project list` | Read item hierarchy metadata and enabled flags |
| `project initialize` / `init` | Create missing native-profile databases; preserve and validate existing ones |
| `project export --file FILE` | Export the supported native currentstate XML projection to a new private file |
| `project import --file FILE` | Import supported XML or single-member C4P into a new state directory |
| `project enable/disable --item ID` | Change persisted enabled flags recursively while offline |
| `project enable/disable --file DRIVER` | Select roots by exact driver filename and change their subtrees |
| `project remove --item ID` | Remove an eligible device/agent subtree and associated persisted records |
| `project clear` | Remove project/state/identity and recreate empty project/state, preserving system |
| `project check` | Local SQLite integrity/foreign-key checks and programming audit |
| `project diff LEFT RIGHT` | Structural XML comparison preserving text and sibling order; ignores attribute order and formatting whitespace |
| `diag conn`, `servers`, `timers` | Send GetNetworkConnections, GetNetworkServers, GetTimers |
| `diag memory [--director]` | Send GetDeviceMemoryUsage or GetDirectorMemoryUsage |
| `diag validatedb` | Send native ValidateDB; distinct from local `project check` |

`diagnostics` aliases `diag`. Use command `--help` for filters. Project filters
include `--item`, `--parent`, `--name`, `--file`, `--type`, and `--disabled`.
Bindings/network bindings use `--item` and `--binding`. Events use `--device`
and `--event`. Persisted variables support `--item`, `--variable`, `--type`,
`--name`, `--value`, `--description`, and `--readonly`.

## Offline operations

Stop every writer, including those on other hosts, and pass `--offline-confirmed`
for initialization, import/export, clear, enable/disable, and removal. A reachable
configured Director socket also refuses these operations. Socket detection does
not identify arbitrary writers or a Director using another socket. SQLite
WAL/SHM/journal sidecars are refused; close/checkpoint the working copy first.
Operations require quiescent working paths and are not an online backup protocol.

Clear, remove, enable, and disable prompt for confirmation; `--quiet` / `-q`
skips the prompt. Declining or EOF performs no mutation. The Rust prompt defaults
to no. Mutation failures return an error; ordinary item edits use transactions.
Clear and initialization publish multiple files sequentially, so an I/O failure
can leave partial state. Clear failures report the completed stages. Preserve a
separate working backup before destructive maintenance.

```sh
# Fresh profile (parent must already exist).
dman --state-dir /private/tmp/new-profile --offline-confirmed project init

# Export never overwrites an existing output.
dman --state-dir /private/tmp/new-profile --offline-confirmed \
  project export --file /private/tmp/project.xml

# Import into a different, new directory.
dman --state-dir /private/tmp/imported-profile --offline-confirmed \
  project import --file /private/tmp/project.xml

dman --state-dir /private/tmp/working-project --offline-confirmed \
  project disable --item 42 --quiet
```

Initialize accepts the supported 3.3.3 native schema only; it does not migrate old
databases or invent agent entries. See [native XML documentation](../c4-project/NATIVE_XML.md)
for transfer restrictions: programming bodies, plugin data, binary state, extra
C4P resources, and other unrepresented data fail explicitly. Coerced/in-place
import is recognized but refused; use a new directory. Structural `diff` does
not implement semantic exclusions or optional reporting flags.

## Live queries and remaining gaps

```sh
dman --socket-path /var/run/director.socket diag timers
director dman --socket-path /var/run/director.socket variables list --all --live
dman --socket-path /var/run/director.socket variables list --item 42 --variable 7 --live
```

Live results include the full response XML and an explicit `live_director` scope.
The client uses NUL-delimited c4soap framing, five-second read/write
deadlines and a 16 MiB response limit. Rejected, malformed, mismatched, oversized,
and truncated replies fail. Runtime variable filtering beyond the ID/user-only request forms is not implemented; unsupported filters are refused.
Diagnostics return full response XML. The Rust Director does not yet implement all diagnostic RPCs;
the client reports its rejection instead of manufacturing results.

`agents initialize` requires discovering names through native i386 C4L
`GetAgentName` exports. That ABI discovery is not implemented here: the command
fails explicitly without modifying the catalog. Native library loading, schema
migrations, full C4P/programming import, exact native output/error behavior, and
live-controller differential verification remain incomplete.

## Verification

Tests use synthetic databases and mock local sockets.

```sh
cargo test --locked -p c4-dman
cargo check --locked -p director
```
