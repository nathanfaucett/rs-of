use std::io;

use ofdb_sql::SyncTransport;
use ofdb_sql::history::{HistoryPublication, HistoryRevision, MAX_MESSAGE_BYTES};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use uuid::Uuid;

use crate::{ChainError, ChainTransport};

const PREFIX: &[u8] = b"of-chain/sql-replica\x02";
const MAX_CONTROL_BYTES: usize = 128;

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Control {
    Attach(Uuid, u16),
    Start {
        bound: bool,
        pending: Option<HistoryPublication>,
    },
    Resolved(HistoryPublication, bool),
    Routine(bool),
    Pinned(Uuid, HistoryRevision),
    Empty,
    Publish(HistoryPublication),
    Prepared(HistoryPublication),
    Commit(HistoryPublication),
    Published(HistoryPublication),
    Unchanged,
}

pub fn active(approval: &watch::Receiver<()>) -> Result<(), String> {
    approval
        .has_changed()
        .map(|_| ())
        .map_err(|_error| "Chain admission ended".into())
}

pub struct ReplicaWire<'a, T> {
    wire: &'a mut T,
    approval: &'a watch::Receiver<()>,
}

impl<'a, T: ChainTransport> ReplicaWire<'a, T> {
    pub const fn new(wire: &'a mut T, approval: &'a watch::Receiver<()>) -> Self {
        Self { wire, approval }
    }

    pub async fn send_control(&mut self, control: &Control) -> Result<(), ChainError> {
        let mut frame = [0; MAX_CONTROL_BYTES];
        let (prefix, body) = frame.split_at_mut(PREFIX.len());
        prefix.copy_from_slice(PREFIX);
        let length = postcard::to_slice(control, body)
            .map_err(|_error| ChainError::ExchangeFailed)?
            .len();
        self.send(frame[..PREFIX.len() + length].to_vec())
            .await
            .map_err(|_error| ChainError::ExchangeFailed)
    }

    pub async fn control(&mut self) -> Result<Control, ChainError> {
        let frame = self
            .receive()
            .await
            .map_err(|_error| ChainError::ExchangeFailed)?;
        if frame.len() > MAX_CONTROL_BYTES {
            return Err(ChainError::Denied);
        }
        let body = frame.strip_prefix(PREFIX).ok_or(ChainError::Denied)?;
        let (control, rest) =
            postcard::take_from_bytes(body).map_err(|_error| ChainError::Denied)?;
        if !rest.is_empty() {
            return Err(ChainError::Denied);
        }
        Ok(control)
    }

    pub async fn expect(&mut self, control: Control) -> Result<(), ChainError> {
        if self.control().await? != control {
            return Err(ChainError::Denied);
        }
        Ok(())
    }
}

impl<T: ChainTransport> SyncTransport for ReplicaWire<'_, T> {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        active(self.approval).map_err(io::Error::other)?;
        if frame.len() > MAX_MESSAGE_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.wire
            .send(frame)
            .await
            .map_err(|_error| io::ErrorKind::BrokenPipe)?;
        active(self.approval).map_err(io::Error::other)
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        active(self.approval).map_err(io::Error::other)?;
        let frame = self
            .wire
            .receive()
            .await
            .map_err(|_error| io::ErrorKind::UnexpectedEof)?;
        active(self.approval).map_err(io::Error::other)?;
        if frame.len() > MAX_MESSAGE_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(frame)
    }
}
