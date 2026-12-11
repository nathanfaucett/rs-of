use std::time::Duration;

use iroh::{EndpointAddr, EndpointId};
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;
use uuid::Uuid;

use super::{MAX_BODY, Nonce, ROUTE, RendezvousError, Request, RoomEndpoint, Setup, transcript};
use crate::EndpointKey;
use crate::admission::sign;

/// Native HTTP client for optional Chain connection hints.
#[derive(Clone, Debug)]
pub struct RendezvousClient {
    http: Client,
    base: Url,
}

impl RendezvousClient {
    /// Accepts HTTPS, or HTTP on explicit loopback for local testing.
    ///
    /// # Errors
    /// Rejects invalid URLs and HTTP client configuration errors.
    pub fn new(base: Url) -> Result<Self, RendezvousError> {
        let loopback = match base.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if (base.scheme() != "https" && !(base.scheme() == "http" && loopback))
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(RendezvousError::Invalid);
        }
        let http = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|_error| RendezvousError::Unavailable)?;
        Ok(Self { http, base })
    }

    /// Gets an expiring address hint for an already known Endpoint.
    /// A missing hint does not mean the Endpoint is offline.
    ///
    /// # Errors
    /// Fails if the response is invalid or the service is unavailable.
    pub async fn lookup(
        &self,
        chain: Uuid,
        endpoint: EndpointId,
    ) -> Result<Option<EndpointAddr>, RendezvousError> {
        let key = RoomEndpoint { chain, endpoint };
        let setup: Option<Setup> = self.json(ROUTE, MAX_BODY, Request::Lookup { key }).await?;
        match setup {
            Some(setup) if setup.valid() => Ok(Some(setup.into_addr(endpoint))),
            Some(_) => Err(RendezvousError::Invalid),
            None => Ok(None),
        }
    }

    async fn request(
        &self,
        route: &str,
        limit: usize,
        request: impl Serialize,
    ) -> Result<reqwest::Response, RendezvousError> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_error| RendezvousError::Invalid)?
            .pop_if_empty()
            .extend(route.split('/'));
        let body = serde_json::to_vec(&request).map_err(|_error| RendezvousError::Invalid)?;
        if body.len() > limit {
            return Err(RendezvousError::Invalid);
        }
        let response = self
            .http
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_error| RendezvousError::Unavailable)?;
        match response.status() {
            status if status.is_success() => Ok(response),
            StatusCode::CONFLICT => Err(RendezvousError::Conflict),
            status if status.is_client_error() => Err(RendezvousError::Invalid),
            _ => Err(RendezvousError::Unavailable),
        }
    }

    async fn json<T: DeserializeOwned>(
        &self,
        route: &str,
        limit: usize,
        request: impl Serialize,
    ) -> Result<T, RendezvousError> {
        let mut response = self.request(route, limit, request).await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_error| RendezvousError::Unavailable)?
        {
            if chunk.len() > limit - bytes.len() {
                return Err(RendezvousError::Invalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_error| RendezvousError::Invalid)
    }

    /// Registers or refreshes the local Endpoint with a one-use signed challenge.
    ///
    /// # Errors
    /// Fails if the address does not match the key or the registration is rejected.
    pub async fn register(
        &self,
        chain: Uuid,
        identity: &EndpointKey,
        addr: EndpointAddr,
    ) -> Result<(), RendezvousError> {
        if *addr.id.as_bytes() != identity.public_key() {
            return Err(RendezvousError::Invalid);
        }
        let key = RoomEndpoint {
            chain,
            endpoint: addr.id,
        };
        let setup = Setup {
            ips: addr
                .ip_addrs()
                .copied()
                .take(super::MAX_ADDRESSES + 1)
                .collect(),
            relays: addr
                .relay_urls()
                .take(super::MAX_ADDRESSES + 1)
                .cloned()
                .collect(),
        };
        if !setup.valid() {
            return Err(RendezvousError::Invalid);
        }
        let nonce: Nonce = self
            .json(ROUTE, MAX_BODY, Request::Challenge { key })
            .await?;
        let signature = sign(identity, &transcript(key, nonce, &setup)).to_vec();
        let response = self
            .request(
                ROUTE,
                MAX_BODY,
                Request::Register {
                    key,
                    nonce,
                    setup,
                    signature,
                },
            )
            .await?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(RendezvousError::Invalid);
        }
        Ok(())
    }
}

#[cfg(feature = "webrtc-native")]
#[path = "webrtc_client.rs"]
mod webrtc;
