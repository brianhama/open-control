const WORKER_BINARY: &str = env!("CARGO_BIN_EXE_c4-driver-worker");
const JIT_ATTRIBUTE: &str = "";
const VM_ASSERTION: &str = "assert(_VERSION=='Lua 5.1' and jit==nil)";

#[path = "support/encrypted_execution.rs"]
mod encrypted_execution;
