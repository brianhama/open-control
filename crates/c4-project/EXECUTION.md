# Explicit programming execution

`c4_project::execution` runs caller-supplied typed programs using a virtual
monotonic clock and an explicit host adapter. It does not execute database
programming automatically. Existing native `code_items` remain available through
the preserving decoder and structural audit.

The library defines an explicit intermediate representation for deterministic
simulations and adapters. Automatic import of database control flow, expression
ranks, delay units and macro/restart behavior is not implemented.

Callers construct a `ProgramLibrary` from numbered `Block`s. A block retains an
ordered list of `Step`s. The available steps dispatch commands, assign variables,
branch on typed expressions, delay for an explicit number of milliseconds, wait
for a predicate, invoke another numbered program, or retain a disabled block.
Expressions support constants, variable reads, exact equality, integer
comparison and short-circuit Boolean operators. Boolean/integer/text/byte values
are distinct, and no string-to-number or native-type coercion occurs.

`ProgramLibrary::with_timers` additionally accepts named `TimerDefinition`s.
`Step::Timer` performs start, stop, restart, reset, pause or resume operations;
`Expression::TimerRunning`, `TimerPaused` and `TimerExpired` expose their state.
Use `scheduler.control_timer` for explicit external operations and `timer_status`
or `timer_statuses` for inspection. Each running timer owns a bounded scheduled
expiration task; its six event lists admit ordinary program tasks. Definitions,
state and event admissions participate in the same checkpoint. A caller using
`control_timer` directly must save after the mutation; timer steps use the
normal durable-turn machinery. See the [service timer contract](SERVICE_PROGRAMS.md#named-timers)
for transitions, limits, local queue policy and restart behavior.

Library admission validates all branches and disabled blocks, missing program
references, recursive call cycles, unsupported operations, depth, node and
payload limits before a host effect can occur. `Step::Unsupported` allows a
future native adapter to preserve an unresolved operation while refusing the
entire program before earlier commands execute. Acyclic macro expansion can
still be expensive, so runtime task fuel and stack limits also apply.

`ProgramLibrary::scheduler()` creates a scheduler at monotonic time zero.
`start(id)` creates an independent task without running it. `advance_to(ms, host)`
processes due work in chronological order. Tasks at the same deadline take turns
in insertion order, with one operation per turn. A bounded cooperative yield
retains queued work and reports the actual clock reached; the caller should
advance again to the same target before changing external simulated state.
Time cannot move backwards. No operating-system clock, background thread,
database, socket or physical device is opened by the scheduler.

Waits test a strict Boolean predicate immediately, then at the supplied nonzero
poll interval. A timeout clamps the next poll to its deadline. Predicate success
takes precedence over timeout at that exact instant. After committed external
feedback, `wake_waiters()` requeues wait predicates at the current virtual time;
it does not accelerate delayed continuations. `cancel(task)` removes all future
work for that task and returns a cancellation receipt. Task identities are never
reused during a scheduler's lifetime.

`ExecutionHost` owns variable reads/writes and actual command delivery. Host
operations are synchronous and must apply their own deadlines, authorization,
queue limits and hardware/protocol validation. A returned host error terminates
that task while other tasks continue. Previous commands and committed writes
remain in effect. Task outcomes report completion, cancellation or the specific
failure, the task/program identities, operation count and virtual time.

`WorkingProjectHost` provides an adapter for an explicitly opened
`ControllerStore`. Variable reads yield exact lexical text, and assignments
require `Value::Text`; unknown native type tags and all other variable metadata
remain preserved. Each assignment uses the existing transactional mutation API.
The supplied notification closure receives its change only after commit. A
notification failure terminates the task while preserving the database commit.
The caller supplies command dispatch and notification delivery rather than
having the library fabricate device success.

`execution::checkpoint::CheckpointStore` creates or opens an explicitly selected
SQLite file owned by this execution layer. It never repurposes a native project,
state or system database. Creation refuses an existing destination, and opening
rejects an unfamiliar application/schema profile. A save commits the entire
scheduler state in one SQLite transaction with full synchronization and a
compare-and-set revision, so a stale writer fails before dispatching host work.
Payloads are bounded to 64 MiB and carry a SHA-256 checksum. The immutable program
library and execution limits have a canonical SHA-256 identity; restore refuses
changed programs or limits rather than silently applying old continuations to
new code. Frame paths, counters, queue identities, waits and deadlines are
validated before a runnable scheduler is returned.

`CheckpointStore::advance_to` bridges execution with durable continuations. It
commits an in-flight marker before each operation turn, invokes the host, and
then commits the resulting scheduler state. A process interruption between those
commits leaves the turn uncertain. `restore` removes that task, commits its
quarantine and returns an `Interrupted` failure receipt; it does not retry a
possibly delivered device command. Other tasks retain their saved continuations.
No exactly-once guarantee is possible across arbitrary external effects. A
persistence failure during durable execution requires stopping use of the
in-memory scheduler and recovering from its store. Plain `save` is available for
explicit caller-selected safe boundaries and does not itself add write-ahead
protection to calls through the non-durable scheduler API.

Virtual time freezes at the saved value across restart. Process downtime does
not consume delays or timeouts; a caller may deliberately advance the restored
clock afterward. This prevents the module from guessing wall-clock, DST or
native restart semantics. The checkpoint tests verify nested branch/macro/wait
continuations, task identity retention, stale-writer exclusion, library drift,
corrupt/truncated/oversized metadata and uncertain host-delivery recovery.

This layer does not yet define native event-to-program mapping, import native
control-flow rows, schedule wall-clock/DST/calendar events, or implement native
timer/scene/agent APIs. Those require separate implementation and validation. The module's time,
ordering and error policies are local and should not be advertised as Director behavior.

Run the focused synthetic and SQLite integration cases with:

```sh
cargo test --locked -p c4-project --test execution
cargo test --locked -p c4-project --test execution_checkpoint
```

The tests cover branches and strict short circuit, macro continuation, shared
deadline fairness, feedback wakeups, exact wait deadlines, cancellation,
unsupported/cyclic admission, independent task failure, cooperative yielding,
resource bounds, deadline overflow, and post-commit notification failure against
an actual synthetic working database. They contact no household devices.
