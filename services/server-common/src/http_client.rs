#![allow(clippy::absolute_paths, reason = "fully qualified external types")]
use std::{io, net::IpAddr, time::Duration};

/// # Errors
/// Returns an error if the HTTP client cannot be built.
pub fn verification_client() -> io::Result<reqwest::Client> {
    reqwest::Client::builder()
        .use_rustls_tls()
        .tls_built_in_root_certs(false)
        .tls_built_in_native_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(1))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(io::Error::other)
}

/// Plain HTTP between services is acceptable only on the same host.
#[must_use]
pub fn is_loopback(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_trust_client_does_not_require_setup() {
        crate::http_client::verification_client().expect("system trust verification client");
    }
}
