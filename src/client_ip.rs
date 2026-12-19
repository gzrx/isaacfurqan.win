//! Who is the visitor? Their IP address, for the rate limit.
//!
//! On the server, every request arrives through the Cloudflare tunnel: the
//! connection comes from cloudflared on the same machine, so its address is
//! always 127.0.0.1. Keying the rate limit on that would put the whole world
//! in one bucket. Cloudflare puts the visitor's real address in the
//! `CF-Connecting-IP` header, so we use that when it's there.
//!
//! **Why we may trust that header:** a visitor can send a fake
//! `CF-Connecting-IP`, but Cloudflare overwrites it with the real address
//! before the request enters the tunnel. And the app listens on 127.0.0.1
//! only, so the tunnel is the only way in. If the app were ever reachable
//! directly, anyone could pick their own address and dodge the limit, so it
//! must stay on loopback.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    extract::{ConnectInfo, Request},
    http::HeaderMap,
};

/// The header in which Cloudflare passes on the visitor's address.
const CF_CONNECTING_IP: &str = "cf-connecting-ip";

/// The visitor's IP address: from Cloudflare's header if there is a valid one,
/// otherwise the connection's address (`cargo run` on the laptop, where
/// there's no Cloudflare).
///
/// Tests that send requests straight into the router have neither, so they all
/// share the "unspecified" address, 0.0.0.0.
pub fn client_ip(request: &Request) -> IpAddr {
    // `or_else`: if the first `Option` is `None`, try the next one.
    from_cloudflare(request.headers())
        .or_else(|| connection_ip(request))
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The address in the `CF-Connecting-IP` header, if there is one and it's a
/// valid IPv4 or IPv6 address.
///
/// `?` works on `Option` as it does on `Result`: on `None`, return `None`
/// from this function right away. `.ok()` turns a `Result` into an `Option`,
/// dropping the error, which we don't need: a broken header is simply ignored.
fn from_cloudflare(headers: &HeaderMap) -> Option<IpAddr> {
    let value = headers.get(CF_CONNECTING_IP)?;
    let text = value.to_str().ok()?;
    text.trim().parse().ok()
}

/// The address of whatever opened the connection, if the request came over
/// one. `main` serves the app with `into_make_service_with_connect_info`,
/// which attaches it to every request as `ConnectInfo`.
fn connection_ip(request: &Request) -> Option<IpAddr> {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    /// A request with an optional `CF-Connecting-IP` header and an optional
    /// connection address.
    fn request(header: Option<&str>, connection: Option<&str>) -> Request {
        let mut builder = Request::get("/");
        // `if let Some(x) = ...`: run this block only when there is a value.
        if let Some(value) = header {
            builder = builder.header(CF_CONNECTING_IP, value);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        if let Some(addr) = connection {
            let addr: SocketAddr = addr.parse().unwrap();
            request.extensions_mut().insert(ConnectInfo(addr));
        }
        request
    }

    // Addresses from ranges reserved for documentation.
    #[test]
    fn cloudflare_header_wins_over_the_connection() {
        let request = request(Some("198.51.100.4"), Some("127.0.0.1:50000"));
        assert_eq!(client_ip(&request).to_string(), "198.51.100.4");
    }

    #[test]
    fn ipv6_addresses_work_too() {
        let request = request(Some("2001:db8::1"), Some("127.0.0.1:50000"));
        assert_eq!(client_ip(&request).to_string(), "2001:db8::1");
    }

    #[test]
    fn without_the_header_the_connection_address_is_used() {
        let request = request(None, Some("127.0.0.1:50000"));
        assert_eq!(client_ip(&request).to_string(), "127.0.0.1");
    }

    #[test]
    fn a_broken_header_is_ignored() {
        for junk in ["not an address", "", "198.51.100.4, 198.51.100.5"] {
            let request = request(Some(junk), Some("127.0.0.1:50000"));
            assert_eq!(
                client_ip(&request).to_string(),
                "127.0.0.1",
                "header: {junk:?}"
            );
        }
    }

    #[test]
    fn with_neither_it_is_unspecified() {
        let request = request(None, None);
        assert_eq!(client_ip(&request).to_string(), "0.0.0.0");
    }
}
