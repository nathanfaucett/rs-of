use std::fmt::Display;

use ofdb_sql::SyncRole;
use platform::timeout;

use crate::admission::{authenticate, verifying_key};
use crate::{ChainError, ChainPeer, ChainTransport, EndpointPublicKey};

use super::SESSION_TIMEOUT;

impl ChainPeer {
    /// Runs a bounded browser exchange after mutual admission and exact attachment.
    ///
    /// # Errors
    /// Rejects a denied peer, failed attachment, or failed exchange.
    pub async fn with_browser_filesystem<T, F, Fut>(
        &self,
        remote: EndpointPublicKey,
        mut wire: T,
        claim: [u8; 19],
        work: F,
    ) -> Result<(), ChainError>
    where
        T: ChainTransport,
        T::Error: Display + platform::MaybeSend,
        F: FnOnce(T, SyncRole) -> Fut,
        Fut: Future<Output = Result<(), ChainError>>,
    {
        let mut approval = self.approval(remote)?;
        let key = verifying_key(remote)?;
        let role = self.role(remote);
        let exchange = async {
            authenticate(&mut wire, role, self.chain, &self.protocol, &self.key, &key).await?;
            wire.send(claim.to_vec())
                .await
                .map_err(|_| ChainError::ExchangeFailed)?;
            if wire
                .receive()
                .await
                .map_err(|_| ChainError::ExchangeFailed)?
                != claim
            {
                return Err(ChainError::Denied);
            }
            work(wire, role).await
        };
        tokio::select! {
            biased;
            _ = approval.changed() => Err(ChainError::Denied),
            result = timeout(SESSION_TIMEOUT, exchange) => result.unwrap_or(Err(ChainError::Denied)),
        }
    }
}
