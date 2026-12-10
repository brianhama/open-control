# Project Status

Source review: December 9, 2026. **Implemented** means the capability described in that row exists in this checkout; it does not imply complete Control4 compatibility or physical-device validation. **Not Implemented** means the described capability is absent or incomplete. Supported subsets and remaining work are listed separately. This inventory is based on source and crate documentation; no build or runtime tests were run for this documentation update.

## Overall Compatibility

| Feature | Description | Status |
| --- | --- | --- |
| Director compatibility service | Rust service with command transport, authentication, project storage, configured driver execution, and explicit programming. | Implemented |
| Complete Control4 Director replacement | Full command, driver, agent, event, hardware, and lifecycle compatibility with the reference 3.3.3 system remains incomplete. | Not Implemented |
| Capability inventory | CLI reports supported commands, driver APIs, protocol schemas, and known compatibility boundaries; some historical packaging claims refer to files absent from this checkout. | Implemented |
| Complete Composer project workflow | Connection and selected project commands exist, but the documented Windows attempt still fails to display the stored project correctly. Complete project loading and editing remain incomplete. | Not Implemented |

## Protocol and Event Transport

| Feature | Description | Status |
| --- | --- | --- |
| XML and JSON commands | Parse requests and encode responses and faults through the [protocol layer](crates/c4-protocol/src/commands.rs). | Implemented |
| TCP and Unix socket transport | Bounded NUL-delimited command framing, fragmented requests, and service connections. | Implemented |
| Response compression | Bounded raw DEFLATE helpers and the separate native-style gzip response envelope. | Implemented |
| Basic Director queries | Ping, version, project revision, controller identity, locale, location, timezone, and related read-only queries. | Implemented |
| Protobuf schemas and codecs | Generated bindings for 115 messages and 7 enums, wrapper codecs, and a schema inventory. Schema availability does not imply runtime event support. | Implemented |
| Variable lifecycle events | Subscription handling and delivery for variable events 35–38, with authorization checks and supported item filters. | Implemented |
| Selected unknown-field preservation | Wrapper codecs and the variable-change adapter retain supported unknown protobuf fields. | Implemented |
| Complete runtime event coverage | Hierarchy, driver, and other event families beyond the implemented variable subset, plus complete remote event policy. | Not Implemented |
| Universal protobuf unknown-field retention | Generated event structs do not retain every unknown field when decoded and re-encoded. | Not Implemented |

## Authentication and Cryptography

| Feature | Description | Status |
| --- | --- | --- |
| TLS transport | TLS 1.2/1.3 with configured server identity, optional verified client certificates, and bounded handshakes and I/O. | Implemented |
| Session authorization | Distinct anonymous, password-authenticated, locally authorized, certificate-authorized, and explicitly pinned TLS policies. | Implemented |
| Password authentication | Explicit PBKDF2 credential database and provisioning CLI; password-authenticated remote sessions retain the project write lock. | Implemented |
| Certificate challenge authorization | Per-connection random challenge, trusted certificate chain verification, and RSA SHA-256 signature validation. | Implemented |
| Offline CRLs and trust reload | Explicit CRL validation and optional application-trust watching, with failed-update retention and invalidation of prior certificate sessions. | Implemented |
| Composer TLS certificate pins | Opt-in authorization of an exact leaf fingerprint after transport certificate verification. | Implemented |
| Selected legacy credential migration | Offline migration of explicitly selected encrypted user records into replacement password verifiers. | Implemented |
| Native identity database lifecycle | Automatic `identity.db` import, native account activation, roles, and full account revocation behavior remain unresolved. | Not Implemented |
| Two-phase common-name handshake | Standalone codec, state machines, and recovered name-proof calculation; completion does not grant Director authorization. | Implemented |
| Cryptographic helpers | Hashes, HMAC, PBKDF2, random bytes, response digests, AES helpers, and the legacy AES envelope with explicit credentials. | Implemented |
| Automatic certificate management | Certificate issuance, renewal, online CRL/OCSP retrieval, and automatic enforcement of certificate expiry after session creation. | Not Implemented |

## Project Storage and Transfer

| Feature | Description | Status |
| --- | --- | --- |
| SQLite inspection and snapshots | Read-only database inspection and lossless ordinary-table snapshots, preserving unfamiliar columns and SQLite value types. | Implemented |
| Typed project storage | Schema-v4 hierarchy, bindings, events, programming records, and transactional variable operations on explicit working copies. | Implemented |
| Project and folder editing | Root initialization, supported hierarchy reads, rename, move, remove, settings edits, and save through the Composer command subset. | Implemented |
| Native-backed device editing | Complete creation and serialization of native-backed device items still depend on missing runtime support. | Not Implemented |
| Registry storage | Explicit SQLite registry with ID-preserving updates and nonoverwriting XML import. | Implemented |
| Native database initialization | Create empty project, state, and system databases using the captured native schema in a new directory. | Implemented |
| Offline database bundles | Export and restore all three databases with checksums and metadata validation; writers must remain stopped. | Implemented |
| Native XML transfer subset | Import and export supported hierarchy, scalar state, bindings, variables, and events without programming bodies. Unsupported data is rejected. | Implemented |
| Minimal C4P import | Import a bounded archive containing only an unencrypted, deflated `project.xml` member. | Implemented |
| Complete native project transfer | Full C4P resources, programming bodies, plugin payloads, binary/encrypted state transfer, and in-place/coerced imports. | Not Implemented |
| Legacy schema migrations | Automatic conversion of arbitrary older project/state/system schemas. | Not Implemented |
| Atomic online multi-database backup | Coordinated online snapshots and atomic publication across all three database files. Existing bundle operations require offline coordination. | Not Implemented |

## Lua Driver Execution and Persistence

| Feature | Description | Status |
| --- | --- | --- |
| Driver package loading | Inspect C4I/C4Z packages, metadata, properties, proxies, scripts, and packaged modules. | Implemented |
| Driver catalog and load planning | Resolve configured driver artifacts and construct explicit load plans from project identities and saved properties. | Implemented |
| Lua 5.1 execution | Restricted runtime with lifecycle, command, property, proxy, and variable callbacks. | Implemented |
| LuaJIT execution | Separate supervised worker selected by package metadata; excluded from the root workspace. Availability depends on platform memory-control support. | Implemented |
| Worker supervision | Separate processes, bounded IPC, operation deadlines, resource limits, failure reporting, and teardown. | Implemented |
| Encrypted scripts | Scheme 1 and scheme 2 execution with explicitly supplied credentials. | Implemented |
| Local command routing | Synchronous same-instance and cross-worker `SendToDevice`, preserving active VM state and shared deadlines. | Implemented |
| Driver variables and listeners | Declare, read, write, and delete variables; register listeners and deliver committed project feedback to loaded Lua drivers. | Implemented |
| Properties and utility APIs | Property updates and attributes, version/capability queries, XML/JSON conversion, Base64, and supported cryptographic APIs. | Implemented |
| Driver timers | Legacy timer IDs and modern callback timers with cancellation and repeating cadence; service polling drives execution. | Implemented |
| Replacement persistence backend | Per-device SQLite storage for bounded typed values and nested tables, surviving worker restarts. | Implemented |
| Native state database persistence | Explicit working `state.db` backend with get/set/list/delete operations and optional legacy AES encryption. See [the implementation](crates/c4-drivers/src/native_persistence.rs); this is newer than the driver README's limitation statement. | Implemented |
| Encrypted replacement persistence | The separate `persistence_path` backend rejects encrypted values; encrypted persistence is available only through the native database backend. | Not Implemented |
| Driver file sandbox | Explicit per-device Unix filesystem access with bounded handles, reads, writes, directories, and path/link checks. | Implemented |
| Additional file APIs and aliases | Native `LOGGING`, `MEDIA`, and `C4Z` aliases, move/unzip operations, and complete non-Unix filesystem support. | Not Implemented |
| Complete DriverWorks API coverage | Unsupported APIs fail explicitly; the implemented host API set does not cover every driver or media operation. | Not Implemented |

## Driver Networking

| Feature | Description | Status |
| --- | --- | --- |
| Outbound sockets | Explicitly allowlisted numeric endpoints for TCP, UDP, and verified TLS, with bounded queues and callbacks. | Implemented |
| Legacy HTTP requests | Asynchronous HTTP/HTTPS GET, POST, and PUT with tickets, cancellation, timeouts, and completion callbacks. | Implemented |
| TCP listeners | Explicitly allowed legacy TCP servers with accepted-client callbacks, sends, closes, and delimiter framing. | Implemented |
| TCP client objects | Bounded `CreateTCPClient` interface with reads, queued writes, callbacks, and close handling. | Implemented |
| Complete connection management | DNS, automatic reconnect, static manifest connections, and full native socket-option behavior remain incomplete. | Not Implemented |
| Additional network server types | UDP/TLS servers and object-style TCP servers are outside the implemented legacy TCP server subset. | Not Implemented |
| Modern web API and advanced HTTP | `C4:url()` objects, redirects, cookies, HTTP authentication, compressed responses, and client TLS certificates. | Not Implemented |

## Native C4L Integration

| Feature | Description | Status |
| --- | --- | --- |
| Native worker supervision | Rust supervisor and bounded IPC for a separately supplied i386 native worker, keeping native modules outside the Director process. | Implemented |
| Selected native host services | Persistence, declarations, bindings, project indices, system-event registration, and selected command/timer interfaces. Newly recovered facets still require runtime verification. | Implemented |
| Explicit native command dispatch | Typed command construction and bounded dispatch/probe support; a callback result does not establish physical delivery or complete command recognition. | Implemented |
| Native runtime ownership | Initialized instances with Director context can poll independently of the controller lock and receive committed project snapshot updates. | Implemented |
| Complete native driver lifecycle | Full initialization, late initialization, steady-state services, and arbitrary C4L compatibility remain incomplete. | Not Implemented |
| Automatic binding matching | Nonempty native automatic-binding match keys remain unsupported. | Not Implemented |
| Cross-worker native object sharing | Native object pointers cannot be exchanged as functioning objects between isolated workers. | Not Implemented |
| Complete native network command path | Full `SendToDevice` integration with native UI requests, legacy XML responses, and fallback routing remains pending. | Not Implemented |

## Automation and Programming

| Feature | Description | Status |
| --- | --- | --- |
| Typed program execution | Explicit commands, assignments, branches, delays, waits, macro calls, disabled blocks, and typed expressions. | Implemented |
| Service program configuration | Validated JSON programs with startup and committed-variable triggers, connected to working project variables and loaded Lua drivers. | Implemented |
| Named timers | Start, stop, restart, reset, pause, and resume; timer state conditions and associated program events. | Implemented |
| Durable execution checkpoints | SQLite scheduler recovery, program identity checks, stale-writer rejection, and quarantine of interrupted operations with uncertain effects. | Implemented |
| Native programming audit | Preserve and structurally inspect native `code_items` without automatically executing them. | Implemented |
| Native programming execution | Decode native control-flow rows and event bindings into executable programs with verified native timing and ordering. | Not Implemented |
| Calendar and native agent scheduling | Wall-clock/DST schedules, native timer-agent import, and complete scene/agent programming APIs. | Not Implemented |

## Discovery, System Services, and Hardware

| Feature | Description | Status |
| --- | --- | --- |
| SDDP and SSDP discovery | Explicitly configured UDP search, responses, announcements, identification, and expiring discovery caches. | Implemented |
| System MIB service | CRLF framing and supported ping/version, identify, location, suspend, and resume branches with TCP replies and traps. | Implemented |
| Standalone c4server | Foreground executable supervising the MIB listener, optional discovery, and configured input streams. | Implemented |
| Transport configuration | Primary/backup INI configuration storage with caller-supplied defaults. | Implemented |
| Button and rotary input | Configured Unix input streams, Linux 32/64-bit event decoding, logical button state, and button/dial traps. | Implemented |
| Board and device discovery | Automatic board identity, input-device selection, device pairing, and installation are not provided by the current discovery services. | Not Implemented |
| Hardware control adapters | Complete GPIO, Zigbee, Z-Wave, serial, relay, IR, LED, and backlight integrations. | Not Implemented |
| Operating-system power actions | Reboot and power-off requests are counted or returned as actions; c4server does not execute them. | Not Implemented |

## Broker and User Interface

| Feature | Description | Status |
| --- | --- | --- |
| Broker metadata endpoints | Node service exposes live Director identity/version, project revision, Broker identity, and reachability. | Implemented |
| Broker local JWT authentication | RS256 issuance after verified TLS client authentication, token verification, and command scope checks. | Implemented |
| Broker project and command forwarding | JWT-protected project XML and synchronous commands forwarded to Director with separately configured backend authorization. | Implemented |
| Complete Broker services | MQTT, WebSocket/event subscriptions, cloud account flows, identity-agent passwords/PINs, caches, asynchronous commands, and system management. | Not Implemented |
| MSP item models | In-memory properties, callbacks, icon-finder associations, and item-data retention in `c4-ui-core`. | Implemented |
| Navigator application | Screen rendering, navigation, Navigator networking/sessions, media-service integration, and full UI request routing. | Not Implemented |
| Native image selection | Complete image formatting, missing-art fallback, target-size selection, and multiple-image syntax. | Not Implemented |

## Diagnostics, Logging, and Packaging

| Feature | Description | Status |
| --- | --- | --- |
| dman database tools | Standalone `dman` and `director dman` support listings, guarded offline maintenance, supported project transfer, integrity checks, and structural XML comparison. | Implemented |
| dman live diagnostics client | Unix-socket variable and diagnostic requests with bounded replies; unsupported server RPCs return errors. | Implemented |
| Complete Director diagnostics RPCs | The Rust server does not yet implement every diagnostic operation exposed by the dman client. | Not Implemented |
| Native agent catalog discovery | `agents initialize` cannot yet discover names through native `GetAgentName` exports. | Not Implemented |
| Logging | Configurable levels, named loggers, layouts, console/file output, rotation, UDP syslog, and explicit reload support. | Implemented |
| Complete log4cplus compatibility | Full property/layout coverage, TCP syslog, and the native C++ logging ABI. | Not Implemented |
| Service configuration | Versioned JSON configuration, file validation, and `check-config` / `serve-config` CLI commands. | Implemented |
| Broker container definition | Independent Broker Dockerfile and Compose configuration are present; this review did not build or deploy them. | Implemented |
| Complete root container packaging | The root Dockerfile references absent `tools`, `docs/evidence`, and `packaging` inputs, so the checked-in recipe is incomplete. | Not Implemented |

