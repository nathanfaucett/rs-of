use std::env;
use std::io::{Error, Result};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::http::{HeaderMap, header::AUTHORIZATION};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use subtle::ConstantTimeEq;

use signaling_service::RoomLimits;

use crate::clients::Network;

#[allow(
    missing_debug_implementations,
    reason = "Contains the encoded signaling password"
)]
pub struct UpgradeCredentials {
    authorization: String,
}

impl UpgradeCredentials {
    fn new(username: &str, password: &str) -> Self {
        let encoded = STANDARD.encode(format!("{username}:{password}"));
        Self {
            authorization: format!("Basic {encoded}"),
        }
    }

    pub fn matches(&self, headers: &HeaderMap) -> bool {
        headers.get(AUTHORIZATION).is_some_and(|actual| {
            bool::from(self.authorization.as_bytes().ct_eq(actual.as_bytes()))
        })
    }
}

pub struct Config {
    pub credentials: Option<UpgradeCredentials>,
    pub connections: usize,
    pub connections_per_client: usize,
    pub trusted_proxies: Vec<Network>,
    pub frame: usize,
    pub room_limits: RoomLimits,
    pub heartbeat: Duration,
    pub join_timeout: Duration,
    pub sends: u32,
}

fn invalid(name: &str) -> Error {
    Error::other(format!("invalid {name}"))
}

fn limit(name: &str, default: usize, max: usize) -> Result<usize> {
    match env::var(name) {
        Ok(value) => value
            .parse()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| invalid(name)),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(_) => Err(invalid(name)),
    }
}

fn credentials() -> Result<Option<UpgradeCredentials>> {
    match (env::var("SIGNAL_USERNAME"), env::var("SIGNAL_PASSWORD")) {
        (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent)) => Ok(None),
        (Ok(username), Ok(password)) if !username.is_empty() && !password.is_empty() => {
            Ok(Some(UpgradeCredentials::new(&username, &password)))
        }
        _ => Err(invalid("SIGNAL_USERNAME/SIGNAL_PASSWORD")),
    }
}

fn trusted_proxies() -> Result<Vec<Network>> {
    let name = "SIGNAL_TRUSTED_PROXIES";
    match env::var(name) {
        Ok(value) => value
            .split(',')
            .map(|text| Network::parse(text.trim()).ok_or_else(|| invalid(name)))
            .collect(),
        Err(env::VarError::NotPresent) => Ok(Network::loopback()),
        Err(_) => Err(invalid(name)),
    }
}

pub fn bind_address() -> Result<SocketAddr> {
    let host = match env::var("HOST") {
        Ok(value) => value.parse::<IpAddr>().map_err(|_parse| invalid("HOST"))?,
        Err(env::VarError::NotPresent) => IpAddr::from([127, 0, 0, 1]),
        Err(_) => return Err(invalid("HOST")),
    };
    let port = match env::var("PORT") {
        Ok(value) => value.parse::<u16>().map_err(|_parse| invalid("PORT"))?,
        Err(env::VarError::NotPresent) => 8080,
        Err(_) => return Err(invalid("PORT")),
    };
    Ok(SocketAddr::new(host, port))
}

impl Config {
    pub fn load() -> Result<Self> {
        Ok(Self {
            credentials: credentials()?,
            connections: limit("SIGNAL_CONNECTIONS", 128, 1024)?,
            connections_per_client: limit("SIGNAL_CONNECTIONS_PER_CLIENT", 16, 1024)?,
            trusted_proxies: trusted_proxies()?,
            frame: limit("SIGNAL_FRAME_BYTES", 32_768, 65_536)?,
            room_limits: RoomLimits {
                rooms: limit("SIGNAL_ROOMS", 64, 1024)?,
                metadata: limit("SIGNAL_METADATA_BYTES", 1024, 4096)?,
                payload: limit("SIGNAL_PAYLOAD_BYTES", 16_384, 65_536)?,
                queue: limit("SIGNAL_QUEUE_BYTES", 262_144, 1_048_576)?,
            },
            heartbeat: Duration::from_millis(limit("SIGNAL_HEARTBEAT_MS", 15_000, 120_000)? as u64),
            join_timeout: Duration::from_millis(limit("SIGNAL_JOIN_MS", 5000, 120_000)? as u64),
            sends: u32::try_from(limit("SIGNAL_SENDS_PER_SECOND", 32, 1024)?)
                .expect("send limit fits u32"),
        })
    }
}
