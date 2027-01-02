use std::{
    fmt::{self, Debug},
    pin::Pin,
    task::{Context, Poll},
};

use bytes::Bytes;
use futures_core::Stream;
use futures_util::stream::unfold;
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};

use crate::{Entry, Error, FileClient, FileKind};

/// Asynchronous chunk reads of one Content Revision, read one range at a time.
pub struct ReadStream {
    inner: BoxStream,
}

#[cfg(not(target_arch = "wasm32"))]
type BoxStream = Pin<Box<dyn Stream<Item = Result<Bytes, Error>> + Send>>;

#[cfg(target_arch = "wasm32")]
type BoxStream = Pin<Box<dyn Stream<Item = Result<Bytes, Error>>>>;

struct Chunks<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    client: FileClient<PeerId>,
    entry: Entry<PeerId>,
    offset: u64,
    chunk_size: u32,
    ended: bool,
}

impl ReadStream {
    pub(crate) fn new<PeerId>(
        client: FileClient<PeerId>,
        entry: Entry<PeerId>,
        chunk_size: usize,
    ) -> Result<Self, Error>
    where
        PeerId:
            Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    {
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        if chunk_size == 0 {
            return Err(Error::InvalidChunkSize);
        }
        let state = Chunks {
            client,
            entry,
            offset: 0,
            chunk_size: u32::try_from(chunk_size).unwrap_or(u32::MAX),
            ended: false,
        };
        Ok(Self {
            inner: Box::pin(unfold(state, |mut state| async move {
                if state.ended {
                    return None;
                }
                match state
                    .client
                    .read_opened(&state.entry, state.offset, state.chunk_size)
                    .await
                {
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
