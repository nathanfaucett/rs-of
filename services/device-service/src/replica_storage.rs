#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::{
    fs, io,
    path::{Component, Path, PathBuf, absolute},
};

#[derive(Clone, Debug)]
pub enum ReplicaStorage {
    Managed(PathBuf),
    Explicit(PathBuf),
}

impl Default for ReplicaStorage {
    fn default() -> Self {
        Self::Managed(PathBuf::from("data/replicas"))
    }
}

impl ReplicaStorage {
    #[must_use]
    pub fn root(&self) -> &Path {
        match self {
            Self::Managed(root) | Self::Explicit(root) => root,
        }
    }

    /// Prepares the Device-managed root on first setup only.
    ///
    /// # Errors
    /// Returns an error if the root is missing, invalid, or unavailable.
    pub fn prepare(&self, fresh: bool) -> io::Result<&Path> {
        let root = self.root();
        if root.as_os_str().is_empty() || root.components().any(|part| part == Component::ParentDir)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device Replica root",
            ));
        }
        let absolute = absolute(root)?;
        for ancestor in absolute.ancestors() {
            match fs::symlink_metadata(ancestor) {
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Device Replica root must be a directory without symlinks",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(io::Error::new(
                        error.kind(),
                        "Device Replica root is unavailable",
                    ));
                }
            }
        }
        if fresh && matches!(self, Self::Managed(_)) {
            let mut directory = fs::DirBuilder::new();
            #[cfg(unix)]
            directory.mode(0o700);
            directory
                .recursive(true)
                .create(&absolute)
                .map_err(|error| {
                    io::Error::new(error.kind(), "cannot create Device-managed Replica root")
                })?;
        }
        fs::metadata(&absolute)
            .map_err(|error| io::Error::new(error.kind(), "Device Replica root is unavailable"))?;
        Ok(root)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs, io,
        path::{Path, PathBuf},
        process,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::ReplicaStorage;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let parent = env::temp_dir().canonicalize().expect("resolve temp dir");
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after Unix epoch")
                .as_nanos();
            let path = parent.join(format!("device-replica-{}-{timestamp}", process::id()));
            fs::create_dir(&path).expect("create Replica fixture");
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn managed_root_is_created_only_on_first_setup() {
        let fixture = Fixture::new();
        let parent = fixture.0.join("managed");
        let root = parent.join("replicas");
        let storage = ReplicaStorage::Managed(root.clone());
        assert_eq!(storage.prepare(true).expect("first setup"), root);
        assert_eq!(storage.prepare(false).expect("reopen"), root);

        let detached = fixture.0.join("detached");
        fs::rename(&parent, &detached).expect("make Replica root unavailable");
        assert!(storage.prepare(false).is_err());
        assert!(!parent.exists());
        assert!(detached.join("replicas").is_dir());
    }

    #[test]
    fn explicit_root_must_already_exist_even_on_first_setup() {
        let fixture = Fixture::new();
        let root = fixture.0.join("replicas");
        let storage = ReplicaStorage::Explicit(root.clone());
        for fresh in [true, false] {
            assert!(storage.prepare(fresh).is_err());
            assert!(!root.exists());
        }

        fs::create_dir(&root).expect("create explicit root");
        assert_eq!(storage.prepare(true).expect("first setup"), root);
        assert_eq!(storage.prepare(false).expect("reopen"), root);
        assert_eq!(fs::read_dir(&root).expect("read explicit root").count(), 0);
    }

    #[test]
    fn setup_rejects_empty_paths_parent_components_and_files() {
        let fixture = Fixture::new();
        let file = fixture.0.join("file");
        fs::write(&file, b"unchanged").expect("create file at candidate path");
        for root in [
            Path::new("").into(),
            fixture.0.join("../replicas"),
            file.clone(),
        ] {
            let storage = ReplicaStorage::Managed(root);
            assert_eq!(
                storage.prepare(true).expect_err("invalid root").kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(fs::read(file).expect("read fixture file"), b"unchanged");
    }

    #[cfg(unix)]
    #[test]
    fn setup_rejects_symlinks_at_or_above_root() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        let target = fixture.0.join("target");
        fs::create_dir(&target).expect("create link target");
        let link = fixture.0.join("link");
        symlink(&target, &link).expect("create symlink");
        for root in [link.join("replicas"), link] {
            let storage = ReplicaStorage::Managed(root);
            assert_eq!(
                storage
                    .prepare(true)
                    .expect_err("symlink in root path")
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(fs::read_dir(target).expect("read link target").count(), 0);
    }
}
