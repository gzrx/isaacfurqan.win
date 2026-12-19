//! A rate limit per visitor: every IP address gets a bucket of tokens.
//!
//! Each request takes one token. Tokens drip back in at a steady rate, up to a
//! full bucket. Someone clicking around never runs out. A script hammering the
//! site empties its bucket and gets "429 Too Many Requests" until tokens drip
//! back. This is the classic "token bucket".
//!
//! Cloudflare, in front of the site, stops most floods before they reach us.
//! This is the second line of defence, for whatever gets through.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
// Tokio's `Instant` rather than the standard library's: it follows Tokio's
// clock, which tests can pause and move forward.
use tokio::time::Instant;
use tracing::warn;

/// How many requests a visitor can make in a quick burst: a full bucket.
/// A page view is one to three requests (page, stylesheet, icon).
pub const BURST: u32 = 20;

/// How many tokens drip back per second: the steady rate a visitor can keep up.
const REFILL_PER_SECOND: f64 = 2.0;

/// One visitor's bucket.
struct Bucket {
    /// Tokens left. Fractions count: at 2 per second, half a second after the
    /// bucket ran dry there's 1.0 token again.
    tokens: f64,
    /// When `tokens` was last brought up to date.
    updated: Instant,
}

/// Every visitor's bucket, shared by all requests.
///
/// - `HashMap<IpAddr, Bucket>`: one bucket per IP address.
/// - `Mutex`: requests run at the same time, on several threads. A mutex lets
///   only one of them use the map at a time; the others wait their turn.
/// - `Arc`: shared ownership. Cloning a `RateLimiter` copies only a pointer,
///   so every clone (the middleware's, the cleanup task's) sees the same map.
#[derive(Clone, Default)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<IpAddr, Bucket>>>,
}

impl RateLimiter {
    /// Takes a token from `ip`'s bucket. Returns `true` if there was one, so
    /// the request may go ahead.
    pub fn allow(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut buckets = self.lock();
        // A visitor we haven't seen (or have forgotten) starts with a full bucket.
        let bucket = buckets.entry(ip).or_insert(Bucket {
            tokens: f64::from(BURST),
            updated: now,
        });

        // Add the tokens that dripped in since last time, up to a full bucket.
        let seconds = now.duration_since(bucket.updated).as_secs_f64();
        bucket.tokens = (bucket.tokens + seconds * REFILL_PER_SECOND).min(f64::from(BURST));
        bucket.updated = now;

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// Forgets visitors whose bucket has had time to fill up again.
    ///
    /// A full bucket is exactly what a new visitor gets, so forgetting it
    /// changes nothing. It just keeps the map from growing with every address
    /// that ever visited.
    fn forget_full_buckets(&self) {
        let now = Instant::now();
        let time_to_fill = Duration::from_secs_f64(f64::from(BURST) / REFILL_PER_SECOND);
        self.lock()
            .retain(|_ip, bucket| now.duration_since(bucket.updated) < time_to_fill);
    }

    /// Forgets full buckets once a minute, forever. `main` runs it in the
    /// background with `tokio::spawn`.
    ///
    /// It takes `self` (not `&self`): the background task needs its own
    /// `RateLimiter` to keep, which is why `main` hands it a clone.
    pub async fn forget_idle_visitors(self) {
        let mut every_minute = tokio::time::interval(Duration::from_secs(60));
        loop {
            every_minute.tick().await;
            self.forget_full_buckets();
        }
    }

    /// Waits for our turn at the map, then gives access to it until the
    /// returned guard is dropped (at the end of the caller's statement or block).
    ///
    /// If a thread panicked while holding the lock, the mutex is "poisoned",
    /// and `lock()` returns an error from then on. Our map stays usable (at
    /// worst one bucket is a token off), so we take it anyway rather than fail
    /// every later request.
    fn lock(&self) -> MutexGuard<'_, HashMap<IpAddr, Bucket>> {
        self.buckets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Middleware: lets the request through if its visitor has a token left,
/// otherwise answers 429 without running the route at all.
///
/// `State(limiter)` is an *extractor*: axum hands us the `RateLimiter` given
/// to `from_fn_with_state` in layers.rs. `next.run(request)` passes the
/// request on to the next layer and, in the end, the route.
pub async fn limit(State(limiter): State<RateLimiter>, request: Request, next: Next) -> Response {
    let ip = peer_ip(&request);
    if limiter.allow(ip) {
        next.run(request).await
    } else {
        // `%ip` records the address in the log line, written with `Display`
        // (the way `{}` in `format!` writes it).
        warn!(%ip, "rate limited");
        (
            StatusCode::TOO_MANY_REQUESTS,
            // "Try again in 1 second": by then a token has dripped back.
            [(header::RETRY_AFTER, "1")],
            "Too many requests. Please wait a moment and try again.",
        )
            .into_response()
    }
}

/// The IP address of whatever opened the connection.
///
/// `main` serves the app with `into_make_service_with_connect_info`, which
/// attaches each connection's address to its requests as `ConnectInfo`. Tests
/// that send requests straight into the router have no connection, so they all
/// share the "unspecified" address, 0.0.0.0.
fn peer_ip(request: &Request) -> IpAddr {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Addresses from 203.0.113.0/24, a range reserved for documentation.
    const VISITOR: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));
    const OTHER_VISITOR: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 8));

    // `start_paused`: the clock only moves when the test moves it with
    // `advance`, so the timings below are exact.
    #[tokio::test(start_paused = true)]
    async fn a_visitor_gets_a_burst_then_must_wait() {
        let limiter = RateLimiter::default();
        for _ in 0..BURST {
            assert!(limiter.allow(VISITOR));
        }
        assert!(!limiter.allow(VISITOR), "one more than BURST is refused");

        // At 2 tokens a second, one token drips back in half a second.
        tokio::time::advance(Duration::from_millis(500)).await;
        assert!(limiter.allow(VISITOR));
        assert!(!limiter.allow(VISITOR));
    }

    #[tokio::test(start_paused = true)]
    async fn each_visitor_has_their_own_bucket() {
        let limiter = RateLimiter::default();
        for _ in 0..BURST {
            limiter.allow(VISITOR);
        }
        assert!(!limiter.allow(VISITOR));
        assert!(limiter.allow(OTHER_VISITOR));
    }

    #[tokio::test(start_paused = true)]
    async fn only_full_buckets_are_forgotten() {
        let limiter = RateLimiter::default();
        limiter.allow(VISITOR);
        // 10 s is long enough for VISITOR's bucket to fill up again.
        tokio::time::advance(Duration::from_secs(10)).await;
        limiter.allow(OTHER_VISITOR);

        limiter.forget_full_buckets();
        let buckets = limiter.lock();
        assert!(!buckets.contains_key(&VISITOR));
        assert!(buckets.contains_key(&OTHER_VISITOR));
    }
}
