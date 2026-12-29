//! Caps how many requests each client may make in any minute.
//!
//! Uses the generic cell rate algorithm (<https://brandur.org/rate-limiting>).
//! Counting per calendar minute would let a client send twice the limit around
//! the change of minute.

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
    /// Time in which a client regains one request.
    interval: Duration,
    /// How far ahead of `interval` a client may run.
    tolerance: Duration,
    ip_header: Option<HeaderName>,
    clients: Mutex<Clients>,
}

struct Clients {
    /// When each client will have regained all its requests.
    full_at: HashMap<IpAddr, Instant>,
    swept_at: Instant,
}

impl RateLimit {
    /// Half of `per_minute` may come at once and the other half is regained over
    /// a minute, so no minute can hold more than `per_minute`. Limits of 1 and 2
    /// both allow one request a minute.
    ///
    /// `ip_header` names the header in which a reverse proxy puts the client's
    /// address. Only set it if the proxy overwrites the header, because clients
    /// could otherwise forge it. Without it, the connection's address is used.
    pub fn new(per_minute: NonZeroU32, ip_header: Option<HeaderName>) -> Self {
        let burst = per_minute.get().div_ceil(2);
        // Rounded up: rounding down would let one request too many into a minute.
        let regained = u128::from((per_minute.get() - burst).max(1));
        let nanos = WINDOW.as_nanos().div_ceil(regained);
        let interval = Duration::from_nanos(nanos as u64);
        Self {
            interval,
            tolerance: interval * (burst - 1),
            ip_header,
            clients: Mutex::new(Clients {
                full_at: HashMap::new(),
                swept_at: Instant::now(),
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
        let mut clients = self.clients.lock().unwrap_or_else(PoisonError::into_inner);
        if now.duration_since(clients.swept_at) >= WINDOW {
            // A client with all its requests is the same as an unknown one.
            clients.full_at.retain(|_, full_at| *full_at > now);
            clients.swept_at = now;
        }
        let full_at = clients.full_at.entry(client).or_insert(now);
        let ahead = full_at.saturating_duration_since(now);
        if ahead > self.tolerance {
            return Err(ahead - self.tolerance);
        }
        *full_at = now + ahead + self.interval;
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
            [(RETRY_AFTER, wait.as_secs_f64().ceil().to_string())],
            Json(json!({ "detail": "Too many requests. Try again shortly." })),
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
    fn regains_requests_steadily_and_forgets_idle_clients() {
        // Two at once, then one every 30 seconds.
        let limit = RateLimit::new(NonZeroU32::new(4).unwrap(), None);
        let start = limit.clients.lock().unwrap().swept_at;
        let at = |seconds| start + Duration::from_secs(seconds);
        let (a, b) = (ip("192.0.2.1"), ip("192.0.2.2"));
        assert_eq!(limit.check(a, at(0)), Ok(()));
        assert_eq!(limit.check(a, at(0)), Ok(()));
        assert_eq!(limit.check(a, at(10)), Err(Duration::from_secs(20)));
        assert_eq!(limit.check(b, at(10)), Ok(()));
        assert_eq!(limit.check(a, at(30)), Ok(()));
        assert_eq!(limit.check(a, at(31)), Err(Duration::from_secs(29)));

        assert_eq!(limit.check(b, at(500)), Ok(()));
        assert_eq!(limit.clients.lock().unwrap().full_at.len(), 1);
    }

    #[test]
    fn no_minute_holds_more_than_the_limit() {
        for per_minute in [1, 2, 3, 7, 14, 120] {
            let limit = RateLimit::new(NonZeroU32::new(per_minute).unwrap(), None);
            assert!(limit.interval * (per_minute / 2).max(1) >= WINDOW);
            let start = limit.clients.lock().unwrap().swept_at;
            // Bursts after pauses of different lengths, then constant demand.
            let steps = (0..4_000u64).filter(|s| s % 900 > 300 || s % 7 == 0);
            let allowed: Vec<_> = steps
                .flat_map(|step| [step; 5])
                .map(|step| start + Duration::from_millis(step * 100))
                .filter(|&now| limit.check(ip("192.0.2.1"), now).is_ok())
                .collect();
            let busiest = allowed
                .iter()
                .map(|&from| {
                    let within = |at: &&Instant| **at >= from && **at < from + WINDOW;
                    allowed.iter().filter(within).count()
                })
                .max();
            assert!(
                busiest <= Some(per_minute as usize),
                "{per_minute}: {busiest:?}"
            );
        }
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
