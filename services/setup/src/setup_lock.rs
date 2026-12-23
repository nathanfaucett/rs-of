use std::fs::{File, TryLockError};

#[derive(Debug)]
pub struct SetupLock {
    file: File,
    held: bool,
}

impl SetupLock {
    pub fn acquire(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self { file, held: true })
    }

    pub const fn unlocked(file: File) -> Self {
        Self { file, held: false }
    }

    pub const fn file(&self) -> &File {
        &self.file
    }
}

impl Drop for SetupLock {
    fn drop(&mut self) {
        // A concurrent fork can retain a copy of the descriptor until exec.
        if self.held {
            let _ = self.file.unlock();
        }
    }
}
