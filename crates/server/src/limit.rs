//! Caps how many requests each client may make in any minute.
//!
//! Uses the generic cell rate algorithm (<https://brandur.org/rate-limiting>).
//! Counting per calendar minute would let a client send twice the limit around
//! the change of minute.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::problem::Problem;

const WINDOW: Duration = Duration::from_secs(60);
/// Time between two messages of one kind, so that a client cannot fill the log.
const LOG_EVERY: Duration = Duration::from_secs(10 * 60);

pub struct RateLimit {
    /// Time in which a client regains one request.
    interval: Duration,
    /// How far ahead of `interval` a client may run.
    tolerance: Duration,
    ip_header: Option<HeaderName>,
    clients: Mutex<Clients>,
    bad_header: Occasionally,
    refused: Occasionally,
}

/// Is due at first, and then again once [`LOG_EVERY`] has passed.
#[derive(Default)]
struct Occasionally(Mutex<Option<Instant>>);

impl Occasionally {
    fn is_due(&self, now: Instant) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|last| now.duration_since(last) >= LOG_EVERY);
        if due {
            *last = Some(now);
        }
        due
    }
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
    /// address, and nothing else: a list of addresses or one with a port is not
    /// read. Clients without a readable address share the limit of the proxy.
    /// Only set it if the proxy overwrites the header, because clients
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
            bad_header: Occasionally::default(),
            refused: Occasionally::default(),
        }
    }

    fn client(&self, headers: &HeaderMap, peer: IpAddr, now: Instant) -> IpAddr {
        let Some(name) = &self.ip_header else {
            return network(peer);
        };
        let value = headers.get(name);
        let forwarded = value.and_then(|value| value.to_str().ok()?.trim().parse().ok());
        if forwarded.is_none() && self.bad_header.is_due(now) {
            let value = value.map(|value| {
                let text = String::from_utf8_lossy(value.as_bytes());
                text.chars().take(100).collect::<String>()
            });
            tracing::warn!(
                header = %name,
                ?value,
                "no client address in the header, so these clients share a limit"
            );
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
    let now = Instant::now();
    let client = limit.client(request.headers(), peer.ip(), now);
    match limit.check(client, now) {
        Ok(()) => next.run(request).await,
        Err(wait) => {
            if limit.refused.is_due(now) {
                tracing::warn!(%client, "refused a request over the rate limit");
            }
            Problem {
                status: StatusCode::TOO_MANY_REQUESTS,
                detail: "Too many requests. Try again shortly.".into(),
                retry_after: Some(wait),
            }
            .into_response()
        }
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
        assert_eq!(limit(None).client(&headers, peer, Instant::now()), peer);
        let configured = limit(Some("cf-connecting-ip"));
        assert_eq!(
            configured.client(&headers, peer, Instant::now()),
            ip("192.0.2.2")
        );
        headers.insert("cf-connecting-ip", "nonsense".parse().unwrap());
        assert_eq!(configured.client(&headers, peer, Instant::now()), peer);
    }

    #[test]
    fn half_of_the_limit_may_come_at_once() {
        for (per_minute, burst) in [(1, 1), (2, 1), (3, 2), (7, 4), (120, 60)] {
            let limit = RateLimit::new(NonZeroU32::new(per_minute).unwrap(), None);
            let now = Instant::now();
            let allowed = (0..200).filter(|_| limit.check(ip("192.0.2.1"), now).is_ok());
            assert_eq!(allowed.count(), burst, "{per_minute}");
        }
    }

    /// `docs/server.md` tells operators to look for this message.
    #[test]
    fn logs_an_unreadable_header_with_its_value_from_time_to_time() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || Writer(writer.clone()))
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let limit = RateLimit::new(NonZeroU32::MIN, Some(HeaderName::from_static("x-ip")));
        let mut headers = HeaderMap::new();
        headers.insert("x-ip", "192.0.2.1, 10.0.0.1".parse().unwrap());
        let start = Instant::now();
        for seconds in [0, 1, 599, 600, 601] {
            let now = start + Duration::from_secs(seconds);
            limit.client(&headers, ip("10.0.0.1"), now);
        }
        let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
        assert_eq!(log.matches("no client address in the header").count(), 2);
        assert!(log.contains("192.0.2.1, 10.0.0.1"), "{log}");
    }

    struct Writer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}
