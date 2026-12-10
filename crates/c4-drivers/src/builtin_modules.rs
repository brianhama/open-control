use std::{
    fs::{self, File},
    io::Read,
    path::PathBuf,
};
use zeroize::Zeroizing;

pub(crate) struct BuiltinLibraries {
    roots: Vec<PathBuf>,
    max_bytes: usize,
}
impl BuiltinLibraries {
    pub fn new(roots: &[PathBuf], max_bytes: usize) -> mlua::Result<Self> {
        if roots.len() > 16 {
            return Err(mlua::Error::RuntimeError(
                "builtin Lua library directory limit exceeded".into(),
            ));
        }
        let roots = roots
            .iter()
            .map(|root| {
                let root = root.canonicalize().map_err(|_| {
                    mlua::Error::RuntimeError("invalid builtin Lua library directory".into())
                })?;
                if !root.is_dir() {
                    return Err(mlua::Error::RuntimeError(
                        "builtin Lua library path is not a directory".into(),
                    ));
                }
                Ok(root)
            })
            .collect::<mlua::Result<Vec<_>>>()?;
        Ok(Self { roots, max_bytes })
    }

    pub fn load(&self, candidate: &str) -> mlua::Result<Option<Zeroizing<Vec<u8>>>> {
        // The caller validates package-relative path syntax. External library
        // access is additionally restricted to ordinary .lua source files.
        if !candidate.ends_with(".lua") {
            return Ok(None);
        }
        let components: Vec<_> = candidate.split('/').collect();
        if components.len() > 32 {
            return Err(mlua::Error::RuntimeError(
                "builtin Lua module path depth exceeded".into(),
            ));
        }
        let mut remaining = 4096usize;
        for root in &self.roots {
            let mut path = root.clone();
            let mut missing = false;
            for component in &components {
                // Match the target's case-sensitive names even on a default
                // case-insensitive macOS filesystem. Directory work is bounded.
                let entries = match fs::read_dir(&path) {
                    Ok(entries) => entries,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        missing = true;
                        break;
                    }
                    Err(_) => {
                        return Err(mlua::Error::RuntimeError(
                            "builtin Lua module directory is unreadable".into(),
                        ));
                    }
                };
                let mut found = false;
                for entry in entries {
                    if remaining == 0 {
                        return Err(mlua::Error::RuntimeError(
                            "builtin Lua module directory entry limit exceeded".into(),
                        ));
                    }
                    remaining -= 1;
                    let entry = entry.map_err(|_| {
                        mlua::Error::RuntimeError("builtin Lua module directory read failed".into())
                    })?;
                    if entry.file_name() == std::ffi::OsStr::new(component) {
                        found = true;
                        break;
                    }
                }
                if !found {
                    missing = true;
                    break;
                }
                path.push(component);
                let canonical = path.canonicalize().map_err(|_| {
                    mlua::Error::RuntimeError("builtin Lua module path resolution failed".into())
                })?;
                if !canonical.starts_with(root) {
                    return Err(mlua::Error::RuntimeError(
                        "builtin Lua module escapes configured directory".into(),
                    ));
                }
                path = canonical;
            }
            if missing {
                continue;
            }
            let metadata = fs::metadata(&path).map_err(|_| {
                mlua::Error::RuntimeError("builtin Lua module metadata read failed".into())
            })?;
            if !metadata.is_file() {
                return Err(mlua::Error::RuntimeError(
                    "builtin Lua module is not an ordinary file".into(),
                ));
            }
            if metadata.len() > self.max_bytes as u64 {
                return Err(mlua::Error::RuntimeError(
                    "builtin Lua module byte limit exceeded".into(),
                ));
            }
            let file = File::open(path)
                .map_err(|_| mlua::Error::RuntimeError("builtin Lua module read failed".into()))?;
            let mut bytes = Zeroizing::new(Vec::new());
            file.take((self.max_bytes as u64).saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|_| mlua::Error::RuntimeError("builtin Lua module read failed".into()))?;
            if bytes.len() > self.max_bytes {
                return Err(mlua::Error::RuntimeError(
                    "builtin Lua module byte limit exceeded".into(),
                ));
            }
            return Ok(Some(bytes));
        }
        Ok(None)
    }
}
