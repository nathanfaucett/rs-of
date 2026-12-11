use std::time::Duration;

use platform::{sleep, timeout};

use super::{ChainPeer, Session};
use crate::rendezvous::{RendezvousClient, RendezvousError, WebRtcDescriptions};
use crate::webrtc::{IceConfig, NativeWebRtc};
use crate::{ChainError, EndpointPublicKey, Uuid};

const SIGNAL_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(200);

impl ChainPeer {
    /// Runs one native rendezvous negotiation and SQL exchange. The lower key
    /// offers. The higher key waits for an unanswered offer. Both callers
    /// choose and register the exact local store independently.
    ///
    /// A published attempt remains in rendezvous until expiry. If it conflicts
    /// with a fresh attempt, retry later. No history passes through rendezvous.
    ///
    /// # Errors
    /// Returns `Busy` for overlapping work with the same Endpoint or a live
    /// conflicting hint, `Denied` for inactive approval, and an exchange error
    /// for timeout, setup, or history failure.
    pub async fn synchronize_webrtc_sql(
        &self,
        client: &RendezvousClient,
        remote: EndpointPublicKey,
        store: Uuid,
        ice: IceConfig,
    ) -> Result<(), ChainError> {
        let mut approval = self.approval(remote)?;
        self.require_sql(store)?;
        let _attempt = Session::acquire(&self.webrtc_attempts, remote)?;
        let exchange = async {
            let (session, answer) =
                timeout(SIGNAL_TIMEOUT, self.negotiate_webrtc(client, remote, ice))
                    .await
                    .map_err(|_error| ChainError::ExchangeFailed)??;
            session.synchronize(self, remote, store, answer).await
        };
        tokio::select! {
            biased;
            _ = approval.changed() => Err(ChainError::Denied),
            result = exchange => result,
        }
    }

    async fn negotiate_webrtc(
        &self,
        client: &RendezvousClient,
        remote: EndpointPublicKey,
        ice: IceConfig,
    ) -> Result<(NativeWebRtc, Option<String>), ChainError> {
        if self.public_key() < remote {
            let attempt = Uuid::new_v4();
            let (session, offer) = NativeWebRtc::offer(ice)
                .await
                .map_err(|_error| ChainError::ExchangeFailed)?;
            client
                .publish_webrtc(self, remote, attempt, offer)
                .await
                .map_err(signal_error)?;
            let answer = wait_hint(client, self, remote, |hint| {
                hint.filter(|hint| hint.attempt == attempt)
                    .and_then(|hint| hint.answer)
            })
            .await?;
            Ok((session, Some(answer)))
        } else {
            let hint = wait_hint(client, self, remote, |hint| {
                hint.filter(|hint| hint.answer.is_none())
            })
            .await?;
            let (session, answer) = NativeWebRtc::answer(ice, hint.offer)
                .await
                .map_err(|_error| ChainError::ExchangeFailed)?;
            client
                .publish_webrtc(self, remote, hint.attempt, answer)
                .await
                .map_err(signal_error)?;
            Ok((session, None))
        }
    }
}

async fn wait_hint<T>(
    client: &RendezvousClient,
    local: &ChainPeer,
    remote: EndpointPublicKey,
    mut select: impl FnMut(Option<WebRtcDescriptions>) -> Option<T>,
) -> Result<T, ChainError> {
    loop {
        let hint = client
            .lookup_webrtc(local, remote)
            .await
            .map_err(signal_error)?;
        if let Some(value) = select(hint) {
            return Ok(value);
        }
        sleep(POLL_INTERVAL).await;
    }
}

const fn signal_error(error: RendezvousError) -> ChainError {
    match error {
        RendezvousError::Conflict => ChainError::Busy,
        RendezvousError::Invalid | RendezvousError::Unavailable => ChainError::ExchangeFailed,
    }
}
