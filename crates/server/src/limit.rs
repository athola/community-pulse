//! Caps how many requests each client may make per minute.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

const WINDOW: Duration = Duration::from_secs(60);

pub struct RateLimit {
    per_minute: NonZeroU32,
    ip_header: Option<HeaderName>,
    window: Mutex<Window>,
}

struct Window {
    started: Instant,
    requests: HashMap<IpAddr, u32>,
}

impl RateLimit {
    /// `ip_header` names the header in which a reverse proxy puts the client's
    /// address. Only set it if the proxy overwrites the header, because clients
    /// could otherwise forge it. Without it, the connection's address is used.
    pub fn new(per_minute: NonZeroU32, ip_header: Option<HeaderName>) -> Self {
        Self {
            per_minute,
            ip_header,
            window: Mutex::new(Window {
                started: Instant::now(),
                requests: HashMap::new(),
            }),
        }
    }

    fn client(&self, headers: &HeaderMap, peer: IpAddr) -> IpAddr {
        static WARN_ONCE: Once = Once::new();
        let Some(name) = &self.ip_header else {
            return network(peer);
        };
        let forwarded = headers
            .get(name)
            .and_then(|value| value.to_str().ok()?.trim().parse().ok());
        if forwarded.is_none() {
            WARN_ONCE.call_once(|| {
                tracing::warn!(header = %name, "no client address in header, so clients share a limit");
            });
        }
        network(forwarded.unwrap_or(peer))
    }

    /// Counts a request. If it is over the limit, returns the time to wait.
    fn check(&self, client: IpAddr, now: Instant) -> Result<(), Duration> {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        if now.duration_since(window.started) >= WINDOW {
            // Starting over also forgets old clients, which bounds the memory.
            *window = Window {
                started: now,
                requests: HashMap::new(),
            };
        }
        let wait = WINDOW.saturating_sub(now.duration_since(window.started));
        let requests = window.requests.entry(client).or_default();
        if *requests >= self.per_minute.get() {
            return Err(wait);
        }
        *requests += 1;
        Ok(())
    }
}

/// One IPv6 customer usually holds a whole /64, so it counts as one client.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => Ipv6Addr::from_bits(v6.to_bits() & (u128::MAX << 64)).into(),
        v4 => v4,
    }
}

pub async fn enforce(
    State(limit): State<Arc<RateLimit>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let client = limit.client(request.headers(), peer.ip());
    match limit.check(client, Instant::now()) {
        Ok(()) => next.run(request).await,
        Err(wait) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(RETRY_AFTER, wait.as_secs().max(1).to_string())],
            Json(json!({ "detail": "Too many requests. Try again in a minute." })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn limits_each_client_until_the_window_ends() {
        let limit = RateLimit::new(NonZeroU32::new(2).unwrap(), None);
        let start = limit.window.lock().unwrap().started;
        let (a, b) = (ip("192.0.2.1"), ip("192.0.2.2"));
        assert_eq!(limit.check(a, start), Ok(()));
        assert_eq!(limit.check(a, start), Ok(()));
        let later = start + Duration::from_secs(45);
        assert_eq!(limit.check(a, later), Err(Duration::from_secs(15)));
        assert_eq!(limit.check(b, later), Ok(()));
        assert_eq!(limit.check(a, start + WINDOW), Ok(()));
        assert_eq!(limit.window.lock().unwrap().requests.len(), 1);
    }

    #[test]
    fn groups_addresses_that_belong_to_one_client() {
        assert_eq!(
            network(ip("2001:db8:1:2::1")),
            network(ip("2001:db8:1:2:ff::9"))
        );
        assert_ne!(
            network(ip("2001:db8:1:2::1")),
            network(ip("2001:db8:1:3::1"))
        );
        assert_eq!(network(ip("::ffff:192.0.2.1")), ip("192.0.2.1"));
    }

    #[test]
    fn reads_only_the_configured_header() {
        let peer = ip("10.0.0.1");
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "192.0.2.1".parse().unwrap());
        headers.insert("cf-connecting-ip", "192.0.2.2".parse().unwrap());
        let limit = |header: Option<&'static str>| {
            RateLimit::new(NonZeroU32::MIN, header.map(HeaderName::from_static))
        };
        assert_eq!(limit(None).client(&headers, peer), peer);
        let configured = limit(Some("cf-connecting-ip"));
        assert_eq!(configured.client(&headers, peer), ip("192.0.2.2"));
        headers.insert("cf-connecting-ip", "nonsense".parse().unwrap());
        assert_eq!(configured.client(&headers, peer), peer);
    }
}
