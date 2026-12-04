use std::{
    fs::{self, File, Metadata},
    io,
    path::{Component, Path, PathBuf, absolute},
    sync::Arc,
};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

#[derive(Clone)]
pub struct ReplicaRoot {
    path: PathBuf,
    original: Arc<File>,
}

impl ReplicaRoot {
    pub fn open(path: &Path) -> io::Result<Self> {
        if !cfg!(unix) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Device Replica roots require Unix directory identity",
            ));
        }
        if path.as_os_str().is_empty() || path.components().any(|part| part == Component::ParentDir)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device Replica root",
            ));
        }
        let path: PathBuf = absolute(path)?.components().collect();
        for ancestor in path.ancestors() {
            if !fs::symlink_metadata(ancestor)?.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Device Replica root must be a directory without symlinks",
                ));
            }
        }
        let original = Arc::new(File::open(&path)?);
        let root = Self { path, original };
        root.require_available()?;
        Ok(root)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn require_available(&self) -> io::Result<()> {
        let current = fs::symlink_metadata(&self.path)?;
        if !current.is_dir()
            || self.path.canonicalize()? != self.path
            || !same_directory(&current, &self.original.metadata()?)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Device Replica root is unavailable at its configured location",
            ));
        }
        Ok(())
    }
}

fn same_directory(current: &Metadata, original: &Metadata) -> bool {
    #[cfg(unix)]
    {
        (current.dev(), current.ino()) == (original.dev(), original.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (current, original);
        false
    }
}
