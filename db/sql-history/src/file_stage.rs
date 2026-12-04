#[cfg(target_os = "linux")]
use alloc::format;
use alloc::vec::Vec;
use std::{
    fmt,
    fs::File,
    future::ready,
    io::{self, Read, Seek, Write},
    sync::Arc,
};

use crate::{SyncStage, SyncStageFactory};

/// Native temporary records. Operations do not suspend while a file is being mutated.
#[derive(Clone)]
pub struct FileSyncStageFactory {
    directory: Arc<File>,
    check: Arc<dyn Fn() -> io::Result<()> + Send + Sync>,
}

impl fmt::Debug for FileSyncStageFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSyncStageFactory")
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}
impl FileSyncStageFactory {
    /// Opens unnamed, private staging files beside an existing Replica.
    /// The location check runs before each creation. The parent is never reopened by path.
    pub fn beside_replica(
        directory: Arc<File>,
        check: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            directory,
            check: Arc::new(check),
        }
    }

    fn create_sync(&self) -> io::Result<FileSyncStage> {
        (self.check)()?;
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{Mode, OFlags, openat};

            let file = openat(
                &*self.directory,
                ".",
                OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC | OFlags::EXCL,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(|error| {
                let error = io::Error::from(error);
                io::Error::new(error.kind(), format!("cannot create unnamed SQL stage (Replica filesystem must support O_TMPFILE): {error}"))
            })?;
            Ok(FileSyncStage {
                file: File::from(file),
                finished: false,
            })
        }
        #[cfg(not(target_os = "linux"))]
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "dedicated SQL staging requires Linux O_TMPFILE",
        ))
    }
}
impl SyncStageFactory for FileSyncStageFactory {
    type Stage = FileSyncStage;
    type Error = io::Error;
    fn create(&self) -> impl Future<Output = io::Result<FileSyncStage>> + Send {
        ready(self.create_sync())
    }
}

#[derive(Debug)]
pub struct FileSyncStage {
    file: File,
    finished: bool,
}
impl FileSyncStage {
    fn append_sync(&mut self, record: &[u8]) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sync stage is finished",
            ));
        }
        let length = u64::try_from(record.len()).map_err(|_error| {
            io::Error::new(io::ErrorKind::InvalidInput, "record length overflow")
        })?;
        let file = &mut self.file;
        file.write_all(&length.to_be_bytes())?;
        file.write_all(record)
    }
    fn finish_sync(&mut self) -> io::Result<()> {
        if !self.finished {
            let file = &mut self.file;
            file.flush()?;
            file.rewind()?;
            self.finished = true;
        }
        Ok(())
    }
    fn next_record_sync(&mut self) -> io::Result<Option<Vec<u8>>> {
        if !self.finished {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sync stage is not finished",
            ));
        }
        let file = &mut self.file;
        let mut prefix = [0; 8];
        if file.read(&mut prefix[..1])? == 0 {
            return Ok(None);
        }
        file.read_exact(&mut prefix[1..])?;
        let length = u64::from_be_bytes(prefix);
        let remaining = file
            .metadata()?
            .len()
            .saturating_sub(file.stream_position()?);
        if length > remaining {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated sync stage record",
            ));
        }
        let length = usize::try_from(length).map_err(|_error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid sync stage record length",
            )
        })?;
        let mut record = Vec::new();
        record.try_reserve_exact(length).map_err(io::Error::other)?;
        record.resize(length, 0);
        file.read_exact(&mut record)?;
        Ok(Some(record))
    }
}
impl SyncStage for FileSyncStage {
    type Error = io::Error;
    fn append(&mut self, record: Vec<u8>) -> impl Future<Output = io::Result<()>> + Send {
        ready(self.append_sync(&record))
    }

    fn finish(&mut self) -> impl Future<Output = io::Result<()>> + Send {
        ready(self.finish_sync())
    }

    fn next_record(&mut self) -> impl Future<Output = io::Result<Option<Vec<u8>>>> + Send {
        ready(self.next_record_sync())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use alloc::string::ToString;
    use std::{fs, sync::Arc};

    use super::FileSyncStageFactory;

    #[test]
    fn stage_uses_held_directory_after_location_check() {
        let root = tempfile::tempdir().expect("stage test directory");
        let parent = root.path().join("replica");
        let detached = root.path().join("detached");
        fs::create_dir(&parent).expect("Replica parent");
        let directory = Arc::new(fs::File::open(&parent).expect("open Replica parent"));
        let old_path = parent.clone();
        let moved_path = detached.clone();
        let factory = FileSyncStageFactory::beside_replica(directory, move || {
            fs::rename(&old_path, &moved_path)?;
            fs::write(&old_path, b"replacement")
        });
        let stage = factory
            .create_sync()
            .expect("use held directory, not replaced path");
        assert_eq!(fs::read_dir(&detached).expect("detached parent").count(), 0);
        assert_eq!(
            fs::read(parent).expect("replacement untouched"),
            b"replacement"
        );
        drop(stage);
    }

    #[test]
    fn unsupported_replica_filesystem_fails_without_fallback() {
        let directory = Arc::new(fs::File::open("/proc/self").expect("open procfs directory"));
        let factory = FileSyncStageFactory::beside_replica(directory, || Ok(()));
        let error = factory
            .create_sync()
            .expect_err("procfs cannot create O_TMPFILE files");
        assert!(error.to_string().contains("O_TMPFILE"));
    }
}
