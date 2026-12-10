# TCP client objects

`C4:CreateTCPClient()` now returns a real socket-owning Lua object when an
explicit `RuntimeConfig.network` capability has been supplied. This implements
a bounded subset of the [published pre-4.0 TCPClient interface](https://snap-one.github.io/docs-driverworks-api/#createtcpclient).
It does not claim native error text, timing, complete resolver behavior or all
socket options.

## Operations

`Connect(host, service)` accepts a numeric IP and numeric port, or the documented
loopback aliases `!local` / `!loopback`. The destination must appear in
`network.allowed_endpoints`. A rejected request returns nil and schedules
`OnError`; networking disabled by the host raises an explicit error. An accepted
request returns the same object. Connection establishment happens during host
network polling, with at most one connection attempt per TCP-client poll and
the configured connection timeout. A second request while connected or while
an attempt is pending returns nil.

`Write(data)` queues exact binary bytes and returns the object. Partial writes
remain queued. `OnWrite(client)` runs after queued data is sent. The queue is
limited by `max_pending_bytes` and 1,024 pending writes per object.

The byte-based read methods return the object when accepted:

- `ReadUpTo(max)` completes once any data is available, up to the requested cap.
- `ReadAtLeast(min)` completes once the minimum has arrived and delivers the
  available buffered data.
- `ReadUntil(delimiter)` includes the complete delimiter in its result.
- `ReadUntilOneOf(bytes)` and `ReadUntilOneNotOf(bytes)` include the matched byte.

One read request may be active at a time. Incoming buffers and delivered values
are capped at the smaller of `max_callback_bytes` and `max_pending_bytes`.
Delimiters/byte sets additionally have a 4,096-byte cap. Reads preserve binary
bytes, keep unconsumed buffered data for a later read, and deliver a partial
pending read before reporting graceful EOF. `OnRead(client, data)` can submit
the next read. An idle empty-buffer connection detects a remote EOF without
requiring a read request. Unread kernel data is subject to normal backpressure;
the host does not consume unlimited data to discover a subsequent EOF.

`Close()` discards pending reads/writes and closes the socket. Canceling a
pending connection schedules an error. `Close(true)` first flushes already
queued writes, with a deadline equal to the configured connection timeout, and
suppresses their `OnWrite` callback. New reads/writes are refused during that
flush. The `Close` operation has no return value.

`GetLocalAddress()` / `GetRemoteAddress()` return actual `{ ip, port }` tables
for an established connection, or nil while no socket exists. `Option` supports
the real `nodelay` Boolean setting before or after connecting; other socket
options return nil and schedule an explicit error.

## Callbacks and lifetime

`OnConnect`, `OnDisconnect`, `OnRead`, `OnWrite`, `OnError` and `OnResolve`
register functions and return the object. Callbacks execute after internal
borrows have been released, so they may read, send, close, reconnect, or update
their callbacks. Errors include the operation name as a fourth argument:
`OnError(client, code, message, operation)`. A callback exception propagates to
the host while later queued events remain available on a subsequent poll.
Resolver callback exceptions cancel the pending attempt rather than leaving
an unreachable connection phase.

`OnResolve(client, endpoints, choose)` currently presents one provisioned
numeric endpoint. Immediate `choose(index)` or a returned index selects it;
zero cancels. An immediate choice takes precedence over a returned value. A
saved chooser invoked after this phase errors explicitly. DNS, named services,
deferred resolver choice and function-based `ReadUntil` remain unsupported.

Lua owns idle objects through weak host references. An asynchronous operation
leases its object until completion callbacks are delivered, so an unreferenced
pending client is not collected prematurely. When its operations finish, an
otherwise unreferenced object can be garbage-collected, closing its socket.
Runtime destruction explicitly shuts down all remaining sockets and discards
their callbacks. Callback functions live in the userdata's Lua user-value table
so Lua can collect ordinary callback/object cycles.

The host limits TCP client object count with `max_connections`. Callback work
uses `max_callbacks_per_poll`, including events with no handler, while the poll
return value counts only handlers actually invoked. These limits apply to this
object interface separately from the legacy binding/server interfaces.

## Verification

```sh
cargo test -p c4-drivers --locked --test tcp_client
cargo test -p c4-drivers --locked --lib tcp_client::tests
cargo clippy -p c4-drivers --all-targets --locked -- -D warnings
```

Six integration tests use actual temporary loopback peers. A separate host-Lua
test verifies operation leasing and garbage-collection cleanup; driver Lua
does not gain access to the removed `collectgarbage` global. Tests do not
contact household devices or external services.
