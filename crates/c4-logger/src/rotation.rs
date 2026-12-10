//! File rollover is serialized by Logger's write mutex. There is no cross-process
//! lock and no multi-file transaction: a failed rename can leave shifted backups,
//! but the active file is replaced only after its contents have a retained copy.
use crate::{MAX_RECORD_BYTES, MAX_ROTATION_BYTES, Rotation};
use flate2::{Compression, GzBuilder};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub(crate) fn open_file(path: &Path, reject_symlink: bool) -> io::Result<File> {
    require_regular_or_absent(path, reject_symlink)?;
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let flags = libc::O_NONBLOCK | if reject_symlink { libc::O_NOFOLLOW } else { 0 };
        options.mode(0o600).custom_flags(flags);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("log destination is not a regular file"));
    }
    Ok(file)
}

pub(crate) fn rotate(path: &Path, rotation: Rotation) -> io::Result<()> {
    require_regular_or_absent(path, true)?;
    for index in 1..=rotation.max_backup_index() {
        require_regular_or_absent(&backup(path, index, rotation.compress()), true)?;
    }
    // Prepare both files before moving any retained data. No command or shell
    // executes CompressionCmd; gzip is encoded by a bounded in-process stream.
    let compressed = if rotation.compress() {
        Some(compress(path)?)
    } else {
        None
    };
    let (fresh, fresh_file) = Temporary::create(path)?;
    fresh_file.sync_all()?;
    drop(fresh_file);
    for index in (1..rotation.max_backup_index()).rev() {
        let from = backup(path, index, rotation.compress());
        match fs::rename(&from, backup(path, index + 1, rotation.compress())) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let first = backup(path, 1, rotation.compress());
    if let Some(compressed) = compressed {
        fs::rename(&compressed.0, first)?;
    } else {
        fs::rename(path, first)?;
    }
    fs::rename(&fresh.0, path)
}

fn compress(path: &Path) -> io::Result<Temporary> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let source = options.open(path)?;
    // One oversized rendered record is allowed in an otherwise empty file.
    // Refuse unexpectedly large existing files rather than processing unbounded
    // input, including a file growing concurrently in another process.
    let limit = MAX_ROTATION_BYTES + MAX_RECORD_BYTES as u64;
    if !source.metadata()?.is_file() || source.metadata()?.len() > limit {
        return Err(invalid("gzip rollover input exceeds the bounded file size"));
    }
    let (temporary, destination) = Temporary::create(path)?;
    let mut encoder = GzBuilder::new()
        .mtime(0)
        .write(destination, Compression::default());
    let count = io::copy(&mut source.take(limit + 1), &mut encoder)?;
    if count > limit {
        return Err(invalid("gzip rollover input exceeds the bounded file size"));
    }
    let mut destination = encoder.finish()?;
    destination.flush()?;
    destination.sync_all()?;
    Ok(temporary)
}

fn backup(path: &Path, index: u32, compressed: bool) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}{}", if compressed { ".gz" } else { "" }));
    name.into()
}

fn require_regular_or_absent(path: &Path, reject_symlink: bool) -> io::Result<()> {
    let metadata = if reject_symlink {
        fs::symlink_metadata(path)
    } else {
        fs::metadata(path)
    };
    match metadata {
        Ok(metadata) if !metadata.is_file() => Err(invalid(
            "log destination or rollover slot is not a regular file",
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

struct Temporary(PathBuf);

impl Temporary {
    fn create(path: &Path) -> io::Result<(Self, File)> {
        let file_name = path
            .file_name()
            .ok_or_else(|| invalid("invalid log filename"))?;
        for _ in 0..16 {
            let mut name = file_name.to_os_string();
            name.push(format!(
                ".c4-rollover-{}-{}.tmp",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            let temporary = path.with_file_name(name);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&temporary) {
                Ok(file) => return Ok((Self(temporary), file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot reserve rollover scratch file",
        ))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
