use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::http::HeaderMap;

const FORWARDED_FOR: &str = "x-forwarded-for";
/// Addresses that share this prefix usually belong to one IPv6 subscriber.
const IPV6_CLIENT_PREFIX: u32 = 64;

/// An address range whose `X-Forwarded-For` header is trusted.
#[derive(Clone, Copy)]
pub struct Network {
    address: IpAddr,
    prefix: u32,
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix.parse().ok()?)),
            None => (text, None),
        };
        let address: IpAddr = address.parse().ok()?;
        let bits = if address.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(bits);
        (prefix <= bits).then_some(Self { address, prefix })
    }

    pub fn loopback() -> Vec<Self> {
        vec![
            Self {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                prefix: 8,
            },
            Self {
                address: IpAddr::V6(Ipv6Addr::LOCALHOST),
                prefix: 128,
            },
        ]
    }

    fn contains(self, address: IpAddr) -> bool {
        address.is_ipv4() == self.address.is_ipv4()
            && masked(address, self.prefix) == masked(self.address, self.prefix)
    }
}

fn masked(address: IpAddr, prefix: u32) -> IpAddr {
    match address {
        IpAddr::V4(address) => {
            let mask = u32::MAX.checked_shl(32 - prefix).unwrap_or(0);
            Ipv4Addr::from_bits(address.to_bits() & mask).into()
        }
        IpAddr::V6(address) => {
            let mask = u128::MAX.checked_shl(128 - prefix).unwrap_or(0);
            Ipv6Addr::from_bits(address.to_bits() & mask).into()
        }
    }
}

fn forwarded_address(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    text.parse()
        .ok()
        .or_else(|| text.parse::<SocketAddr>().ok().map(|address| address.ip()))
        .map(|address: IpAddr| address.to_canonical())
}

/// The nearest address that is not a trusted proxy. A client can forge only the entries
/// to the left of the one that the first trusted proxy added.
pub fn client_address(peer: IpAddr, headers: &HeaderMap, trusted: &[Network]) -> IpAddr {
    let is_trusted = |address| trusted.iter().any(|network| network.contains(address));
    let mut client = peer.to_canonical();
    for value in headers.get_all(FORWARDED_FOR).iter().rev() {
        let Ok(value) = value.to_str() else {
            return client;
        };
        for entry in value.rsplit(',') {
            if !is_trusted(client) {
                return client;
            }
            let Some(address) = forwarded_address(entry) else {
                return client;
            };
            client = address;
        }
    }
    client
}

/// Open connections by client, so that one client cannot use the capacity of all.
pub struct Clients {
    limit: usize,
    open: Mutex<HashMap<IpAddr, usize>>,
}

pub struct ClientSlot {
    clients: Arc<Clients>,
    client: IpAddr,
}

impl Clients {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            limit,
            open: Mutex::default(),
        })
    }

    pub fn admit(self: &Arc<Self>, address: IpAddr) -> Option<ClientSlot> {
        let client = match address {
            IpAddr::V4(_) => address,
            IpAddr::V6(_) => masked(address, IPV6_CLIENT_PREFIX),
        };
        let mut open = self.lock();
        let count = open.entry(client).or_default();
        if *count >= self.limit {
            return None;
        }
        *count += 1;
        drop(open);
        Some(ClientSlot {
            clients: Arc::clone(self),
            client,
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for ClientSlot {
    fn drop(&mut self) {
        let mut open = self.clients.lock();
        if let Some(count) = open.get_mut(&self.client) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.client);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use axum::http::HeaderMap;

    use super::{Clients, Network, client_address};

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("test address")
    }

    fn client(peer: &str, forwarded: &[&str], trusted: &[Network]) -> IpAddr {
        let mut headers = HeaderMap::new();
        for value in forwarded {
            headers.append("x-forwarded-for", value.parse().expect("header value"));
        }
        client_address(ip(peer), &headers, trusted)
    }

    #[test]
    fn only_trusted_proxies_name_the_client() {
        let trusted = Network::loopback();
        assert_eq!(client("127.0.0.1", &[], &trusted), ip("127.0.0.1"));
        assert_eq!(
            client("203.0.113.9", &["198.51.100.1"], &trusted),
            ip("203.0.113.9")
        );
        assert_eq!(
            client("127.0.0.1", &["10.9.9.9, 198.51.100.1"], &trusted),
            ip("198.51.100.1")
        );
        assert_eq!(
            client("::1", &["10.9.9.9", "[2001:db8::1]:443"], &trusted),
            ip("2001:db8::1")
        );
        assert_eq!(
            client("127.0.0.1", &["198.51.100.1, unknown"], &trusted),
            ip("127.0.0.1")
        );
        assert_eq!(
            client("::ffff:127.0.0.1", &["198.51.100.1"], &trusted),
            ip("198.51.100.1")
        );

        let chain =
            ["127.0.0.0/8", "172.16.0.0/12"].map(|text| Network::parse(text).expect("range"));
        assert_eq!(
            client("172.18.0.2", &["198.51.100.1, 172.20.0.3"], &chain),
            ip("198.51.100.1")
        );
    }

    #[test]
    fn parses_addresses_and_ranges() {
        assert!(Network::parse("0.0.0.0/0").is_some_and(|all| all.contains(ip("203.0.113.9"))));
        assert!(Network::parse("fd00::/8").is_some_and(|net| net.contains(ip("fd12::1"))));
        assert!(Network::parse("10.0.0.1").is_some_and(|one| !one.contains(ip("10.0.0.2"))));
        for text in ["", "proxy", "10.0.0.0/33", "10.0.0.0/", "::/129"] {
            assert!(Network::parse(text).is_none(), "accepted {text}");
        }
    }

    #[test]
    fn a_client_slot_is_released_and_ipv6_neighbors_share_one() {
        let clients = Clients::new(1);
        let slot = clients.admit(ip("2001:db8::1")).expect("first slot");
        assert!(clients.admit(ip("2001:db8::ffff")).is_none());
        assert!(clients.admit(ip("2001:db8:0:1::1")).is_some());
        drop(slot);
        assert!(clients.admit(ip("2001:db8::ffff")).is_some());
        assert!(clients.lock().is_empty());
    }
}
