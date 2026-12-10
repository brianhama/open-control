# LuaJIT driver worker

`c4-driver-worker-jit` executes packages whose `config/script` declares
`jit="1"`. It runs the shared `c4-drivers` host with real, vendored LuaJIT 2.1,
including the `jit` and `bit` libraries. Packages without that declaration
require the separate Lua 5.1 worker. VM selection happens before credential
loading or decryption.

This crate has its own Cargo workspace and lockfile because mlua's `lua51` and
`luajit` features are mutually exclusive. Build both workers from the repository
root:

```sh
bash tools/build_workers.sh
target/debug/director run-driver examples/jit-driver.c4i \
  --command SetStatus --param VALUE=completed
```

The build script places both workers next to `director`. The CLI and configured
server instances select the JIT worker from package metadata. An explicit CLI
`--worker` overrides the executable path; each executable still validates the
package's requested VM.

The worker uses the same bounded length-prefixed JSON protocol, host APIs,
callbacks, effects, encrypted-script support and module resolver as Lua 5.1.
Package modules precede explicitly configured built-in Lua library directories.
Standard `require` implements preload, cache, cycle, `module()` and
`package.seeall` semantics. FFI, native C modules, arbitrary filesystem loading,
`io`, `os` and `debug` are unavailable. Text-only loading also applies to
encrypted sources and `LUA_COMMANDS`.

LuaJIT's numeric literal parser can load FFI internally. Trusted initialization
creates its numeric ctype state and removes the published FFI module before
any driver source is compiled, so `1LL` and complex literals cannot expose
`package.loaded.ffi`. Native `jit.util` and `jit.profile` preloads are removed
as well. This is a deliberate isolation policy.

Use `SupervisedDriver` to own the process. LuaJIT execution through the
in-process `DriverRuntime::new` constructor is rejected: compiled traces can
bypass instruction hooks, and protected calls can catch Lua errors. The
supervisor's per-operation deadline stops and reaps the worker, including work
inside compiled traces, coroutines and native Lua library functions. Allocation,
instruction and effect limits remain additional bounds; the Lua allocation
limit is not a whole-process memory quota. Process isolation is not an operating
system filesystem sandbox.

VM availability is platform-dependent. The component audit reproduced
`Lua VM initialization: memory control is not available` in the Linux ARM64
Docker build, while the macOS ARM64 worker passed real LuaJIT execution and
cross-worker routing checks. The service classifies this as a pre-source VM
setup failure and can use its supervised Lua 5.1 fallback without repeating
source effects. Scripts that require `jit` still fail under that fallback.
Do not remove the memory-limit requirement to make such scripts load, or count
a fallback run as real LuaJIT verification. The integration runner's
`driver_feedback_jit` suite explicitly requires `jit`, so it reports this
platform limitation as a failure rather than silently substituting Lua 5.1.

Run the standalone checks from the repository root:

```sh
cargo fmt --manifest-path crates/c4-jit-worker/Cargo.toml -- --check
cargo clippy --manifest-path crates/c4-jit-worker/Cargo.toml \
  --all-targets --locked --target-dir target/jit -- -D warnings
cargo test --manifest-path crates/c4-jit-worker/Cargo.toml \
  --locked --target-dir target/jit
```

The generated-key encrypted execution suite is shared by both VM profiles.
The standalone runtime suite checks LuaJIT execution, modules, callbacks,
resource failures and process teardown. Complete DriverWorks API coverage,
architecture-specific behavior and physical-device compatibility remain unverified.
