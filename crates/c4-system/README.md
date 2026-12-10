# c4-system

The crate now includes a runnable Rust **c4server**, with a supervised TCP MIB
listener, optional c4server SSDP discovery, and explicit Linux button/rotary
input streams. See [C4SERVER.md](C4SERVER.md) for running it, configuration,
and remaining compatibility limits. The same runtime is
available as a library for embedding in Director.

A bounded Rust implementation of six c4server MIB branches,
a CRLF protocol codec, an optional TCP host and transport-style INI persistence.
The caller selects discovery and button-input adapters. The provided
`RecordingAdapter` records effects and performs no hardware, discovery or
process operations. The optional `discovery` and `adapters` modules provide
bounded real UDP discovery and a nonblocking Unix-stream input adapter.

## Public service API

```rust
use c4_system::{Request, RecordingAdapter, SystemService};

let mut service = SystemService::new("opencontrol-demo")?;
let mut adapter = RecordingAdapter::default();
let result = service.handle(&Request {
    id: 0x23ab,
    mib: "c4.tp.setloc".into(),
    data: "Office".into(),
}, &mut adapter)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`DispatchResult` contains an optional direct response, traps, the resulting
button state and individual effect outcomes. Trap delivery or discovery errors
remain observable without suppressing later logical actions. Location changes
are forwarded and echoed; this crate does not invent persistent location
storage. Unknown MIBs return a normal response containing `error`, without
effects. The connection remains usable.

| MIB | Logical behavior |
|---|---|
| `c4.bs.ping`, `c4.bs.gv` | Version response |
| `c4.tp.ident` | Trap broadcast followed by adapter discovery identification; no direct reply |
| `c4.tp.setloc` | Trap broadcast followed by an echo response |
| `c4.tp.suspend` | Button state `Complete`, then adapter notification |
| `c4.tp.resume` | Adapter input drain capped at 1,024 bytes, then button state `Normal` even if draining fails |

Suspend/resume are button notifications. The implementation does not invoke
operating-system sleep, reboot, poweroff or process signals.

## Wire subset

`FrameDecoder::push` accepts fragmented/coalesced **CRLF** frames and enforces a
payload limit excluding the two delimiter bytes. A framing error poisons the
decoder: the caller must discard it and close the connection. `finish` detects
an incomplete final frame. Each call's returned frame count is bounded by the
caller's input chunk size; the TCP host uses fixed 4,096-byte reads.

`parse_request(payload_without_crlf, limit)` accepts a version-0 header, an
opaque ASCII letter packet type and a hexadecimal ID, followed by a MIB token
and optional data. It supports an optional `0x` ID prefix and discards ASCII
separator spaces before MIB/data. It retains data case, quotes and interior
spaces. For example:

```text
0g002a c4.bs.ping\r\n
0s002b c4.tp.setloc "Front Door"\r\n
```

The `g`/`s` bytes here are opaque parser input; the c4server dispatcher
uses ID, MIB and data without consulting that byte. The Rust parser does not
assign query/set privileges to it.

Native reply/trap builders use `0r` and `0t`, respectively. The external native
`itoax(uint32_t, string&)` helper emits **four lowercase hexadecimal digits from
the low 16 bits**. Consequently `id=0x123ab` produces:

```text
0r23ab c4.tp.setloc Office\r\n
0t23ab c4.tp.ident 1\r\n
```

The native version-data literal deliberately starts with a space. A ping reply
therefore has two spaces between the MIB and the opening quote:

```text
0r002a c4.bs.ping  "C4Server Version: 3.3.3.660628-res"\r\n
```

The Rust acceptance policy is deliberately narrower than the native parser:
UTF-8 only, version 0, an ASCII-letter packet type, checked `u32` hexadecimal
IDs, MIB tokens of at least four ASCII graphic bytes, no embedded NUL/CR/LF,
and strict CRLF delimiters. Native CTL/MAC wrappers, short error/trap subfields,
overflow/trailing-garbage ID permissiveness are unsupported. This is a
documented compatibility subset, not a claim of
complete C4Protocol equivalence. No native runtime was executed to generate the
vectors; they are independent literals derived from instruction operands.

## Optional TCP host

```rust,no_run
use c4_system::{RecordingAdapter, ServerConfig, SystemServer, SystemService};
use std::sync::{Arc, atomic::AtomicBool};

let config = ServerConfig::default(); // 127.0.0.1:15116, not the vendor's port
let service = SystemService::with_limit("opencontrol-demo", config.max_frame_bytes)?;
let server = SystemServer::bind(config, service, RecordingAdapter::default())?;
let stop = Arc::new(AtomicBool::new(false));
let report = server.run(stop)?;
let effects = server.with_adapter(|adapter| adapter.clone())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Binding occurs only on `SystemServer::bind` with the supplied address. The host
keeps service/adapter state shared across bounded client workers, broadcasts
traps to active clients including the sender, serializes each connection's
writes, closes failed recipients, reaps workers during operation and joins them
on shutdown. Read polling observes the shutdown flag. Each frame write has an
absolute deadline including contention for its writer lock. Invalid requests
close that connection; unknown MIBs receive the native `error` reply. The host
continues reading after supported no-reply requests.

Defaults are 16 clients, 64 KiB payloads, 100 ms read polling and a one-second
write deadline. Configuration rejects zero/unsupported resource bounds.
`RecordingAdapter` defaults to 1,024 stored effects and counts dropped events.
A custom adapter is trusted application code and must return promptly, respect
the input-drain bound and avoid reentering the server's state lock. The server
cannot preempt an arbitrary caller callback.

## Transport-style INI files

`config::TransportConfigStore::new(primary, backup)` uses only the explicitly
selected paths. `load_or_initialize(&defaults)` reads a valid primary, otherwise
recovers a valid backup to primary, otherwise persists caller-provided defaults.
Malformed and over-limit files can fall back; permission and other I/O errors
are returned instead of silently replacing unreadable data.

`save(&document)` preserves a prior valid primary as backup before replacing the
primary. Each replacement uses a same-directory exclusive temporary file,
`sync_all` and rename. The primary/backup pair is **not** one filesystem
transaction. Existing parent aliases are canonicalized, parent traversal/final
symlink destinations are rejected, and equal paths or existing Unix inode
aliases are rejected before each operation. These checks assume the caller's
directories are not concurrently redirected by untrusted filesystem writers.
New files request mode 0600 on Unix. Unknown sections/keys/values survive;
comments and input ordering are not retained. Duplicate sections/keys and
unrepresentable whitespace/control values are rejected. Files are limited to
1 MiB.

Strict parsing, explicit caller defaults, backup-generation policy and atomic
replacement are local design choices.

## Verification

`cargo test -p c4-system --locked` covers literal wire vectors, every split
boundary, multiple frames, size/control rejection, state transitions, effect
ordering/failures, recording bounds, INI recovery and preservation, destination
aliases and writer-lock deadlines. Native code and hardware are not executed by these tests.

Database initialization and XML/C4P project import are handled by `c4-project`.
The INI default-file initialization above is a separate configuration operation.

## Discovery and real MIB I/O adapters

`discovery::DiscoveryPacket` parses and serializes the selected SDDP 1.0 and
SSDP HTTP/1.1 datagram forms: searches, successful responses, alive/offline
notifications and SDDP identify notifications. Headers retain their raw values,
including quoted SDDP strings; text-header helpers quote/unquote them. Unknown
headers survive. Case-insensitive duplicate names, folded headers, bodies,
control characters and malformed statements fail explicitly. Datagram size is
capped at 8 KiB, with at most 64 headers and 2 KiB per header. Strict UTF-8,
CRLF, duplicate rejection and these resource bounds are local policies.

`native_ssdp_notification(search_type, usn, kind, identify)` produces the c4server
notification format, including `ST`, an empty `Ext` header, a spaced max-age
assignment and case-sensitive `X-SDDPIDENTIFY` values. The alive template ends
after one CRLF; the byebye template has an extra empty line. The generic
serializer emits an empty final line for both protocols. The caller supplies
both identity strings; device-type and hostname identity derivation is not implemented.

`DiscoveryCache` maintains bounded entries keyed by protocol, stable device
identity and advertised type. It refreshes addresses while retaining hidden
state, handles zero max-age/offline removal, and expires entries on a caller
supplied monotonic millisecond clock. Clock reversal and overflow fail. Ages
are capped by caller policy. The actual UDP source is stored separately from
the untrusted `From` and `Location` headers. Advertisements are not authenticated
and cannot authorize project changes or prove a device is reachable.

`DiscoveryEndpoint::bind` binds only its explicit address, installs a bounded
read/write timeout and a multicast TTL of one. It creates no background thread,
joins no multicast group and sends nothing until called. Multicast group and
interface membership are separate explicit methods; default SSDP/SDDP group
constants are available. `DiscoveryClient::search` sends one explicit query to
the chosen destination, and `poll` receives at most one packet and updates the
cache. Idle polls expire entries. A unicast bind address is required for the
SDDP search Host header. No Location URL is fetched automatically.

The Director CLI exposes active search with mandatory bind/destination flags.
This command queries only a loopback simulator and stops after 500 milliseconds:

```sh
target/debug/director discover --protocol sddp --bind 127.0.0.1:0 \
  --destination 127.0.0.1:1902 --target '*' --duration-ms 500
```

Use `--protocol ssdp --target ssdp:all` for the SSDP form. Output reports actual
bound/source addresses, raw advertisement headers, retained device records,
malformed-packet/capacity counts and whether the receive-packet limit stopped
collection. It sends one search, caps collection at 60 seconds and 65,536
packets, and retains at most 4,096 devices. No multicast address is selected
unless explicitly supplied as `--destination`. A final socket read can add up
to 100 milliseconds to the chosen collection duration.

```rust,no_run
use c4_system::discovery::{DiscoveryCache, DiscoveryClient,
    DiscoveryEndpoint, DiscoveryProtocol};
use std::time::{Duration, Instant};

let endpoint = DiscoveryEndpoint::bind("127.0.0.1:0".parse()?,
    Duration::from_millis(100))?;
let cache = DiscoveryCache::new(256, Duration::from_secs(3600))?;
let mut client = DiscoveryClient::new(endpoint, cache);
// This example targets a local simulator; live multicast is an explicit choice.
client.search(DiscoveryProtocol::Sddp, "*", "127.0.0.1:1902".parse()?)?;
let clock = Instant::now();
let _update = client.poll(clock.elapsed().as_millis().try_into()?)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`SddpResponder` accepts explicit device identity and optional model, manufacturer,
driver and proxy strings. It replies to `*` and exact Type searches using the
datagram source rather than trusting the search's Host header. `announce`,
`identify` and `offline` send one notification to the explicit destination;
the caller schedules repeat announcements and shutdown. Reserved fields cannot
be overwritten by attribute headers. Wildcard/prefix type grammar, IPv6 group
membership, multiple-interface supervision, driver installation, persisted
discovery hiding and Director's GetSDDPDevices/GetSSDPDevices serializers remain
unimplemented.

The SDDP packet forms are supported by [Swidget's device API examples](https://docs.swidget.com/)
and [CoolAutomation's identify/alive/offline documentation](https://support.coolautomation.com/hc/en-us/articles/7068465434397-CoolMaster-PRM-Programmers-Reference-Manual).
The public [sddp-discovery-protocol observations](https://pypi.org/project/sddp-discovery-protocol/)
corroborate multicast port 1902, searches and successful replies; that source
explicitly describes an inferred protocol, not a normative Control4 standard.
Control4's [network services listing](https://docs.control4.com/help/c4/user/userguide/content/topics/network_interfaces_and_services.htm)
independently identifies UDP 1902 for SDDP and UDP 1900 for button identification.
These sources were checked on December 9, 2026. Synthetic tests use independent
example identities and contact loopback addresses only.

`adapters::IoSystemAdapter` connects the existing MIB service to an explicit
discovery endpoint/identify packet, a trap sink, a `ButtonInput` and a separate
daemon-identification callback. It attempts that callback even if its UDP send
fails, following the native effect ordering; both failures are
retained if necessary. Callbacks must return promptly. The crate never runs
the native `killall -USR1 sddpd` command. A supervisor can implement daemon
notification through the explicit callback.

On Unix, `UnixButtonInput` drains a caller-supplied stream in nonblocking mode,
stops at the requested byte limit, and forwards logical state changes through
the caller's callback. This is functional input I/O; raw GPIO, Zigbee, Z-Wave,
serial, relay, IR, device pairing and board event parsing still require their
own device-specific adapters. No claim of physical hardware validation is made.

The discovery and I/O adapter integration tests exercise active search/reply,
announcements, identify/offline, cache expiration and hiding, packet limits,
source-address handling, real MIB-to-UDP delivery, callback error propagation
and bounded nonblocking input drains. They need local socket permission.
