use std::io::{self, ErrorKind};

use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use ofdb_sql::history::MAX_MESSAGE_BYTES;
use tokio::sync::watch;

use super::{NativeChainError, Protocol, kv, transport};
use crate::{ChainTransport, SyncTransport};

const CLOSED: VarInt = VarInt::from_u32(0);

pub struct SessionConnection(pub Connection);

impl Drop for SessionConnection {
    fn drop(&mut self) {
        self.0.close(CLOSED, b"Chain session closed");
    }
}

#[derive(Debug)]
pub struct Wire {
    send: SendStream,
    recv: RecvStream,
    binding: [u8; 32],
    max_frame: usize,
    remaining: usize,
    approval: watch::Receiver<()>,
}

impl Wire {
    pub fn new(
        connection: &Connection,
        send: SendStream,
        recv: RecvStream,
        approval: watch::Receiver<()>,
        protocol: Protocol,
    ) -> Result<Self, NativeChainError> {
        let mut binding = [0; 32];
        let (label, max_frame, remaining): (&[u8], _, _) = match protocol {
            Protocol::Sql => (b"EXPORTER-of-chain-sql-v1", MAX_MESSAGE_BYTES, usize::MAX),
            Protocol::Kv => (
                b"EXPORTER-of-chain-kv-v1",
                kv::max_frame(),
                kv::MAX_SESSION_BYTES,
            ),
        };
        connection
            .export_keying_material(&mut binding, label, b"")
            .map_err(transport)?;
        Ok(Self {
            send,
            recv,
            binding,
            max_frame,
            remaining,
            approval,
        })
    }

    pub fn into_streams(self) -> (SendStream, RecvStream) {
        (self.send, self.recv)
    }

    pub async fn finish(&mut self) -> Result<(), NativeChainError> {
        self.check().map_err(transport)?;
        self.send.finish().map_err(transport)?;
        if self.recv.read(&mut [0]).await.map_err(transport)?.is_some()
            || self.send.stopped().await.map_err(transport)?.is_some()
        {
            return Err(NativeChainError::Transport);
        }
        Ok(())
    }

    fn charge(&mut self, len: usize) -> io::Result<()> {
        if len > self.max_frame {
            return Err(ErrorKind::InvalidData.into());
        }
        self.remaining = self
            .remaining
            .checked_sub(len + 4)
            .ok_or(ErrorKind::InvalidData)?;
        Ok(())
    }

    fn check(&self) -> io::Result<()> {
        self.approval
            .has_changed()
            .map_err(|_error| ErrorKind::PermissionDenied)?;
        Ok(())
    }
}

impl SyncTransport for Wire {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.check()?;
        self.charge(frame.len())?;
        let len = u32::try_from(frame.len()).expect("Chain frame limit fits u32");
        self.send
            .write_all(&len.to_be_bytes())
            .await
            .map_err(io::Error::other)?;
        self.check()?;
        self.send
            .write_all(&frame)
            .await
            .map_err(io::Error::other)?;
        self.check()
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.check()?;
        let mut prefix = [0; 4];
        self.recv
            .read_exact(&mut prefix)
            .await
            .map_err(io::Error::other)?;
        self.check()?;
        let len = u32::from_be_bytes(prefix) as usize;
        self.charge(len)?;
        let mut frame = vec![0; len];
        self.recv
            .read_exact(&mut frame)
            .await
            .map_err(io::Error::other)?;
        self.check()?;
        Ok(frame)
    }
}

impl ChainTransport for Wire {
    fn channel_binding(&self) -> [u8; 32] {
        self.binding
    }
}
