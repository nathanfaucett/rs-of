use core::error::Error;

use tokio::sync::{broadcast, mpsc};

use ofdb_platform::MaybeSend;

use crate::{FileHandle, FileHandleId, FileOperation, FileResponse, OpenRequest};
use uuid::Uuid;

pub type SessionResponse<PeerId> = mpsc::Sender<FileResponse<PeerId>>;
pub type SessionRequest<PeerId> = (PeerId, FileOperation, SessionResponse<PeerId>);

pub trait FileSessionService<PeerId> {
    type Error: Error + 'static;

    fn peers(&self) -> Vec<PeerId>;

    type Handle: FileHandle<PeerId, Error = Self::Error> + MaybeSend;

    fn open(
        &self,
        peer: PeerId,
        request: OpenRequest,
    ) -> impl Future<Output = Result<Self::Handle, Self::Error>> + MaybeSend;

    fn subscribe_file_sessions(&self) -> broadcast::Receiver<SessionRequest<PeerId>>;

    fn allocate_handle(&self, _: &PeerId, _: &OpenRequest) -> FileHandleId {
        FileHandleId(Uuid::now_v7())
    }
}
