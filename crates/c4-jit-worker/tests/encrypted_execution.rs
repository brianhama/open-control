const WORKER_BINARY: &str = env!("CARGO_BIN_EXE_c4-driver-worker-jit");
const JIT_ATTRIBUTE: &str = "jit=\"1\"";
const VM_ASSERTION: &str = "assert(_VERSION=='Lua 5.1' and type(jit)=='table' and jit.version:find('LuaJIT 2.1',1,true)==1)";

#[path = "../../c4-drivers/tests/support/encrypted_execution.rs"]
mod encrypted_execution;
