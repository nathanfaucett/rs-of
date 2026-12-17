use std::env;
use std::io::{Error, Result};
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{HeaderMap, header::AUTHORIZATION};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use subtle::ConstantTimeEq;

use signaling_service::RoomLimits;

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

pub fn bind_address() -> Result<SocketAddr> {
    match env::var("SIGNAL_BIND") {
        Ok(value) => value.parse().map_err(|_parse| invalid("SIGNAL_BIND")),
        Err(env::VarError::NotPresent) => match env::var("PORT") {
            Ok(value) => value
                .parse()
                .map(|port| SocketAddr::from(([0, 0, 0, 0], port)))
                .map_err(|_parse| invalid("PORT")),
            Err(env::VarError::NotPresent) => Ok(SocketAddr::from(([127, 0, 0, 1], 8080))),
            Err(_) => Err(invalid("PORT")),
        },
        Err(_) => Err(invalid("SIGNAL_BIND")),
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        Ok(Self {
            credentials: credentials()?,
            connections: limit("SIGNAL_CONNECTIONS", 128, 1024)?,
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
