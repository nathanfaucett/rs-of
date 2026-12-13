use file_system::{FileSessionService, FileSystem};

fn construct<T>(files: &FileSystem<u8>, transport: T)
where
    T: FileSessionService<u8> + Clone + Send + Sync + 'static,
{
    let _ = files.metadata_sync(transport);
}

fn main() {}
