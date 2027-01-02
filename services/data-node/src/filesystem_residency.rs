use file_system::{FileOperation, FileSystem, RemoteOperation, Residency};
use iroh::EndpointId;

pub async fn allows(filesystem: &FileSystem<EndpointId>, operation: &RemoteOperation) -> bool {
    let full = |path: &str| {
        filesystem
            .residency(path)
            .is_ok_and(|mode| mode == Residency::Full)
    };
    match operation {
        // Explicit fetch publishes a verified revision, not a remote handle write.
        RemoteOperation::ImportSnapshots
        | RemoteOperation::ExportSnapshots
        | RemoteOperation::PublishContent { .. } => true,
        RemoteOperation::Session { operation, path } => match operation {
            FileOperation::Scan { .. } | FileOperation::Close { .. } => true,
            FileOperation::Open(_) => {
                let Some(path) = path.as_deref() else {
                    return false;
                };
                full(path)
                    || filesystem
                        .client()
                        .is_directory(path)
                        .await
                        .unwrap_or(false)
            }
            FileOperation::Read { .. } | FileOperation::Write { .. } => {
                path.as_deref().is_some_and(full)
            }
        },
    }
}
