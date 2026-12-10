# Explicit service programming

Director can now execute deliberately configured OpenControl programs against an
explicit working project and its loaded Lua drivers. This configuration does
not decode the controller's native `code_items`, infer event bindings or claim
native programming timing/order equivalence. The lower-level typed execution
and checkpoint APIs remain documented in [EXECUTION.md](EXECUTION.md).

## Configure and run

Build the workers, create a deliberate working database copy and select an
explicit program file:

```sh
bash tools/build_workers.sh
target/debug/director serve --working-project local/run/project.db \
  --driver-config examples/drivers.json --program-config examples/programs.json
```

The [example program](../../examples/programs.json) watches exact variable key
`100001/200` for value `go`, waits 250 virtual milliseconds and dispatches the
real `SetStatus` callback to configured Lua device 100. The working project must
contain that variable. The example checkpoint parent `local/run` must exist.
No program executes from merely inspecting or loading a project database.

A service JSON configuration can select the same file with `program_config`;
`working_project` is required. Relative service paths resolve against the
service file. Relative checkpoint paths resolve against the program file.
`director check-config SERVICE.json` parses and validates every program and
trigger reference without creating a checkpoint, opening listeners or running
driver callbacks.

## Configuration format

```json
{
  "schema_version": 1,
  "checkpoint": "program.sqlite",
  "startup": [1],
  "on_variable_changed": [
    {"device_id": 100001, "variable_id": 200, "equals": "go", "program_id": 2}
  ],
  "programs": [
    {"id": 1, "steps": [
      {"op": "assign", "device_id": 100001, "variable_id": 201,
       "value": {"op": "constant", "value": {"type": "text", "value": "Ready"}}}
    ]},
    {"id": 2, "steps": [
      {"op": "delay", "milliseconds": 250},
      {"op": "command", "device_id": 100, "name": "SetStatus",
       "parameters": {"VALUE": {"type": "text", "value": "Active"}}}
    ]}
  ]
}
```

Program IDs are unique nonzero unsigned integers. Startup lists and all call/
trigger references are validated before a checkpoint opens. Trigger keys are
exact device/variable pairs; zero does not mean wildcard. Omitting `equals`
matches every committed value change for that key. Matching entries are
independent triggers. Duplicate identical entries and duplicate startup IDs
are rejected.

These triggers consume committed project-store receipts, including program
assignments and driver-local writes/deletions projected through the service's
driver feedback bridge. Changed receipts admit matching triggers once per
entry; publication does not replay Lua owner or watched-variable callbacks.
Runtime declarations without an existing project identity remain runtime-only.

Steps use the `op` tag: `command`, `assign`, `branch`, `delay`, `wait`, `call`
and `disabled`. Branches contain `condition`, `when_true` and `when_false`.
Waits contain `condition`, positive `poll_milliseconds`, and optional
`timeout_milliseconds`. Calls contain `program_id`. Disabled blocks retain
their `steps`, which still undergo full admission validation.

Expressions use the same `op` tag: `constant`, `variable`, `equal`, `less_than`,
`not`, `all` and `any`. Constant values use `type` plus `value`; supported value
types are `text`, `integer`, `boolean` and `bytes`. Variables read exact lexical
database text. Project assignments accept text constants or variable reads;
driver command parameters require text. No native numeric/Boolean coercion is
invented. Conditions must evaluate to actual booleans; equality is strict by
type, and all/any short circuit left to right.

## Named timers

An optional `timers` array defines named timers independently of any program
invocation. The [timer example](../../examples/timer-programs.json) starts a
five-second countdown at startup and dispatches a configured driver command
when it expires:

```json
"timers": [
  {
    "id": 1,
    "name": "Status countdown",
    "milliseconds": 5000,
    "repeating": false,
    "on_expired": [2]
  }
]
```

IDs are nonzero and unique within the timer namespace; program IDs have a
separate namespace. Durations are positive milliseconds. Names contain
1–1024 UTF-8 bytes. `repeating` defaults to false. Each optional event list
(`on_started`, `on_stopped`, `on_expired`, `on_reset`, `on_paused`, `on_resumed`)
contains program IDs, without duplicates. All definitions and references,
including those in disabled blocks, are validated before execution.

Timer steps use `{"op":"start_timer","timer_id":1}` and the analogous
`stop_timer`, `restart_timer`, `reset_timer`, `pause_timer`, `resume_timer`.
Timers use these transitions:

| Operation | Result | Queued events |
| --- | --- | --- |
| Start stopped/expired | Start full configured duration; clear expired | started |
| Start running | Replace deadline with full duration | reset |
| Start paused | Discard remainder, start full duration | reset, started |
| Stop running/paused | Cancel deadline and discard remainder | stopped |
| Restart running/paused | Stop and start full duration | stopped, reset, started |
| Restart stopped/expired | Start full duration | started |
| Reset running | Replace deadline with full duration | reset |
| Reset paused | Restore full remaining duration; stay paused | reset |
| Pause running | Cancel deadline, retain remaining milliseconds | paused |
| Resume paused | Start the remaining duration | resumed |
| One-shot expiration | Stop and mark expired | expired |
| Repeating expiration | Start another full interval | expired, reset |

Other state/action combinations do nothing. Pausing an already-due timer keeps
zero remaining milliseconds, so it cannot be resumed. The Rust service clamps
remaining time at zero; native signed overflow/negative boundary behavior is
not emulated.

Conditions use `timer_running`, `timer_stopped`, `timer_paused` or
`timer_expired`, each with `timer_id`. Stopped means not running, including
paused and expired timers. For example, a wait can use:

```json
{"op":"wait","condition":{"op":"timer_expired","timer_id":1},
 "poll_milliseconds":100,"timeout_milliseconds":10000}
```

Timer transitions wake pending waits. Event programs are queued in event/list
order and share the existing cooperative scheduler; they do not recursively
execute inside a timer operation. An event program may
stop, reset or restart its own timer. Canceling a timer prevents future
expiration admissions; event tasks already admitted remain ordinary tasks.

Each active timer consumes one scheduler task slot. Event programs and the
calling program's continuation also count toward the service limit of 256
active tasks. Capacity or deadline failures leave a control operation's prior
timer state intact. If expiration cannot admit its event programs, that turn
fails and leaves the timer stopped; it does not silently discard events while
continuing to repeat. Definitions are limited to 1024 timers, with configuration
and event-list limits applying independently.

The service coalesces overdue work at its current monotonic instant. A late
repeat expires once and starts a fresh interval, rather than replaying every
missed tick. Poll cadence and other queued programs may delay delivery. The
library's explicit virtual clock can instead simulate each interval in order.

Named timer state, expiration tasks and event-program admissions share the
program checkpoint. Running, paused and expired state survives restart, with
downtime frozen. Timer definitions and event lists are part of the checkpoint
identity; changing them requires a new checkpoint. Libraries without named
timers retain their existing checkpoint format and identity. An interrupted
expiration is quarantined on recovery, canceling that timer without replaying
an uncertain event. These recovery policies are explicit OpenControl behavior;
native Timer Agent restart restoration has not been proven.

This configuration does not import native Timer Agent XML or automatically
execute native `code_items`. Native UI commands/events and Composer timer
editing remain separate compatibility work. Lua driver `C4:SetTimer` callbacks
are documented in [c4-drivers](../c4-drivers/README.md); those runtime-local
timers are separate from these checkpointed named timers.

## Host effects, feedback and resource policy

Program writes use actual `ControllerStore` transactions. Each committed receipt
passes through the same broker publication and owning-driver callback path as
ordinary project commands. Publication/callback failures are diagnostic and
preserve the commit. Changed-value triggers are queued after notification.
Program-generated changes queue follow-up tasks after the current scheduler
turn, before its post-turn checkpoint. The continuation and new tasks are
committed together; feedback never recursively executes programs on the callback
stack. Delay continuations retain their deadlines when waits are woken.

Commands dispatch actual loaded-driver callbacks and inspect their real result.
A missing instance or failed callback fails that task and preserves earlier
commits/effects. This is separate from the native `SendToDevice` wire
acknowledgement, which does not establish callback success or physical delivery.

The service runs one scheduler turn per approximately 50 ms poll. A turn has
at most one effecting operation; expressions may read variables within their
separate bounds. A library has at most 256 programs, 16,384 AST nodes, depth32,
256 active tasks, 1 MiB of configuration/payload and 16,384 turns per task.
One turn admits at most 64 variable reads. No new host operation is admitted
after its five-second admission window; already running SQLite/driver operations
retain their separate existing timeout/deadline. This window is not a claim
that every blocking host operation completes in five seconds.

Monotonic elapsed time drives the scheduler, beginning with its first service
poll or committed trigger rather than driver initialization. Overdue ready work moves to the current
poll instant in its prior due/turn order, while future deadlines stay intact.
A delay therefore starts at its real execution instant instead of an old due
time. Trigger receipts use the current monotonic instant. This is an explicit
local queue/clock policy, not native scheduling equivalence. A
self-triggering program remains subject to per-poll/task/active-task limits;
it is not expanded recursively. At most 256 feedback events/4 MiB are retained
per turn, and capacity failures reject a prospective write before mutation.

Checkpoint/admission/clock failures stop service programming and log a summary.
The command service, drivers and already committed project state remain active.
Task-level command, expression, timeout or host failures stop their task while
independent tasks continue. Public failure logs retain task/program identities,
without including program values or driver-provided error text.

Observed Lua writes to existing project variables now join the same feedback
path, including writes made before a callback throws. They commit before client
publication; child triggers join the source turn's post-turn checkpoint without
echoing a callback to Lua. Unlike prospective direct assignments, these effects
have already occurred when the program feedback limit is checked. Overflow
preserves commits/client events and stops programming, leaving a durable
in-flight turn for restart quarantine. A failure of the driver project-storage
bridge stops the service, because its worker state may have diverged.

## Restart semantics

Without `checkpoint`, the runtime is volatile and startup programs run at every
service start. With an explicit checkpoint, startup programs run only when
initializing that checkpoint. Restarts restore pending work; completed startup
or command tasks are not automatically replayed. Existing checkpoints must be
private regular files. Corruption, incompatible definitions or an invalid
foreign database fail startup without resetting or replacing the file.

Each effecting scheduler turn records an in-flight marker before host work and
its continuation afterward. Recovery quarantines an interrupted task because
its last external effect may have happened. There is no exactly-once guarantee
across project/checkpoint files or device I/O. Project commits and trigger
admission are not one cross-file transaction; an intervening crash can lose an
event trigger. The saved logical clock freezes during process downtime.

Checkpoint identity covers program definitions, named timer definitions/event lists and execution limits. Changing
the program AST requires a deliberately selected new checkpoint or an explicit
offline recovery decision. Trigger mappings can change while definitions stay
the same; completed startup programs are still not re-run on that checkpoint.

## Verification

```sh
cargo test -p director --locked program_
cargo test -p c4-project --locked --test execution --test execution_timers --test execution_checkpoint
python3 tools/conformance_programming.py --binary target/debug/director
python3 tools/conformance_timers.py --binary target/debug/director
```

The reusable conformance script exercises real private Unix/TCP services,
synthetic SQLite state and a supervised Lua worker. It checks validation without
execution, startup writes, variable-trigger admission, actual delayed callback
delivery, JSON event publication after commit, graceful restart with a pending
checkpoint, retained remaining delay, and no completed-command/startup replay.
No household devices, controller databases or cloud services are contacted.

The timer service check additionally crosses a shutdown longer than the named
timer duration, confirms frozen-clock recovery, executes its expiration program,
and verifies actual Lua userdata callback delivery and cancellation.
