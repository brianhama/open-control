//! Keep LuaJIT's numeric-literal support without publishing its native FFI API.

use mlua::{ChunkMode, Lua, Table, Value};

pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    // LuaJIT's lexer calls ctype_loadffi when it first encounters an integer
    // suffix (LL/ULL) or imaginary literal. That calls luaopen_ffi directly and
    // publishes the real module in registry._LOADED, bypassing both mlua's
    // StdLib::FFI exclusion and the package source loader. Initialize the C type
    // state with trusted text before compiling any driver input, then remove
    // the published API. Later literal compilation sees the existing C type
    // state and cannot publish the module again. Keep this before package
    // loaders, the main chunk, console commands, and all other driver sources.
    lua.load("return 0LL")
        .set_name("=OpenControl LuaJIT numeric initialization")
        .set_mode(ChunkMode::Text)
        .into_function()?;

    let globals = lua.globals();
    let package: Table = globals.get("package")?;
    let loaded: Table = package.get("loaded")?;
    let preload: Table = package.get("preload")?;
    globals.raw_set("ffi", Value::Nil)?;
    for name in ["ffi", "jit.util", "jit.profile"] {
        loaded.raw_set(name, Value::Nil)?;
        preload.raw_set(name, Value::Nil)?;
    }
    // luaopen_jit preregisters native utility/profiler loaders. They otherwise
    // survive replacement of the filesystem/C-module loaders. Avoid exposing
    // native introspection or profiling through either module or field access.
    let jit: Table = globals.get("jit")?;
    jit.raw_set("util", Value::Nil)?;
    jit.raw_set("profile", Value::Nil)?;
    Ok(())
}
