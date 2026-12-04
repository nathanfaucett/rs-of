use std::{
    fs::{self, Metadata},
    io,
    path::{Component, Path, PathBuf, absolute},
};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

pub struct ReplicaRoot {
    path: PathBuf,
    original: Metadata,
}

impl ReplicaRoot {
    pub fn open(path: &Path) -> io::Result<Self> {
        if path.as_os_str().is_empty() || path.components().any(|part| part == Component::ParentDir)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device Replica root",
            ));
        }
        let path = absolute(path)?;
        for ancestor in path.ancestors() {
            if !fs::symlink_metadata(ancestor)?.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Device Replica root must be a directory without symlinks",
                ));
            }
        }
        let path = path.canonicalize()?;
        let original = fs::symlink_metadata(&path)?;
        Ok(Self { path, original })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn require_available(&self) -> io::Result<()> {
        let current = fs::symlink_metadata(&self.path)?;
        if !current.is_dir()
            || self.path.canonicalize()? != self.path
            || !same_directory(&current, &self.original)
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
        current
            .created()
            .ok()
            .zip(original.created().ok())
            .is_some_and(|(current, original)| current == original)
    }
}
