use std::error::Error;
use std::fmt::{self, Display, Formatter};

mod trust;

pub use key::SecretStore;
pub use trust::{FilesystemRegistration, NativeChainPeer, NativeChainTrust};

use crate::ChainError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeChainError {
    TrustUnavailable,
    Transport,
    Chain(ChainError),
}

impl Display for NativeChainError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::TrustUnavailable => f.write_str("local ChainTrust is unavailable"),
            Self::Transport => f.write_str("native Chain transport failed"),
            Self::Chain(error) => error.fmt(f),
        }
    }
}

impl Error for NativeChainError {}

impl From<ChainError> for NativeChainError {
    fn from(error: ChainError) -> Self {
        Self::Chain(error)
    }
}
