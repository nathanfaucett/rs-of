use file_system::{FileSessionService, FileSystem};

async fn synchronize<T>(files: &FileSystem<u8>, transport: T)
where
    T: FileSessionService<u8> + Clone + Send + Sync + 'static,
{
    let _ = files.sync_peer(transport).await;
}

fn main() {}
