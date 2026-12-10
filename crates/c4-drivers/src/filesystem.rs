//! Explicit per-device filesystem capabilities. Unix directory descriptors and
//! no-follow opens keep driver paths beneath their sandbox, including when an
//! external process swaps an ancestor. The controller's other path aliases and
//! filesystem layout are not implicitly exposed.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DriverFilesystemConfig {
    pub root_directory: PathBuf,
    pub max_file_bytes: u64,
    pub max_io_bytes: usize,
    pub max_open_handles: usize,
}

impl Default for DriverFilesystemConfig {
    fn default() -> Self {
        Self {
            root_directory: PathBuf::new(),
            max_file_bytes: 8 << 20,
            max_io_bytes: 1 << 20,
            max_open_handles: 32,
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::DriverFilesystemConfig;
    use mlua::{Lua, Table, Value};
    use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        ffi::CString,
        fs::{File, OpenOptions},
        io::{Read, Seek, SeekFrom, Write},
        os::unix::fs::{MetadataExt, OpenOptionsExt},
        path::Path,
        rc::Rc,
    };

    struct Handle {
        file: File,
        name: String,
        eof: bool,
    }
    struct Store {
        root: File,
        current: Vec<String>,
        handles: BTreeMap<u32, Handle>,
        next: u32,
        config: DriverFilesystemConfig,
    }

    fn error(s: &str) -> mlua::Error {
        mlua::Error::RuntimeError(s.into())
    }
    fn components(path: &str) -> mlua::Result<Vec<String>> {
        if path.len() > 4096 || path.contains(['\0', '\\', ':']) || Path::new(path).is_absolute() {
            return Err(error("invalid sandbox-relative path"));
        }
        let values: Vec<_> = path
            .split('/')
            .filter(|v| !v.is_empty() && *v != ".")
            .map(str::to_owned)
            .collect();
        if values.len() > 32 || values.iter().any(|v| v == ".." || v.len() > 255) {
            return Err(error("invalid sandbox-relative path"));
        }
        Ok(values)
    }
    fn cstring(value: &str) -> mlua::Result<CString> {
        CString::new(value).map_err(mlua::Error::external)
    }
    fn open_dir(parent: &File, name: &str) -> mlua::Result<File> {
        fs::openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map(File::from)
        .map_err(mlua::Error::external)
    }
    fn mkdir(parent: &File, name: &str) -> mlua::Result<()> {
        if let Err(e) = fs::mkdirat(parent, name, Mode::from_raw_mode(0o700))
            && e != rustix::io::Errno::EXIST
        {
            return Err(mlua::Error::external(e));
        }
        Ok(())
    }
    fn open_root(config: &DriverFilesystemConfig) -> mlua::Result<File> {
        if config.root_directory.as_os_str().is_empty()
            || config.max_file_bytes == 0
            || config.max_file_bytes > (1 << 30)
            || config.max_io_bytes == 0
            || config.max_io_bytes > (4 << 20)
            || !(1..=256).contains(&config.max_open_handles)
        {
            return Err(error("invalid driver filesystem configuration"));
        }
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&config.root_directory)
            .map_err(mlua::Error::external)
    }

    /// Validate the same directory capabilities as installation without
    /// creating the per-device directory or opening any driver file.
    pub(super) fn validate(config: &DriverFilesystemConfig, device_id: u32) -> mlua::Result<()> {
        let root = open_root(config)?;
        match fs::openat(
            &root,
            device_id.to_string(),
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(_) | Err(rustix::io::Errno::NOENT) => Ok(()),
            Err(error) => Err(mlua::Error::external(error)),
        }
    }

    impl Store {
        fn new(config: &DriverFilesystemConfig, device_id: u32) -> mlua::Result<Self> {
            let root = open_root(config)?;
            mkdir(&root, &device_id.to_string())?;
            let root = open_dir(&root, &device_id.to_string())?;
            Ok(Self {
                root,
                current: Vec::new(),
                handles: BTreeMap::new(),
                next: 1,
                config: config.clone(),
            })
        }
        fn directory(&self, components: &[String]) -> mlua::Result<File> {
            let mut directory = self.root.try_clone().map_err(mlua::Error::external)?;
            for name in components {
                directory = open_dir(&directory, name)?;
            }
            Ok(directory)
        }
        fn parent(&self, path: &str, from_root: bool) -> mlua::Result<(File, CString)> {
            let mut all = if from_root {
                Vec::new()
            } else {
                self.current.clone()
            };
            all.extend(components(path)?);
            let name = all.pop().ok_or_else(|| error("file name required"))?;
            Ok((self.directory(&all)?, cstring(&name)?))
        }
        fn open(&mut self, name: &str) -> mlua::Result<i64> {
            let (parent, basename) = self.parent(name, false)?;
            if self.handles.len() >= self.config.max_open_handles {
                return Ok(-1);
            }
            let Ok(fd) = fs::openat(
                &parent,
                basename.as_c_str(),
                OFlags::RDWR | OFlags::CREATE | OFlags::APPEND | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            ) else {
                return Ok(-1);
            };
            let mut file = File::from(fd);
            let metadata = file.metadata().map_err(mlua::Error::external)?;
            if !metadata.is_file()
                || metadata.nlink() != 1
                || metadata.len() > self.config.max_file_bytes
            {
                return Ok(-1);
            }
            file.seek(SeekFrom::End(0)).map_err(mlua::Error::external)?;
            let id = self.next;
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| error("file handle IDs exhausted"))?;
            self.handles.insert(
                id,
                Handle {
                    file,
                    name: name.into(),
                    eof: false,
                },
            );
            Ok(id.into())
        }
        fn write(&mut self, id: u32, bytes: &[u8]) -> mlua::Result<i64> {
            if bytes.len() > self.config.max_io_bytes {
                return Err(error("driver file I/O limit exceeded"));
            }
            let Some(handle) = self.handles.get_mut(&id) else {
                return Ok(-1);
            };
            let size = handle.file.metadata().map_err(mlua::Error::external)?.len();
            if size.saturating_add(bytes.len() as u64) > self.config.max_file_bytes {
                return Ok(-1);
            }
            if handle.file.write_all(bytes).is_err() {
                return Ok(-1);
            }
            handle.eof = false;
            Ok(bytes.len() as i64)
        }
    }
    fn configured(store: &Option<RefCell<Store>>) -> mlua::Result<&RefCell<Store>> {
        store
            .as_ref()
            .ok_or_else(|| error("driver filesystem requires explicit filesystem configuration"))
    }
    fn alias(alias: &str) -> mlua::Result<()> {
        if alias != "SANDBOX" {
            return Err(error("only the configured SANDBOX file alias is supported"));
        }
        Ok(())
    }

    pub(super) fn install(
        lua: &Lua,
        c4: &Table,
        config: Option<&DriverFilesystemConfig>,
        device_id: u32,
    ) -> mlua::Result<()> {
        let store = Rc::new(
            config
                .map(|c| Store::new(c, device_id).map(RefCell::new))
                .transpose()?,
        );
        let s = store.clone();
        c4.set(
            "FileOpen",
            lua.create_function(move |_, (_this, name): (Table, String)| {
                configured(&s)?.borrow_mut().open(&name)
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileClose",
            lua.create_function(move |_, (_this, id): (Table, u32)| {
                configured(&s)?.borrow_mut().handles.remove(&id);
                Ok(())
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileIsValid",
            lua.create_function(move |_, (_this, id): (Table, u32)| {
                Ok(configured(&s)?
                    .borrow()
                    .handles
                    .get(&id)
                    .is_some_and(|h| !h.eof))
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileGetName",
            lua.create_function(move |_, (_this, id): (Table, u32)| {
                Ok(configured(&s)?
                    .borrow()
                    .handles
                    .get(&id)
                    .map(|h| h.name.clone())
                    .unwrap_or_default())
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileGetPos",
            lua.create_function(move |_, (_this, id): (Table, u32)| {
                let mut s = configured(&s)?.borrow_mut();
                Ok(match s.handles.get_mut(&id) {
                    Some(h) => h.file.stream_position().map_err(mlua::Error::external)? as i64,
                    None => -1,
                })
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileGetSize",
            lua.create_function(move |_, (_this, id): (Table, u32)| {
                let s = configured(&s)?.borrow();
                Ok(match s.handles.get(&id) {
                    Some(h) => h.file.metadata().map_err(mlua::Error::external)?.len() as i64,
                    None => -1,
                })
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileSetPos",
            lua.create_function(move |_, (_this, id, pos): (Table, u32, u64)| {
                let mut s = configured(&s)?.borrow_mut();
                if pos > s.config.max_file_bytes {
                    return Err(error("driver file position limit exceeded"));
                }
                if let Some(h) = s.handles.get_mut(&id) {
                    h.file
                        .seek(SeekFrom::Start(pos))
                        .map_err(mlua::Error::external)?;
                    h.eof = false;
                }
                Ok(())
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileRead",
            lua.create_function(move |lua, (_this, id, count): (Table, u32, usize)| {
                let mut s = configured(&s)?.borrow_mut();
                if count > s.config.max_io_bytes {
                    return Err(error("driver file I/O limit exceeded"));
                }
                let Some(h) = s.handles.get_mut(&id) else {
                    return lua.create_string("");
                };
                let mut bytes = vec![0; count];
                let n = h.file.read(&mut bytes).map_err(mlua::Error::external)?;
                h.eof = n < count && count > 0;
                lua.create_string(&bytes[..n])
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileWrite",
            lua.create_function(
                move |_, (_this, id, count, data): (Table, u32, usize, mlua::String)| {
                    if count > data.as_bytes().len() {
                        return Err(error("file write count exceeds supplied string"));
                    }
                    configured(&s)?
                        .borrow_mut()
                        .write(id, &data.as_bytes()[..count])
                },
            )?,
        )?;
        let s = store.clone();
        c4.set(
            "FileWriteString",
            lua.create_function(move |_, (_this, id, data): (Table, u32, mlua::String)| {
                configured(&s)?.borrow_mut().write(id, &data.as_bytes())
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileGetOpenedHandles",
            lua.create_function(move |lua, _this: Table| {
                let s = configured(&s)?.borrow();
                if s.handles.is_empty() {
                    return Ok(Value::Nil);
                }
                let table = lua.create_table()?;
                for (id, h) in &s.handles {
                    table.raw_set(*id, h.name.as_str())?;
                }
                Ok(Value::Table(table))
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileSetDir",
            lua.create_function(
                move |_, (_this, name, sub): (Table, String, Option<String>)| {
                    alias(&name)?;
                    let mut s = configured(&s)?.borrow_mut();
                    let path = components(sub.as_deref().unwrap_or(""))?;
                    s.directory(&path)?;
                    s.current = path;
                    Ok(())
                },
            )?,
        )?;
        let s = store.clone();
        c4.set(
            "FileCreateDir",
            lua.create_function(move |_, (_this, name, path): (Table, String, String)| {
                alias(&name)?;
                let s = configured(&s)?.borrow();
                let names = components(&path)?;
                let mut directory = s.root.try_clone().map_err(mlua::Error::external)?;
                for name in names {
                    mkdir(&directory, &name)?;
                    directory = open_dir(&directory, &name)?;
                }
                Ok(())
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileExists",
            lua.create_function(move |_, (_this, name): (Table, String)| {
                let s = configured(&s)?.borrow();
                let (parent, name) = s.parent(&name, false)?;
                let Ok(fd) = fs::openat(
                    &parent,
                    name.as_c_str(),
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                    Mode::empty(),
                ) else {
                    return Ok(false);
                };
                let file = File::from(fd);
                Ok(file.metadata().is_ok_and(|m| m.is_file() && m.nlink() == 1))
            })?,
        )?;
        let s = store.clone();
        c4.set(
            "FileDelete",
            lua.create_function(
                move |_, (_this, name, path): (Table, String, Option<String>)| {
                    let s = configured(&s)?.borrow();
                    let (path, root) = match path {
                        Some(path) => {
                            alias(&name)?;
                            (path, true)
                        }
                        None => (name, false),
                    };
                    let (parent, name) = s.parent(&path, root)?;
                    if let Err(e) = fs::unlinkat(&parent, name.as_c_str(), AtFlags::empty())
                        && e != rustix::io::Errno::NOENT
                    {
                        return Err(mlua::Error::external(e));
                    }
                    Ok(())
                },
            )?,
        )?;
        let s = store.clone();
        c4.set(
            "FileFreeSpace",
            lua.create_function(move |_, _this: Table| {
                let s = configured(&s)?.borrow();
                let info = fs::fstatvfs(&s.root).map_err(mlua::Error::external)?;
                Ok((info.f_bavail as u128).saturating_mul(info.f_frsize as u128) as f64)
            })?,
        )?;
        let s = store;
        c4.set(
            "FileList",
            lua.create_function(move |lua, _this: Table| {
                let s = configured(&s)?.borrow();
                let directory = s.directory(&s.current)?;
                let entries = fs::Dir::read_from(&directory).map_err(mlua::Error::external)?;
                let mut files = Vec::new();
                let mut visited = 0;
                for entry in entries {
                    let entry = entry.map_err(mlua::Error::external)?;
                    visited += 1;
                    if visited > 4096 {
                        return Err(error("driver file listing limit exceeded"));
                    }
                    let name = entry.file_name();
                    if matches!(name.to_bytes(), b"." | b"..") {
                        continue;
                    }
                    let metadata = fs::statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW)
                        .map_err(mlua::Error::external)?;
                    if FileType::from_raw_mode(metadata.st_mode) == FileType::RegularFile
                        && metadata.st_nlink == 1
                    {
                        files.push(name.to_bytes().to_vec());
                    }
                }
                files.sort();
                if files.is_empty() {
                    return Ok(Value::Nil);
                }
                let table = lua.create_table()?;
                for (index, name) in files.into_iter().enumerate() {
                    table.raw_set(index + 1, lua.create_string(name)?)?;
                }
                Ok(Value::Table(table))
            })?,
        )?;
        Ok(())
    }
}

pub(crate) fn validate(config: &DriverFilesystemConfig, device_id: u32) -> mlua::Result<()> {
    #[cfg(unix)]
    {
        unix::validate(config, device_id)
    }
    #[cfg(not(unix))]
    {
        let _ = (config, device_id);
        Err(mlua::Error::RuntimeError(
            "driver filesystem requires Unix directory capabilities".into(),
        ))
    }
}

pub(crate) fn install(
    lua: &mlua::Lua,
    c4: &mlua::Table,
    config: Option<&DriverFilesystemConfig>,
    device_id: u32,
) -> mlua::Result<()> {
    #[cfg(unix)]
    {
        unix::install(lua, c4, config, device_id)
    }
    #[cfg(not(unix))]
    {
        let _ = (lua, c4, config, device_id);
        Err(mlua::Error::RuntimeError(
            "driver filesystem requires Unix directory capabilities".into(),
        ))
    }
}
