use std::{
    io::{self, ErrorKind},
    pin::Pin,
};

use iroh::endpoint::{RecvStream, SendStream};
pub use ofdb_sql::history::SyncTransport;
use ofdb_sql::history::{SyncReceiver, SyncSender};

const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
struct DatabaseSender(SendStream);

#[derive(Debug)]
struct DatabaseReceiver(RecvStream);

impl DatabaseSender {
    async fn send_inner(&mut self, frame: Vec<u8>) -> io::Result<()> {
        if frame.len() > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "database sync frame too large",
            ));
        }
        let length = u32::try_from(frame.len()).expect("frame length is bounded to 1 MiB");
        self.0
            .write_all(&length.to_be_bytes())
            .await
            .map_err(io::Error::other)?;
        self.0.write_all(&frame).await.map_err(io::Error::other)
    }
}

impl DatabaseReceiver {
    async fn receive_inner(&mut self) -> io::Result<Vec<u8>> {
        let mut prefix = [0; 4];
        self.0
            .read_exact(&mut prefix)
            .await
            .map_err(io::Error::other)?;
        let length = u32::from_be_bytes(prefix) as usize;
        if length > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "database sync frame too large",
            ));
        }
        let mut frame = vec![0; length];
        self.0
            .read_exact(&mut frame)
            .await
            .map_err(io::Error::other)?;
        Ok(frame)
    }
}

impl SyncSender<io::Error> for DatabaseSender {
    fn send_frame<'a>(
        &'a mut self,
        frame: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>> {
        Box::pin(self.send_inner(frame))
    }
}

impl SyncReceiver<io::Error> for DatabaseReceiver {
    fn receive_frame<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(self.receive_inner())
    }
}

#[derive(Debug)]
pub struct DatabaseTransport {
    send: DatabaseSender,
    recv: DatabaseReceiver,
}

impl DatabaseTransport {
    #[must_use]
    pub const fn new(send: SendStream, recv: RecvStream) -> Self {
        Self {
            send: DatabaseSender(send),
            recv: DatabaseReceiver(recv),
        }
    }
}

impl SyncTransport for DatabaseTransport {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.recv.receive_inner().await
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.send.send_inner(frame).await
    }

    fn split_duplex(
        &mut self,
    ) -> Option<(
        &mut dyn SyncSender<Self::Error>,
        &mut dyn SyncReceiver<Self::Error>,
    )> {
        Some((&mut self.send, &mut self.recv))
    }
}
