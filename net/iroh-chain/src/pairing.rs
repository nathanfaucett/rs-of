use std::{
    io::{Error, ErrorKind},
    sync::Arc,
};

use iroh::{EndpointId, endpoint::Connection};
use noq::SendStream;
use tokio::sync::Mutex;

pub const MAX_PAIRING_PAYLOAD_LENGTH: usize = 4096;

#[derive(Clone, Debug)]
pub struct PairingOffer {
    pub remote_id: EndpointId,
    pub payload: Vec<u8>,
    pub acceptance_generation: u64,
    response: Arc<Response>,
}

#[derive(Debug)]
struct Response {
    stream: Mutex<Option<SendStream>>,
    connection: Connection,
}

impl Drop for Response {
    /// A dropped stream finishes, so the peer could read an empty reply before the connection
    /// closes. Close first, so that the peer always gets an error for an unanswered offer.
    fn drop(&mut self) {
        if self.stream.get_mut().is_some() {
            self.connection.close(0_u32.into(), b"offer not answered");
        }
    }
}

impl PairingOffer {
    #[must_use]
    pub fn new(
        remote_id: EndpointId,
        payload: Vec<u8>,
        response: SendStream,
        connection: Connection,
        acceptance_generation: u64,
    ) -> Self {
        Self {
            remote_id,
            payload,
            acceptance_generation,
            response: Arc::new(Response {
                stream: Mutex::new(Some(response)),
                connection,
            }),
        }
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.response.connection.close_reason().is_some()
    }

    /// Keep the offer alive until the transport closes so a finished reply is not truncated.
    pub async fn closed(&self) {
        self.response.connection.closed().await;
    }

    /// Sends the pairing response and finishes the response stream.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized payload, a completed reply, or a transport failure.
    pub async fn reply(&self, payload: &[u8]) -> Result<(), Error> {
        validate_payload(payload)?;
        let mut response = self.response.stream.lock().await.take().ok_or_else(|| {
            Error::new(
                ErrorKind::BrokenPipe,
                "pairing offer has already been answered",
            )
        })?;
        response.write_all(payload).await.map_err(Error::other)?;
        response.finish().map_err(Error::other)
    }
}

pub type PairingEvent = PairingOffer;

/// Validates the pairing payload size.
///
/// # Errors
///
/// Returns an error when the payload exceeds `MAX_PAIRING_PAYLOAD_LENGTH`.
pub fn validate_payload(payload: &[u8]) -> Result<(), Error> {
    if payload.len() > MAX_PAIRING_PAYLOAD_LENGTH {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "pairing payload is too large",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MAX_PAIRING_PAYLOAD_LENGTH, validate_payload};

    #[test]
    fn limits_pairing_payloads() {
        validate_payload(&[0; MAX_PAIRING_PAYLOAD_LENGTH]).unwrap();
        assert!(validate_payload(&[0; MAX_PAIRING_PAYLOAD_LENGTH + 1]).is_err());
    }
}
