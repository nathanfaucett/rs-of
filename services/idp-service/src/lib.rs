#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![allow(unused_imports, reason = "used in no_std builds")]
// Clippy lints that are difficult to fix in this crate
#![allow(
    clippy::missing_errors_doc,
    reason = "Many public functions return Result; adding # Errors sections would be verbose"
)]
#![allow(
    clippy::large_futures,
    reason = "Async functions with complex state machines are common; Box::pin adds complexity"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "Functions with expect() calls are intentional for validated preconditions"
)]
#![allow(
    clippy::too_many_lines,
    reason = "Some functions are complex by design; refactoring would reduce clarity"
)]
#![allow(
    clippy::manual_let_else,
    reason = "Pattern matching is clearer than let...else in some cases"
)]
#![allow(
    clippy::map_err_ignore,
    reason = "Error context is added at higher levels; some errors are intentionally discarded"
)]
#![allow(
    clippy::clone_on_ref_ptr,
    reason = "Arc::clone is explicit but .clone() is idiomatic in some contexts"
)]
#![allow(
    clippy::absolute_paths,
    reason = "Absolute paths are used for clarity in some test and independent modules"
)]
#![allow(
    missing_debug_implementations,
    reason = "Some types intentionally don't implement Debug for security/privacy"
)]
#![allow(
    clippy::struct_excessive_bools,
    reason = "Multiple boolean flags are needed for configuration"
)]
#![allow(
    clippy::redundant_clone,
    reason = "Explicit clones clarify ownership in some cases"
)]
#![allow(
    clippy::unused_self,
    reason = "Methods may not use self but are part of a trait interface"
)]
#![allow(
    clippy::must_use_candidate,
    reason = "Return values are intentionally ignored in some builder patterns"
)]
#![allow(
    let_underscore_drop,
    reason = "Temporary drops are intentional for RAII guards"
)]
#![allow(
    clippy::field_reassign_with_default,
    reason = "Field order in struct constructors may differ for readability"
)]
#![allow(
    clippy::clone_on_copy,
    reason = "Clone on Copy types is explicit but sometimes used for clarity"
)]
#![allow(
    clippy::identity_op,
    reason = "Explicit bit operations improve readability"
)]
#![allow(
    clippy::let_underscore_must_use,
    reason = "Must-use values are intentionally ignored"
)]

extern crate alloc;

extern crate self as idp_service;

// Shorter namespace aliases for use within this crate
#[cfg(feature = "std")]
pub use of_model as model;
#[cfg(feature = "ofdb")]
pub use ofdb_kv as db_kv;
#[cfg(feature = "ofdb")]
pub use ofdb_sql as db_sql;

pub mod oauth2;
#[cfg(feature = "ofdb")]
pub mod ofdb;
pub mod repo;
pub mod security_sync;
#[cfg(feature = "std")]
pub mod setup_credentials;

pub mod password_config;
pub mod util;

// Re-export commonly used types at crate root
pub use oauth2::AuthorizationServerMetadata;
pub use oauth2::ClientPrincipal;
pub use oauth2::Jwks;
pub use oauth2::NodeSignerBinding;
pub use oauth2::OAuth2Config;
pub use oauth2::OAuth2Service;
pub use oauth2::Principal;
pub use oauth2::UserPrincipal;
pub use password_config::PasswordConfig;
pub use repo::ApplicationRepo;
pub use repo::ClientRepo;
pub use repo::KeyRepo;
pub use repo::KeyService;
pub use repo::OAuth2AuthorizationCodeRepo;
pub use repo::OAuth2RefreshTokenRepo;
pub use repo::OAuth2UserConsentRepo;
#[cfg(feature = "std")]
pub use repo::PrivateKeyKeyringRepo;
pub use repo::PrivateKeyRepo;
pub use repo::RepoError;
pub use repo::RepoResult;
pub use repo::UserRepo;
pub use security_sync::PUBLIC_IDENTITY_POLICY_TABLES;

#[cfg(feature = "ofdb")]
mod idp_history;
#[cfg(feature = "ofdb")]
pub use idp_history::IdpHistory;
pub use util::{encrypt_password, generate_random_string};
