use alloc::vec::Vec;
use std::{
    fmt,
    fs::File,
    future::ready,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{SyncStage, SyncStageFactory};

/// Native temporary records. Operations do not suspend while a file is being mutated.
#[derive(Clone)]
pub struct FileSyncStageFactory {
    directory: PathBuf,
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
    /// The location check runs before each creation; no directories are created.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica path has no parent.
    pub fn beside_replica(
        path: &Path,
        check: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let directory = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid Replica file path")
        })?;
        Ok(Self {
            directory: directory.to_path_buf(),
            check: Arc::new(check),
        })
    }

    fn create_sync(&self) -> io::Result<FileSyncStage> {
        (self.check)()?;
        #[cfg(target_os = "linux")]
        let file = {
            use rustix::fs::{Mode, OFlags, open};

            // Do not fall back to create-then-unlink: a crash between them leaks a stage.
            open(
                &self.directory,
                OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC | OFlags::EXCL,
                Mode::RUSR | Mode::WUSR,
            )
            .map(File::from)?
        };
        #[cfg(all(unix, not(target_os = "linux")))]
        let file = {
            let (file, path) = tempfile::NamedTempFile::new_in(&self.directory)?.into_parts();
            path.close()?;
            file
        };
        #[cfg(not(unix))]
        let file = tempfile::tempfile_in(&self.directory)?;
        Ok(FileSyncStage {
            file,
            finished: false,
        })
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
