//! The client's IP for rate limits, without trusting what a client can type.
//!
//! The API is only reachable through Caddy on the private Docker network (no
//! published port), and Caddy replaces X-Forwarded-For from untrusted clients
//! with their address. So X-Forwarded-For counts only when the direct peer is
//! that proxy (a loopback or private address), and then only its right-most
//! entry, the one the proxy added. Anyone else is keyed on their own address.

use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request};
use std::net::{IpAddr, SocketAddr};
use tower_governor::{key_extractor::KeyExtractor, GovernorError};

/// A peer on loopback or a private network: Caddy, in our deployment.
fn is_proxy(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.is_loopback() || v4.is_private(),
            None => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

/// The address to key on, given the direct peer and the request headers.
pub fn client_ip(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    if !is_proxy(peer) {
        return peer;
    }
    // The last X-Forwarded-For header's last entry. If it doesn't parse, fall
    // back to the peer rather than to an earlier entry a client could have set.
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.rsplit(',').next())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(peer)
}

/// tower_governor key: `client_ip` of the connection's peer. Needs the app
/// served with `into_make_service_with_connect_info::<SocketAddr>()`.
#[derive(Clone, Copy)]
pub struct ProxyAwareIp;

impl KeyExtractor for ProxyAwareIp {
    type Key = IpAddr;

    fn extract<T>(&self, req: &Request<T>) -> Result<IpAddr, GovernorError> {
        let peer = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
            .ok_or(GovernorError::UnableToExtractKey)?;
        Ok(client_ip(peer, req.headers()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xff(values: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in values {
            h.append("x-forwarded-for", v.parse().unwrap());
        }
        h
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn behind_the_proxy_the_right_most_entry_counts() {
        // A client sends a fake header; Caddy (on the Docker network) appends
        // the real address. Only the real one is used.
        let h = xff(&["1.2.3.4, 203.0.113.9"]);
        assert_eq!(client_ip(ip("172.18.0.3"), &h), ip("203.0.113.9"));
        assert_eq!(client_ip(ip("127.0.0.1"), &h), ip("203.0.113.9"));
        assert_eq!(client_ip(ip("::ffff:172.18.0.3"), &h), ip("203.0.113.9"));
        // Several headers: the last one is the proxy's.
        assert_eq!(client_ip(ip("10.0.0.2"), &xff(&["1.2.3.4", "198.51.100.7"])), ip("198.51.100.7"));
        // Nothing usable: the peer itself, never an earlier entry.
        assert_eq!(client_ip(ip("10.0.0.2"), &xff(&["1.2.3.4, junk"])), ip("10.0.0.2"));
        assert_eq!(client_ip(ip("10.0.0.2"), &HeaderMap::new()), ip("10.0.0.2"));
    }

    #[test]
    fn a_direct_client_cant_pick_its_own_key() {
        let h = xff(&["1.2.3.4"]);
        assert_eq!(client_ip(ip("203.0.113.9"), &h), ip("203.0.113.9"));
        assert_eq!(client_ip(ip("2001:db8::1"), &h), ip("2001:db8::1"));
    }

    #[test]
    fn the_limiter_key_uses_the_connection_peer() {
        let mut req = Request::new(());
        req.headers_mut().insert("x-forwarded-for", "1.2.3.4".parse().unwrap());
        assert!(ProxyAwareIp.extract(&req).is_err(), "no peer, no key");
        req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 9], 5000))));
        assert_eq!(ProxyAwareIp.extract(&req).unwrap(), ip("203.0.113.9"));
    }
}
