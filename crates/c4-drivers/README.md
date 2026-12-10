# Driver host runtime

Package inspection and Lua execution are separate from device compatibility.
The runtime runs Lua 5.1, or a separate supervised LuaJIT worker, with explicit
credentials for encrypted packages.

## Persistent values

The documented `PersistSetValue`, `PersistGetValue`, `PersistDeleteValue` and
`PersistDeleteAll` APIs use a real SQLite database when
`RuntimeConfig.persistence_path` is explicitly configured. The same database can
serve several drivers; its primary key includes the device ID. Deleting all
values for one driver preserves every other driver's values. Missing values
return nil; false and empty strings remain distinct values. Writes commit
synchronously and survive worker restarts and later Lua callback failures.

Numbers, booleans, binary strings and nested tables have a bounded typed codec.
Numeric, string and Boolean table keys retain their types. Reads construct fresh
Lua tables. Unsupported values, cycles, excessive depth/size and
`encrypted=true` fail before changing a value. There are at most 4,096 values
per device, 4,096 codec nodes, depth 32, a serialized per-value cap of
`max_effect_bytes`, and a per-device aggregate cap eight times that value.

The database is a new OpenControl schema with a format identifier, opened only through
an explicit path. Newly created files use mode 0600. Foreign databases and
symbolic-link destinations are rejected; the runtime never migrates a controller
`state.db`. Its parent directory must already exist. The host owns
the configured path and its containing directories.

The [published DriverWorks persistence interface](https://snap-one.github.io/docs-driverworks-api/#persistence-interface)
specifies the exposed key/value types. The replacement database format,
synchronous commit timing, bounds and errors are local policy. Native save-thread
ordering, legacy `PersistData`, encrypted persistence and native state.db layout
remain unimplemented. Current documentation includes later OS releases; no
later-release encryption contract is inferred for the 3.3.3 profile.

## Driver files

`RuntimeConfig.filesystem` explicitly enables a sandbox beneath
`root_directory/<device_id>`. The configured root must already exist. The
per-device directory and new subdirectories use mode 0700; new files use mode
0600. Driver paths use the `SANDBOX` alias or the current sandbox directory.

The host implements `FileOpen`, `FileClose`, `FileIsValid`, `FileGetName`,
`FileGetPos`, `FileGetSize`, `FileSetPos`, `FileRead`, `FileWrite`,
`FileWriteString`, `FileGetOpenedHandles`, `FileSetDir`, `FileCreateDir`,
`FileExists`, `FileDelete`, `FileList` and `FileFreeSpace`.

Files open at the end. Seeking changes the read position, while writes append.
Binary reads/writes retain their bytes. Closed handles fail, EOF state is
observable, and reopening a file retains its data. Listing returns the current
directory's regular files in byte order, with nil for an empty list. Host limits
default to 32 open handles, 8 MiB per file and 1 MiB per operation; listings
stop after 4,096 directory entries. `FileFreeSpace` reports operating-system
available space; it does not assert an additional aggregate per-driver quota.

On Unix, safe rustix descriptor APIs use no-follow directory traversal and
no-follow file opens. Absolute paths, parent traversal, symbolic links and
multiply linked files cannot be opened through the file API. The driver receives
no unrestricted `io` or `os` library. This capability layer does not replace an
operating-system process sandbox or protect against a privileged external
process changing file permissions/links after they are opened.

Signatures and append semantics come from the
[published DriverWorks file interface](https://snap-one.github.io/docs-driverworks-api/#file-interface).
Native error return
counts, all EOF edges and exact filesystem behavior still need differential
probes. `LOGGING`, `MEDIA`, `C4Z`, legacy absolute directory names, move/unzip
operations and non-Unix support remain separate work.

## Socket connections

The optional `RuntimeConfig.network` enables only explicitly allowlisted
IP-address/port endpoints. `CreateNetworkConnection`, `GetBindingAddress`,
`SetBindingAddress`, `NetConnect`, `NetDisconnect` and `SendToNetwork` provide
real TCP, UDP and verified TLS 1.2+ connections. Binary payloads retain embedded
NULs, TCP partial writes remain queued, and UDP datagram boundaries survive.
`OnConnectionStatusChanged(binding, port, status)` and the pre-4.0
`ReceivedFromNetwork(binding, port, data)` callbacks run during `poll_network`;
timer polling also polls connections. Lua callbacks may send or disconnect.

The legacy `urlGet`, `urlPost` and `urlPut` APIs make bounded asynchronous HTTP
or HTTPS transfers. They return tickets and dispatch either the supplied
callback or `ReceivedAsync(ticket, data, code, headers, error)`. `urlGetTickets`,
`urlCancel`, `urlCancelAll` and `urlSetTimeout` manage ongoing transfers.
Cancellation closes the underlying socket and suppresses completion callbacks.
Runtime destruction cancels all remaining transfers. HTTPS verifies both the
certificate chain and the numeric destination IP. An optional `tls_ca_file`
adds provisioned trust anchors without disabling verification.

Explicit `allowed_listeners` enable the legacy TCP server APIs `CreateServer`,
`DestroyServer`, `ServerSend` and `ServerCloseClient`. They preserve literal
delimiter frames, binary identifiers and the documented peer/local port
distinction. `CreateTCPClient` also supplies a bounded numeric-endpoint object
interface with explicit reads, queued writes, callbacks and close handling.
See [NETWORK_SERVERS.md](NETWORK_SERVERS.md) and [TCP_CLIENT.md](TCP_CLIENT.md)
for capabilities and boundaries.

Defaults allow 32 socket connections and 32 concurrent HTTP transfers, 64 KiB
of pending data per connection or HTTP response body, 16 KiB socket receive
callbacks and 64 socket callbacks per poll. HTTP request headers have a 32 KiB
and 128-entry cap; framing headers are managed by the host. Canceled HTTP jobs
still consume transfer capacity until reaped, preventing cancel/start loops
from accumulating threads. Default overall HTTP timeout is 20 seconds; the
driver may select 1–300 seconds. Socket connection timeout defaults to 500 ms,
with supervised worker operations retaining their separate hard deadline.

The [published DriverWorks network and web interfaces](https://snap-one.github.io/docs-driverworks-api/#serial-and-network-interface)
provide the API signatures. Address allowlists, IP-only addressing, strict HTTP
framing, identity encoding, bounds, timeout defaults and errors are local
policies. DNS, multicast/broadcast, static manifest connections, automatic
reconnect, `NetPortOptions`, UDP/TLS and object-style TCP servers,
modern `C4:url()` objects, redirects,
HTTP authentication/cookies/compression, client TLS certificates and exact
native callback timing/error parity remain open. The host never treats a send
request as a delivery receipt.

## Validation

Variable listener registration and synchronous cross-worker callbacks are
documented in [LISTENERS.md](LISTENERS.md). They use a router-owned snapshot,
native Boolean return counts, immediate current-value callbacks, same-value and
self suppression, and the existing absolute-deadline/reentrant worker channel.
Director seeds project variables before driver initialization and forwards
committed external changes, including user-agent values without a Lua owner.

```sh
cargo test -p c4-drivers --locked
cargo clippy -p c4-drivers --all-targets --locked -- -D warnings
```

`tests/persistence.rs` verifies typed restart recovery, device isolation,
deletion, atomic rejection of unsupported values, foreign database preservation
and symlink refusal. `tests/filesystem.rs` exercises actual binary files,
append/seek/EOF and handle state, reopening, directories, file sizes, listing,
aliases, traversal, symlinks, hard links and I/O limits. These synthetic tests
do not establish physical-device or complete native DriverWorks compatibility.


## Timers

Both Lua 5.1 and supervised LuaJIT drivers support `C4:SetTimer(delay_ms,
callback, repeat)` alongside legacy `AddTimer`/`KillTimer`. Modern timers return
a userdata with `Cancel()`. A one-shot calls `callback(timer)`; a repeat calls
`callback(timer, skips)` using the same userdata returned when scheduled.
Repeats skip missed intervals and preserve their original cadence. A canceled
callback cannot run later in the same polling batch. Active timers retain their
callbacks even if Lua drops its handle; expiration/cancellation release captures.

```lua
local timer = C4:SetTimer(1000, function(timer, skips)
    print("Timer fired; skipped intervals: " .. skips)
    timer:Cancel()
end, true)
```

The service drives polling automatically. Standalone callers must call
`poll_timers()`; deterministic probes can use `poll_timers_at(elapsed_ms)`.
Delays accept 1..2147483647 milliseconds after truncating a numeric fractional
part. There are at most 4096 active timers across both APIs and 1024 callback
invocations per poll. Modern callback errors become bounded error-log effects;
other due timers continue, and the repeating timer keeps its cadence. Timers are
VM-local and do not survive worker restart.
