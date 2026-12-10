# Variable listener callbacks

The supervised `DriverRouter` now implements `RegisterVariableListener`,
`UnregisterVariableListener` and `UnregisterAllVariableListeners`, with real
`OnWatchedVariableChanged(deviceId, variableId, value)` callbacks between Lua
workers. Identifiers are numbers and the value is a string. The owning Lua VM
and its callback stack stay in its original worker process.

The following contracts are implemented:

- First registration of an existing variable returns one Boolean `true` and
  invokes a foreign watcher's callback before registration returns. Duplicate
  or missing-variable registration returns one Boolean `false` without a call.
- Unregistration returns one Boolean indicating whether a registration existed.
  Removing all listeners returns zero values.
- A changed `C4:SetVariable` invokes foreign watchers synchronously before that
  setter returns. Equal-value writes do not notify. Self-watches are stored but
  neither registration nor self-writes invoke the watched callback.
- Lua watcher exceptions are consumed, preserving the registration and owner
  write; prior callback effects remain observable. A later notification can run.
- A watcher can unregister itself, call back into the active owner, or delete
  the variable during notification. Deletion removes the value snapshot but
  retains listener registrations, so later unregistration still returns true.

The router records declared driver-variable effects as known values. Applications
can seed other known values through `seed_variable` before loading drivers.
Director seeds existing project variables before driver initialization and sends
committed external mutations through `stage_variable_change` and
`flush_variable_listeners`. Agent variables therefore do not need an owning Lua
worker. Neither seeding nor listener delivery inserts project database rows.
The service now separately commits observed driver writes/deletions for existing
project identities and publishes their client/program feedback. That bridge
does not repeat worker callbacks.

Standalone `DriverRuntime` / `SupervisedDriver` instances without a router fail
explicitly when registering listeners. They do not fabricate a registration
whose foreign callbacks cannot be delivered.

## Bounds and local policies

Each root operation shares one absolute deadline across owner, watcher and
reentrant callbacks. Nested callbacks do not refresh the active VM's instruction
budget. Timeout/protocol loss reaps the suspended chain; already observed effects
remain in ordered receipts. Lua errors remain ordinary callback results rather
than protocol failures.

The snapshot accepts at most 65,536 variables and the router's observation-byte
limit in aggregate values. It limits individual values to the worker frame bound.
There are at most 4,096 registrations per watcher and 65,536 across the router.
Pending delivery count and bytes use the router dispatch and observation limits.
Fanout admission is checked before appending any callbacks. Stopping a driver
removes its registrations and pending deliveries; deleting a variable retains
registrations.

Positive identifier checks, capacity errors, deterministic recipient ordering,
the external-publication five-second deadline and pending-queue policies are
explicit Rust policies. Multiple-watcher native tie order, malformed/coerced
arguments, listener persistence across service restarts, native agent details
and the complete system/device event interface remain unverified or pending.

## Validation

```sh
cargo test -p c4-drivers --locked --test variable_listeners
cargo test --manifest-path crates/c4-jit-worker/Cargo.toml --locked \
  --target-dir target/jit real_jit_workers_deliver_synchronous
python3 tools/conformance_listeners.py --binary target/debug/director
```

Tests replay the exact native marker sequence (using the known synthetic
variable IDs in place of the separate device-query API), cross-worker reentrant
deletion and unregistration, callback errors, agent seeding, same-value/self
suppression, cleanup, bounded snapshots and hard deadline reaping. A real LuaJIT
worker test verifies synchronous delivery with an active owner reentry.
