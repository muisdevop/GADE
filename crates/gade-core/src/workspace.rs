//! A workspace is a directory the core owns. Every path that arrives from a client is
//! relative to it and is validated before it touches the file system.

use gade_platform::dir_is_writable;
use std::path::{Component, Path, PathBuf};

pub type Fault = (String, String);

pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub fn open(path: &str) -> Result<Self, Fault> {
        if path.trim().is_empty() {
            return Err(("BAD_PATH".into(), "no path given".into()));
        }
        let root = PathBuf::from(path)
            .canonicalize()
            .map_err(|e| ("BAD_PATH".to_string(), format!("cannot open {path}: {e}")))?;
        if !root.is_dir() {
            return Err((
                "NOT_A_DIR".to_string(),
                format!("{path} is not a directory"),
            ));
        }
        if !dir_is_writable(&root) {
            return Err((
                "NOT_WRITABLE".to_string(),
                format!("{path} is not writable by this process"),
            ));
        }
        Ok(Self { root })
    }

    pub fn create(path: &str) -> Result<Self, Fault> {
        if path.trim().is_empty() {
            return Err(("BAD_PATH".into(), "no path given".into()));
        }
        let p = PathBuf::from(path);
        std::fs::create_dir_all(&p)
            .map_err(|e| ("IO".to_string(), format!("create workspace: {e}")))?;
        Self::open(path)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a client-supplied relative path, refusing anything that could leave the
    /// workspace: absolute paths, `..`, drive prefixes, and symlinks that point outside.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, Fault> {
        let normalised = rel.replace('\\', "/");
        let rel_path = Path::new(&normalised);

        if rel_path.is_absolute() {
            return Err((
                "BAD_PATH".to_string(),
                "absolute paths are not accepted; paths are relative to the workspace".into(),
            ));
        }
        for c in rel_path.components() {
            if matches!(
                c,
                Component::ParentDir | Component::Prefix(_) | Component::RootDir
            ) {
                return Err((
                    "BAD_PATH".to_string(),
                    format!("path escapes the workspace: {rel}"),
                ));
            }
        }

        let joined = self.root.join(rel_path);

        if let Ok(real) = joined.canonicalize() {
            if !real.starts_with(&self.root) {
                return Err((
                    "BAD_PATH".to_string(),
                    format!("path escapes the workspace through a link: {rel}"),
                ));
            }
        }
        Ok(joined)
    }
}
