use std::fmt::Display;
use std::future::ready;

use ofdb_kv::{Database, SyncConfig, SyncRole, SyncTransport, history::VERSION};
use tokio::sync::watch;
use uuid::Uuid;

use crate::{ChainError, ChainTransport};

const ATTACHMENT: &[u8] = b"of-chain/kv\x01";

pub fn attachment(id: Uuid) -> Vec<u8> {
    let mut frame = ATTACHMENT.to_vec();
    frame.push(VERSION);
    frame.extend_from_slice(id.as_bytes());
    frame
}

pub fn parse_attachment(frame: &[u8]) -> Result<Uuid, ChainError> {
    let Some((&VERSION, id)) = frame.strip_prefix(ATTACHMENT).and_then(<[u8]>::split_first) else {
        return Err(ChainError::Denied);
    };
    Uuid::from_slice(id).map_err(|_error| ChainError::Denied)
}

pub fn check(approval: &watch::Receiver<()>) -> Result<(), ChainError> {
    approval
        .has_changed()
        .map(|_| ())
        .map_err(|_error| ChainError::Denied)
}

pub async fn exchange<T: ChainTransport>(
    database: &Database,
    wire: &mut T,
    role: SyncRole,
    approval: &watch::Receiver<()>,
) -> Result<(), ChainError>
where
    T::Error: Display + platform::MaybeSend,
{
    check(approval)?;
    Box::pin(
        database.exchange_history(&mut Frames(wire), role, SyncConfig::default(), || {
            ready(check(approval).map_err(|error| error.to_string()))
        }),
    )
    .await
    .map_err(|_error| ChainError::ExchangeFailed)
}

struct Frames<'a, T>(&'a mut T);

impl<T: ChainTransport> SyncTransport for Frames<'_, T> {
    type Error = T::Error;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
        self.0.send(frame).await
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        self.0.receive().await
    }
}
