# Explicit DriverWorks server sockets

The host implements the legacy TCP server interface through
`CreateServer`, `DestroyServer`, `ServerSend` and `ServerCloseClient`. The
[official API reference](https://snap-one.github.io/docs-driverworks-api/#createserver)
documents these interfaces before OS 4.0, including ephemeral ports, literal
byte delimiters and the identifier argument added in 3.3.1. This implementation
has synthetic socket verification; timing, errors and complete
server equivalence have not been established.

The application must provision listeners explicitly:

```json
{
  "network": {
    "allowed_listeners": ["127.0.0.1:0"],
    "max_servers": 8,
    "max_server_clients": 32
  }
}
```

This authorizes ephemeral TCP listeners only on loopback. A fixed address/port
entry authorizes that fixed port. Lua requests a port, so multiple configured
addresses for one requested port are rejected as ambiguous. Network access and
listening are disabled without explicit configuration. Permission to connect to
an outbound endpoint does not grant permission to listen.

```lua
function OnDriverLateInit()
  local ok, reason = C4:CreateServer(0, "\r\n", false, "example")
  assert(ok, reason)
end

function OnServerStatusChanged(port, status, identifier)
  -- An ephemeral listener reports its actual port here.
end

function OnServerConnectionStatusChanged(handle, localPort, status, address, identifier)
end

function OnServerDataIn(handle, data, address, peerPort, identifier)
  C4:ServerSend(handle, data)
end
```

TCP receive callbacks preserve binary bytes, include the configured delimiter,
and distinguish the remote peer port from the local listening port. Empty
delimiters deliver bounded chunks as read. `CreateServer` returns true on
successful bind or false plus an error string. Destroying a selected server, or
all servers with no argument, closes its clients and queues terminal status
callbacks. Runtime shutdown releases all sockets and queued data.

The default total accepted-client limit is 32 across eight listeners. Each
client's outgoing queue uses `max_pending_bytes` and a 1,024-chunk cap. A
delimiter-framed input cannot exceed `max_callback_bytes`; exceeding that limit
closes that connection without delivering a truncated successful frame.
`max_callbacks_per_poll` bounds callback batches, and each connection gets at
most 16 write attempts per poll. Listener/client iteration rotates to avoid a
fixed low-ID preference. These are local resource policies.

Callbacks run without holding socket-store borrows, so they can send, close,
create or destroy servers. Callback failures preserve the remaining collected
events for a later poll. Queue admission reserves room for those outstanding
events. The host records observable socket completion rather than assuming a
successful send proves a remote device acted on it.

Required remaining work includes native callback/error parity, delimiter idle
timeouts, UDP server reply/address behavior for the 3.3 profile,
`CreateTLSServer`, static manifest network definitions, full `NetPortOptions`,
automatic reconnect and multihomed supervision. UDP server requests currently
return an explicit unsupported result; the modern address-bearing UDP send
signature is not inferred for the legacy interface.

Tests use private loopback peers and verify delimiter fragmentation/coalescing,
binary payloads/identifiers, local versus remote port values, actual echoes,
capacity limits, queued-write rejection, oversized frames, callback recovery,
reentrant client closure, destroy/shutdown and listener permission failures.

## TCP client objects

`C4:CreateTCPClient()` exposes a separate bounded object interface. It reuses
the explicit `allowed_endpoints` capability. Numeric addresses and ports plus
the documented loopback aliases are supported; DNS and named services remain
unavailable. A client can register connect/disconnect/error/read/write/resolve
callbacks, connect, inspect local/remote endpoint tables, queue binary writes,
request byte-count or literal/set-delimited reads and close with optional flush.

Only one read can be pending per object. Incoming data is bounded by the smaller
of `max_callback_bytes` and `max_pending_bytes`; outgoing buffers have the
configured byte cap and a 1,024-chunk cap. Each poll has bounded callback work,
at most one connection attempt, and 16 writes per client. Polling rotates among
objects. Async operations retain their Lua object through completion; otherwise
Lua garbage collection owns the lifetime. Runtime shutdown closes all objects.

Resolver selection supports immediate return values or a synchronous `choose`
call. A saved selector invoked after that phase fails explicitly; deferred
selection is not silently accepted. Custom function read matchers, DNS, named
services, additional socket options, native error/timing parity and lifecycle
enforcement remain separate work. `nodelay` is the implemented socket option.
The [TCP client API reference](https://snap-one.github.io/docs-driverworks-api/#createtcpclient)
provides the documented interface; limits and numeric-only addressing are local
policies.
