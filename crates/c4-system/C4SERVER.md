# Rust c4server

`c4-system` provides a foreground `c4server` executable and the reusable
`c4server::C4ServerRuntime`. It uses the existing Rust MIB transport and service,
adds the c4server discovery profile and Linux input-event translation, and
supervises their lifecycle together.

## Build and run

```sh
cargo build -p c4-system --bin c4server --locked
target/debug/c4server --listen 127.0.0.1:15116
```

The default listener is loopback TCP port 15116. Select the deployment address
explicitly with `--listen`; port 0 selects an ephemeral port. The executable
prints a flushed JSON startup record with its bound TCP/discovery addresses,
then a JSON shutdown report. SIGINT and SIGTERM shut down and join workers.
`--run-for-ms 1000` provides a bounded run. `--nodaemon` is accepted; foreground
supervision is always used. `--version-string` controls the ping/version reply;
the default identifies this Rust implementation. `--max-clients` and
`--max-frame-bytes` control the bounded TCP host.

Examples of literal requests and replies:

```text
request:  0g002a c4.bs.ping\r\n
reply:    0r002a c4.bs.ping  "C4Server Version: OpenControl-0.1.0"\r\n
request:  0s002b c4.tp.setloc Office\r\n
trap:     0t002b c4.tp.setloc Office\r\n
reply:    0r002b c4.tp.setloc Office\r\n
request:  0g002c c4.unknown\r\n
reply:    0r002c c4.unknown error\r\n
```

Traps go to every active TCP client, including the requesting client.
`c4.tp.ident` broadcasts its trap and triggers discovery identification without
a direct reply. `c4.tp.suspend` and `c4.tp.resume` update the logical button
state; resume drains at most 1,024 queued button bytes. Location is echoed and
broadcast, without inventing persistent location storage.

## Discovery

Pass `--discovery-config /path/to/discovery.json`. This example is deliberately
isolated to loopback; an application can receive notifications on port 1901:

```json
{
  "interface": "127.0.0.1",
  "listen": "127.0.0.1:1900",
  "notification_destination": "127.0.0.1:1901",
  "search_type": "c4:rust-controller",
  "usn": "c4:rust-controller:Rust Test",
  "announce_interval_seconds": 300
}
```

For LAN discovery, select the controller's unicast interface address. Omitting
`listen` uses `0.0.0.0:1900`; omitting `notification_destination` uses
`239.255.255.250:1900`. Identity strings are explicit, since board-type and
hostname identity derivation depends on external KernelX behavior.

After all configured resources open successfully, the runtime sends an alive
notification, answers searches for `ssdp:all`, `c4:*`, and its exact type, sends
periodic announcements, and sends byebye on shutdown. Replies go to the actual
datagram source, never a `HOST` supplied in the message. Identification uses
`X-SDDPIDENTIFY: TRUE`; ordinary alive uses `false`. The native `Ext`,
`Cache-Control`, whitespace, and terminators are preserved. This is distinct
from Director's SSDP template.

Each poll handles at most 32 datagrams; replies are capped at 64 per second.
Packets are limited to 8 KiB. Malformed requests are ignored and counted by
the discovery polling API. Socket errors stop the runtime and cause cleanup.
An identify request with no configured discovery records an effect failure;
its TCP trap is still delivered.

## Button and rotary input

Pass `--input-config /path/to/input.json` to opt into device reads:

```json
{
  "buttons": "/dev/input/event0",
  "rotary": "/dev/input/event1",
  "abi": "linux64",
  "profile": {
    "reboot_mask": 0
  }
}
```

Either path can be omitted. Select the correct device paths for the target
board; they are never autodetected. Regular files containing saved input events
are also supported for offline fixtures. Paths are resolved against the
process working directory. Files are opened read-only and nonblocking. Each
poll reads at most 1,024 bytes per source. Truncated final records produce an
error. Config files must be regular JSON files of at most 64 KiB; unknown
fields are rejected.

`linux32` decodes the 16-byte little-endian `input_event` layout.
`linux64` decodes a 24-byte layout for contemporary 64-bit Linux hosts. The
default follows the host pointer width. Event timestamps do not control timers;
the runtime uses a monotonic clock.

The 16 native key codes map to one-based hexadecimal button indices. Press and
release produce `c4.bs.bc` traps with values 0 and 1. Held-button repeats use
value 2 at 200 ms intervals under the base-button condition. Rotary
relative axis-zero events of -1 and +1 produce `c4.bs.dial` data `0 0` and `0 1`.
The default profile uses key 63 for identification and a five-second reboot
hold, with suspend/power-off masks disabled. Profile masks use positions in
`buttons::NATIVE_KEY_CODES`, not Linux key-code numbers.

Reboot and power-off requests are **counted, not executed** by this host. The
shutdown `input_report` records actions, delivery failures, reboot/power-off
requests and the last delivery error. The pure `ButtonMachine` API returns
these actions for an application with its own power adapter. No shell commands
or system process signals are used for hardware effects.

## Compatibility limits

The implementation remains a compatibility subset:

- The MIB parser accepts bounded UTF-8 version-0 CRLF messages. Native CTL/MAC
  wrappers, permissive integer parsing and malformed-input behavior are omitted.
- Discovery requires well-formed M-SEARCH/ST headers and exact quoted MAN.
  Startup bursts,
  Linux route/link-change rejoining, and `sddpd` process notification are omitted.
- The application selects network interfaces, identity, input devices and
  button masks. KernelX board discovery, LED/backlight hardware, system power
  commands, daemonization and PID files are not reconstructed.
- Input packet sequence starts at zero in this runtime; native process-global
  sequence initialization is unresolved. 
- The selected-input host is supported on Unix. Physical controller hardware,
  multicast on an actual LAN, and Composer interoperability require deployment
  validation. This work does not establish drop-in equivalence to vendor c4server.

## Verification

```sh
cargo test -p c4-system --locked --offline
cargo clippy -p c4-system --all-targets --locked --offline -- -D warnings
```

Tests use independent wire literals, loopback TCP/UDP, temporary input fixtures
and deterministic clocks. They cover framing, MIB effects, discovery lifecycle,
source-address replies and resource bounds, button/rotary decoding, error paths,
and executable startup, deadline shutdown and SIGTERM handling. Tests do not access real devices.
