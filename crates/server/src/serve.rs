//! Accepts connections, and drops those that hold on for too long.
//!
//! `axum::serve` has no time limits, so clients that never finish a request
//! could use up all connections, and one could block a shutdown.

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tower_service::Service;

/// Pause after a failed accept, which usually means too many open files.
const ACCEPT_RETRY: Duration = Duration::from_secs(1);

/// How long to wait for clients.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// For a full request header, including idle time between requests.
    ///
    /// Keep this above the proxy's own idle limit, 75 seconds on Render. The
    /// proxy could otherwise pick a connection that is just being closed.
    pub request: Duration,
    /// For a client to accept more of a reply. Slow clients are fine as long as
    /// they read. Only has an effect on Linux.
    pub send: Duration,
    /// For open requests to finish during a shutdown.
    pub shutdown: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(120),
            send: Duration::from_secs(60),
            shutdown: Duration::from_secs(5),
        }
    }
}

fn configure(stream: &TcpStream, send_timeout: Duration) -> std::io::Result<()> {
    // Replies on a connection that is kept open would otherwise wait about 40 ms
    // for the client to confirm the one before.
    stream.set_nodelay(true)?;
    #[cfg(target_os = "linux")]
    socket2::SockRef::from(stream).set_tcp_user_timeout(Some(send_timeout))?;
    #[cfg(not(target_os = "linux"))]
    let _ = send_timeout;
    Ok(())
}

/// Serves `app` until `stop` completes, then lets open requests finish.
pub async fn serve(
    listener: TcpListener,
    mut app: IntoMakeServiceWithConnectInfo<Router, SocketAddr>,
    timeouts: Timeouts,
    stop: impl Future<Output = ()>,
) {
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(timeouts.request);
    let open = GracefulShutdown::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    tracing::warn!(%error, "could not accept a connection");
                    tokio::time::sleep(ACCEPT_RETRY).await;
                    continue;
                }
            },
            () = &mut stop => break,
        };
        if let Err(error) = configure(&stream, timeouts.send) {
            tracing::debug!(%error, %peer, "could not set socket options");
        }
        let Ok(service) = app.call(peer).await;
        let connection =
            http.serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
        let connection = open.watch(connection);
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::debug!(%error, %peer, "connection failed");
            }
        });
    }
    drop(listener);
    if tokio::time::timeout(timeouts.shutdown, open.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("stopped with requests still open");
    }
}
