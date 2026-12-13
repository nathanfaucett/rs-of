use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
};

use ofdb_platform::BoxFuture;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Error,
    content::Staged,
    native::{content_path, read_error},
};

pub struct StagedContent {
    file: File,
    content_root: PathBuf,
    temporary: PathBuf,
    destination: PathBuf,
    published: bool,
    committed: bool,
}

impl StagedContent {
    pub(crate) fn new(content_root: PathBuf, destination: PathBuf) -> Result<Self, Error> {
        match fs::create_dir(destination.parent().expect("content has a parent")) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let temporary = destination.with_extension(format!("{}.tmp", Uuid::now_v7()));
        let file = OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&temporary)
            .inspect_err(|_| {
                let _ = fs::remove_dir(destination.parent().expect("content has a parent"));
            })?;
        Ok(Self {
            file,
            content_root,
            temporary,
            destination,
            published: false,
            committed: false,
        })
    }

    fn seek(&mut self, position: SeekFrom) -> Result<(), Error> {
        self.file.seek(position)?;
        Ok(())
    }
}

impl Staged for StagedContent {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async { self.file.write_all(bytes).map_err(Error::from) })
    }

    fn copy_from(&mut self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let source = content_path(&self.content_root, file_id, revision)?;
            let mut source = File::open(source).map_err(read_error)?;
            io::copy(&mut source, &mut self.file).map_err(read_error)?;
            Ok(())
        })
    }

    fn write_at<'a>(
        &'a mut self,
        offset: u64,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            self.seek(SeekFrom::Start(offset))?;
            self.file.write_all(bytes).map_err(Error::from)
        })
    }

    fn write_end<'a>(&'a mut self, bytes: &'a [u8]) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            self.seek(SeekFrom::End(0))?;
            self.file.write_all(bytes).map_err(Error::from)
        })
    }

    fn truncate(&mut self, length: u64) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move { self.file.set_len(length).map_err(Error::from) })
    }

    fn digest(&mut self) -> BoxFuture<'_, Result<[u8; 32], Error>> {
        Box::pin(async {
            self.seek(SeekFrom::Start(0))?;
            let mut hash = Sha256::new();
            let mut buffer = [0; 16 * 1024];
            loop {
                match self.file.read(&mut buffer) {
                    Ok(0) => return Ok(hash.finalize().into()),
                    Ok(length) => hash.update(&buffer[..length]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error.into()),
                }
            }
        })
    }

    fn sync(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async { self.file.sync_all().map_err(Error::from) })
    }

    fn publish(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            fs::rename(&self.temporary, &self.destination)?;
            self.published = true;
            File::open(self.destination.parent().expect("content has a parent"))?.sync_all()?;
            // A first publication may also have created the file-id directory.
            File::open(&self.content_root)?.sync_all()?;
            Ok(())
        })
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for StagedContent {
    fn drop(&mut self) {
        if !self.committed {
            let path = if self.published {
                &self.destination
            } else {
                &self.temporary
            };
            let _ = fs::remove_file(path);
            let _ = fs::remove_dir(self.destination.parent().expect("content has a parent"));
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentStep {
    Write,
    Sync,
    Publish,
    Metadata,
}

#[cfg(test)]
pub type ContentAction = (ContentStep, Box<dyn FnOnce() + Send>);
