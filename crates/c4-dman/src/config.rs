use crate::Result;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct Config {
    pub state_dir: PathBuf,
    pub socket: PathBuf,
}

impl Config {
    pub fn load(
        file: Option<&Path>,
        state_dir: Option<&Path>,
        socket: Option<&Path>,
    ) -> Result<Self> {
        let mut settings = BTreeMap::new();
        if let Some(file) = file {
            let bytes = crate::read_bounded(file, 1024 * 1024)?;
            let doc = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
            let root = doc.root_element();
            if root.tag_name().name() != "directorconfig" || root.tag_name().namespace().is_some() {
                return Err("configuration root must be directorconfig".into());
            }
            for node in root
                .children()
                .filter(|n| n.has_tag_name("settings"))
                .flat_map(|n| n.children().filter(|n| n.has_tag_name("setting")))
            {
                let name = node.attribute("name").ok_or("setting has no name")?;
                if ["state-dir", "socket-path"].contains(&name) {
                    if node.attribute("type").is_some_and(|t| t != "string")
                        || node.children().any(|n| n.is_element())
                    {
                        return Err(format!("{name} must be a scalar string").into());
                    }
                    let value = node.text().unwrap_or("").trim();
                    if value.is_empty()
                        || settings
                            .insert(name.to_owned(), PathBuf::from(value))
                            .is_some()
                    {
                        return Err(
                            format!("empty or duplicate configuration setting: {name}").into()
                        );
                    }
                }
            }
        }
        // Deliberately local default. A vendor installation is selected explicitly.
        let state_dir = state_dir
            .map(PathBuf::from)
            .or_else(|| settings.remove("state-dir"))
            .unwrap_or_else(|| PathBuf::from("."));
        let state_dir = absolute(&state_dir)?;
        let socket = socket
            .map(PathBuf::from)
            .or_else(|| settings.remove("socket-path"))
            .unwrap_or_else(|| state_dir.join("director.socket"));
        Ok(Self {
            state_dir,
            socket: absolute(&socket)?,
        })
    }

    pub fn project(&self) -> PathBuf {
        self.state_dir.join("project.db")
    }
    pub fn system(&self) -> PathBuf {
        self.state_dir.join("system.db")
    }
    pub fn state(&self) -> PathBuf {
        self.state_dir.join("state.db")
    }

    pub fn paths(&self) -> c4_project::bundle::ProjectBundlePaths {
        c4_project::bundle::ProjectBundlePaths {
            project: self.project(),
            state: self.state(),
            system: self.system(),
        }
    }

    /// Explicit assertion also covers remote writers that cannot be detected here.
    pub fn require_offline(&self, confirmed: bool) -> Result<()> {
        if !confirmed {
            return Err(
                "stop all database writers and supply --offline-confirmed for this operation"
                    .into(),
            );
        }
        if self.director_running()? {
            return Err("cannot modify or transfer the project while Director is running".into());
        }
        // Refuse SQLite sidecars before multi-file operations. A stale sidecar must
        // be deliberately, never discarded by replacing its database.
        for database in [
            self.project(),
            self.state(),
            self.system(),
            self.state_dir.join("identity.db"),
        ] {
            for suffix in ["-wal", "-shm", "-journal"] {
                let mut sidecar = database.as_os_str().to_os_string();
                sidecar.push(suffix);
                match std::fs::symlink_metadata(PathBuf::from(sidecar)) {
                    Ok(_) => {
                        return Err(
                            "SQLite sidecars present; close/checkpoint the working databases first"
                                .into(),
                        );
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    pub fn director_running(&self) -> std::io::Result<bool> {
        use std::io::ErrorKind;
        match std::os::unix::net::UnixStream::connect(&self.socket) {
            Ok(_) => Ok(true),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    #[cfg(not(unix))]
    pub fn director_running(&self) -> std::io::Result<bool> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Director socket checks require Unix",
        ))
    }
}

pub fn absolute(path: &Path) -> Result<PathBuf> {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("parent traversal is not allowed in database paths".into());
    }
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    // Resolve existing ancestors (not the leaf) so normal macOS /tmp works;
    // mutation modules independently refuse symlink leaves.
    let mut ancestor = path.as_path();
    let mut missing = Vec::new();
    loop {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(ancestor.file_name().ok_or("path must have a name")?);
                ancestor = ancestor.parent().ok_or("path has no parent")?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    let mut resolved = ancestor.canonicalize()?;
    for component in missing.into_iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}
