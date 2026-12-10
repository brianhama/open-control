# Project structure

## Project overview

`OpenControl` is an experimental Rust implementation of the Control4 Director
compatibility boundary. It includes protocol handling, project storage, driver
execution, authentication, and controller services. Compatibility is incomplete;
read `README.md` for the intended behavior and limitations, and check the actual
source before treating documented features as established.

## Top-level layout

```text
OpenControl/
├── AGENTS.md                         # This project navigation guide
├── README.md                         # Overview, usage, and compatibility notes
├── Cargo.toml                        # Rust workspace members and shared settings
├── Cargo.lock                        # Root workspace dependency resolution
├── Dockerfile                        # Director and Lua worker container build
├── compose.yaml                      # Local container service configuration
├── .dockerignore                     # Docker build-context exclusions
├── .gitignore                        # Build, database, and credential exclusions
├── broker/                           # Independent Node.js Broker service and Docker Compose setup
└── crates/                           # Rust implementation and crate-local tests
```

An empty `AGENTS.ms` file also exists in the current checkout. It is not the
Markdown project guide; use `AGENTS.md`.

## Rust crates

The root `Cargo.toml` is authoritative for workspace membership. Most crates
follow the usual layout: `src/` contains implementation, `tests/` contains
integration tests, and `examples/`, where present, contains runnable examples
or diagnostic utilities. Unit tests may also live inside source modules.
Crate-local Markdown files describe the corresponding subsystem.

| Directory | Responsibility and useful entry points |
| --- | --- |
| `crates/director/` | Application CLI and service orchestration. Start at `src/main.rs`; `server.rs` handles the service, `controller.rs` coordinates state, and the driver, program, native, authorization, and command modules integrate the other crates. |
| `crates/c4-protocol/` | XML/JSON messages, command and response representations, transport framing, compression, and variable/event notifications. Start at `src/lib.rs`, `message.rs`, and `transport.rs`. |
| `crates/c4-protobuf/` | Protobuf types and event codecs. `src/generated/` contains generated Rust, and the descriptor set; `generate.py` and `generator/` provide generation tooling. See its README before regenerating files. |
| `crates/c4-project/` | SQLite project storage, items, registry, native project/XML import and export, database bundles, and program execution. See `BUNDLES.md`, `EXECUTION.md`, `NATIVE_XML.md`, and `SERVICE_PROGRAMS.md`. |
| `crates/c4-drivers/` | Driver package loading, Lua runtime APIs, worker supervision, routing, persistence, networking, timers, and encryption. The standard worker entry point is `src/bin/c4-driver-worker.rs`. Its README and API-specific Markdown guides explain the runtime boundaries. |
| `crates/c4-jit-worker/` | Separate `c4-driver-worker-jit` executable for LuaJIT packages, with its own manifest, lockfile, and tests. It reuses `c4-drivers` with the LuaJIT feature. |
| `crates/c4-native/` | Supervision and IPC for a separate process executing native C4L modules, plus host-service, binding, command, project, and variable interfaces. Start at `src/lib.rs`; `examples/probe.rs` is a diagnostic entry point. |
| `crates/c4-auth/` | Authentication backends, password and certificate handling, credential migration, and the two-phase handshake. |
| `crates/c4-tls/` | TLS transport and certificate trust configuration. |
| `crates/c4-crypto/` | Shared cryptographic primitives and legacy AES envelopes. |
| `crates/c4-system/` | System/MIB protocol and server, configuration storage, discovery, and I/O adapters. |
| `crates/c4-logger/` | Logging configuration, levels, layouts, rotation, and syslog support. |
| `crates/c4-ui-core/` | MSP item models and associated UI data structures; this is not a complete graphical application. |

`c4-jit-worker` is explicitly excluded from the root workspace because its Lua
VM feature selection must remain separate. Root workspace commands do not build
or test it. Its README explains the separate build procedure.
