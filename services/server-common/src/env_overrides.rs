use std::{env, io};

/// Advertised public base URL from the environment.
///
/// `PUBLIC_BASE_URL` wins; `PORTLESS_URL` remains as a fallback for the local
/// dev proxy. This value only overrides the advertised origin, never the
/// listener address.
#[must_use]
pub fn public_base_url() -> Option<String> {
    env::var("PUBLIC_BASE_URL")
        .ok()
        .or_else(|| env::var("PORTLESS_URL").ok())
}

/// Port from `PORT`, if set.
///
/// # Errors
/// Returns an invalid-input error when `PORT` is set but is not a valid port.
pub fn port_override() -> io::Result<Option<u16>> {
    match env::var("PORT") {
        Ok(value) => value.parse().map(Some).map_err(|_error| {
            io::Error::new(io::ErrorKind::InvalidInput, "PORT must be a valid TCP port")
        }),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PORT must be readable",
        )),
    }
}
