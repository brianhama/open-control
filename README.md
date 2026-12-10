# OpenControl

An experimental Rust implementation of the Control4 Director compatibility boundary, targeting selected behavior from **3.3.3.660628-res**. The project includes a Director service, project database tools, Lua driver workers, authentication, discovery, system services, and a companion Node.js Broker.

Compatibility is incomplete. The implementation supports finite protocol and runtime subsets, and some behaviors deliberately use local policies where native behavior has not been established. It is not yet a complete replacement for a Control4 controller.

See [STATUS.md](STATUS.md) for the feature-by-feature inventory and [AGENTS.md](AGENTS.md) for source navigation.

OpenControl was previously named `c4-v2`. Existing bundle and native-profile
format identifiers, program checkpoint fingerprints, and reference-fixture
markers retain their original values for compatibility. Rust crate and
executable names remain as listed below.

## What is available

- XML/JSON commands over TCP and Unix sockets, optional TLS, response compression, protobuf codecs, and variable lifecycle events.
- SQLite project inspection, transactional working-project edits, registry storage, offline database bundles, and a bounded native XML/C4P transfer subset.
- Supervised Lua 5.1 and separate LuaJIT workers, encrypted scripts with explicit credentials, local command routing, variables, timers, persistence, and configured file/network access.
- Password and certificate authentication, explicit trust stores, optional CRL validation, and application-trust reload.
- Explicit JSON automation programs with variable triggers, named timers, and durable scheduler checkpoints.
- SDDP/SSDP discovery, a standalone `c4server`, system MIB handling, and configured button/rotary input.
- A Broker subset for Composer discovery, local JWTs, project XML, and synchronous command forwarding.
- `dman` maintenance tools and configurable logging.

Native C4L integration uses a separate i386 worker and selected host-service interfaces. Full native lifecycle support, native programming execution, hardware integrations, complete event coverage, and Navigator UI behavior remain unfinished. The documented Windows Composer connection reaches TLS and Broker authentication, but complete project loading is still unresolved.

## Build

Use a Unix-like development host with a Rust toolchain that supports edition 2024 and the locked dependencies. Native dependencies require a C/C++ toolchain, `make`, and Perl; the project builds vendored OpenSSL and Lua components and bundled SQLite. On macOS, install the Xcode Command Line Tools. The optional Broker requires Node.js 24 or later.

Run commands from the repository root:

```sh
cargo build --locked -p director -p c4-drivers --bins
```

This produces `target/debug/director` and `target/debug/c4-driver-worker`. Director locates its default worker beside its own executable.

LuaJIT must be built separately because the Lua 5.1 and LuaJIT Cargo features cannot share a dependency graph:

```sh
cargo build --locked \
  --manifest-path crates/c4-jit-worker/Cargo.toml \
  --target-dir target/jit
cp target/jit/debug/c4-driver-worker-jit target/debug/c4-driver-worker-jit
```

The root workspace excludes `c4-jit-worker`. A root workspace build or test does not include it. LuaJIT availability also depends on platform memory-control support; see its [runtime limitations](crates/c4-jit-worker/README.md).

Build the standalone maintenance and system-service executables as needed:

```sh
cargo build --locked -p c4-dman -p c4-system --bins
```

Add `--release` for optimized builds and use the corresponding `release` output directories. Protobuf bindings are checked in, so normal builds do not require `protoc`; see the [protobuf guide](crates/c4-protobuf/README.md) before regenerating them.

## Run a local Director

Create a dedicated working directory and start the service on loopback:

```sh
mkdir -p local/demo
target/debug/director serve \
  --listen 127.0.0.1:15020 \
  --working-project local/demo/project.db
```

The parent directory must exist. Director creates an empty project database if the selected file is missing and preserves a valid existing project on restart. Without `--working-project`, the default is `project.db` in the current directory. This basic command does not load drivers or configure automation programs.

The plain TCP session keeps project writes locked. Use an explicitly configured local Unix socket or authorized TLS session for project mutations. Stop the foreground service with Ctrl+C.

Inspect the CLI and supported surface in another terminal:

```sh
target/debug/director --help
target/debug/director serve --help
target/debug/director capabilities
target/debug/director schemas
```

`capabilities` is useful for command/API names, but some historical packaging descriptions refer to assets absent from this checkout. Consult [STATUS.md](STATUS.md) and the relevant source when assessing readiness.

## Service configuration and Composer

Director accepts a versioned JSON service configuration. For example, save this as `local/demo/service.json` after creating `local/demo`:

```json
{
  "schema_version": 1,
  "listen": "127.0.0.1:15020",
  "working_project": "project.db"
}
```

Validate and then start it:

```sh
target/debug/director check-config local/demo/service.json
target/debug/director serve-config local/demo/service.json
```

Explicit relative paths resolve against the service configuration file. `check-config` validates configuration and required inputs without starting listeners or driver callbacks. Optional fields select TLS, application trust, password credentials, drivers, programs, and effect journals; the authoritative schema is [service_config.rs](crates/director/src/service_config.rs).

For Composer, follow the [connection guide](crates/director/COMPOSER.md) and adapt the supplied [service](crates/director/examples/composer-service.json) and [identity](crates/director/examples/composer.json) examples. The example uses TCP 5020 and TLS 5021 and requires separately provisioned certificates and keys. Transport certificate trust and application authorization are distinct; password authentication alone does not unlock project writes.

Composer also uses the companion Broker. Configure it using the [Broker guide](broker/README.md), then run:

```sh
node broker/server.mjs /absolute/path/to/broker.json
```

The Broker has no npm dependencies. Its local JWT endpoint requires configured client-certificate trust, and protected Director forwarding requires separate backend authorization. A successful SSL connection indicator does not establish successful Composer project loading.

## Work with projects and drivers

Inspect explicit database and driver paths without starting a service:

```sh
target/debug/director inspect-db /absolute/path/to/project.db
target/debug/director inspect-project /absolute/path/to/project.db
target/debug/director inspect-driver /absolute/path/to/driver.c4i
target/debug/director dman --help
```

Inspection and execution are separate operations. Execute a selected Lua package with:

```sh
target/debug/director run-driver /absolute/path/to/driver.c4i
```

The package determines the Lua VM profile. Execution runs driver code and reports captured effects; those records do not establish delivery to physical devices. Service-loaded drivers use an explicit `driver_config`, and optional I/O capabilities require their own configuration. See the [driver runtime guide](crates/c4-drivers/README.md) for callbacks, persistence, filesystem access, networking, and limits.

Use deliberate working copies for writable service and maintenance paths. Offline transfer and maintenance commands require stopped writers and explicit paths; bundles preserve complete database contents, while native XML/C4P transfer rejects unsupported structures. Consult the relevant guide before choosing a format:

| Task | Documentation |
| --- | --- |
| Export and restore complete database bundles | [Offline bundles](crates/c4-project/BUNDLES.md) |
| Initialize native schemas or transfer the supported XML/C4P projection | [Native project transfer](crates/c4-project/NATIVE_XML.md) |
| Inspect or maintain project databases with dman | [dman](crates/c4-dman/README.md) |
| Configure explicit programs, triggers, and named timers | [Service programming](crates/c4-project/SERVICE_PROGRAMS.md) |
| Understand execution and checkpoint recovery | [Execution model](crates/c4-project/EXECUTION.md) |
| Provision credentials and application trust | [Authentication](crates/c4-auth/README.md) |
| Run the system MIB and input service | [c4server](crates/c4-system/C4SERVER.md) |

Loading a database does not execute its native `code_items`. Explicit service programs use the OpenControl execution model; native event/program mapping remains incomplete.

## Repository layout

The [root Cargo manifest](Cargo.toml) defines workspace membership.

| Path | Responsibility |
| --- | --- |
| `crates/director/` | CLI, service orchestration, command dispatch, and runtime integration |
| `broker/` | Node.js Broker compatibility service and independent container setup |
| `crates/c4-protocol/` | XML/JSON messages, framing, responses, compression, and event transport |
| `crates/c4-protobuf/` | Generated protobuf bindings, descriptors, and event codecs |
| `crates/c4-project/` | SQLite storage, hierarchy, transfer, registry, and program execution |
| `crates/c4-drivers/` | Driver packages, Lua 5.1 worker, host APIs, routing, persistence, and I/O |
| `crates/c4-jit-worker/` | Separate LuaJIT worker workspace and lockfile |
| `crates/c4-native/` | Native worker supervision, IPC, and host-service interfaces |
| `crates/c4-auth/` | Sessions, passwords, certificate authorization, and credential migration |
| `crates/c4-tls/` | TLS transport and peer certificate verification |
| `crates/c4-crypto/` | Shared cryptographic primitives and legacy envelopes |
| `crates/c4-system/` | Discovery, MIB service, configuration, input adapters, and c4server |
| `crates/c4-logger/` | Logging configuration, layouts, rotation, and syslog |
| `crates/c4-ui-core/` | MSP item models; no graphical Navigator application |
| `crates/c4-dman/` | Database maintenance and live diagnostics client |
| `Original Reference Implementation/` | Local reference artifacts outside the Rust workspace |

## Validation

Crates include unit and integration tests. Select checks that match the area being changed. Examples of focused commands are:

```sh
cargo test --locked -p c4-ui-core
cargo test --locked -p c4-system
cargo test --locked -p c4-project --test project_root --test composer --test items
cargo test --locked -p c4-protobuf --test manifest
node --test broker/server.test.mjs
```

LuaJIT checks use its separate manifest:

```sh
cargo test --locked \
  --manifest-path crates/c4-jit-worker/Cargo.toml \
  --target-dir target/jit
```

Some historical regression tests include files from `docs/evidence`, `tools/tests`, or other fixture locations absent from this checkout. A full workspace test run may fail at compilation until those fixtures are restored. Test availability varies by target, and synthetic or loopback tests do not establish physical-device compatibility. The commands above are usage examples, not a report of checks run for this README update.

## Run Director and Broker with Docker Compose

The root [Compose configuration](compose.yaml) builds and starts both services.
Director persists its project in the `director-data` volume. Broker waits for
Director's TCP listener to be healthy and reaches it at `director:15020` over
the private Compose network.

The Compose project is named `opencontrol`, with data stored in
`opencontrol_director-data` at `/var/lib/opencontrol` inside the container.
To reuse an existing installation, stop its old Compose stack without deleting
volumes, then set `DIRECTOR_DATA_VOLUME=c4-v2_director-data` when starting the
renamed stack. If the old stack used a custom project or volume name, use that
existing volume's actual name instead.

Copy [broker/compose.example.json](broker/compose.example.json) to a private
configuration directory as `broker.json`. Provide the referenced TLS certificate
and key, readable by the container's `node` user, and set `advertise_address` and
`common_name` to the actual controller identity. Keep `director_host` set to
`director`, `director_port` to `15020`, and the Broker listener on `0.0.0.0:8443`.

```sh
BROKER_CONFIG_DIR=/absolute/path/to/private-config \
BROKER_BIND_ADDRESS=127.0.0.1 \
docker compose up -d --build
```

Director is published at `127.0.0.1:15020`. Broker defaults to `127.0.0.1:443`;
set `BROKER_BIND_ADDRESS` to the host's LAN address for remote access and
`BROKER_PORT` to override its published port. See the [Broker guide](broker/README.md)
for TLS and client-certificate configuration. This default stack uses Director's
plain TCP transport for discovery and legacy reads. Protected mutations require
separate Director TLS and application-identity configuration, as described in the
[Composer guide](crates/director/COMPOSER.md).

The root [Dockerfile](Dockerfile) builds Director and both Lua workers directly
with Cargo, keeping LuaJIT in its separate workspace. The Broker also retains its
[standalone Compose configuration](broker/compose.yaml) for connecting to an
existing Director; that setup uses [broker/example.json](broker/example.json).

Some crate guides reference absent build scripts or root examples. Prefer
existing crate-local examples and current CLI help.
