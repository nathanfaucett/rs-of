use std::{
    fmt,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use bytes::Bytes;
use futures_core::Stream;
use futures_util::stream::unfold;

use crate::{Error, file_system::is_retired, managed_copy::ManagedCopy};

/// Asynchronous chunk reads of one Content Revision, driven by the content port.
pub struct ReadStream {
    inner: BoxStream,
}

#[cfg(not(target_arch = "wasm32"))]
type BoxStream = Pin<Box<dyn Stream<Item = Result<Bytes, Error>> + Send>>;

#[cfg(target_arch = "wasm32")]
type BoxStream = Pin<Box<dyn Stream<Item = Result<Bytes, Error>>>>;

struct Chunks {
    path: String,
    owner: Arc<ManagedCopy>,
    file_id: uuid::Uuid,
    revision: uuid::Uuid,
    offset: u64,
    chunk_size: usize,
    ended: bool,
}

impl ReadStream {
    pub(crate) fn new(
        path: String,
        file_id: uuid::Uuid,
        revision: uuid::Uuid,
        chunk_size: usize,
        owner: Arc<ManagedCopy>,
    ) -> Result<Self, Error> {
        if chunk_size == 0 {
            return Err(Error::InvalidChunkSize);
        }
        let state = Chunks {
            path,
            owner,
            file_id,
            revision,
            offset: 0,
            chunk_size,
            ended: false,
        };
        Ok(Self {
            inner: Box::pin(unfold(state, |mut state| async move {
                if state.ended {
                    return None;
                }
                let result = async {
                    let access = state.owner.admit().await?;
                    let storage = access.as_ref().ok_or(Error::PermissionDenied)?;
                    let execution = state.owner.execution.lock().await;
                    if is_retired(&storage.client, &state.path).await? {
                        return Err(Error::NotFound);
                    }
                    let result = storage
                        .content
                        .read_range(
                            state.file_id,
                            state.revision,
                            state.offset,
                            u32::try_from(state.chunk_size).unwrap_or(u32::MAX),
                        )
                        .await;
                    drop(execution);
                    drop(access);
                    result
                }
                .await;
                match result {
                    Ok(chunk) if chunk.is_empty() => None,
                    Ok(chunk) => {
                        state.offset += chunk.len() as u64;
                        Some((Ok(chunk), state))
                    }
                    Err(error) => {
                        state.ended = true;
                        Some((Err(error), state))
                    }
                }
            })),
        })
    }
}

impl Stream for ReadStream {
    type Item = Result<Bytes, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

impl fmt::Debug for ReadStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadStream").finish_non_exhaustive()
    }
}
