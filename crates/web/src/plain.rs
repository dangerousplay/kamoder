//! The plain-HTTP server (port 80), with the limits `axum::serve` lacks.
//!
//! `axum::serve` gives hyper no timer, so hyper's header-read timeout never
//! fires: a client that trickles a request header, or holds an idle
//! keep-alive connection, keeps its socket and buffers forever, and nothing
//! caps how many do. On a 32 MB board a few hundred of them are enough
//! (review M8). This loop serves the same router through hyper directly:
//!
//! - at most [`MAX_CONNECTIONS`] at once; more wait in the kernel's accept
//!   queue (like the TLS listener's handshake cap, `tls.rs`);
//! - a request's headers must arrive within [`HEADER_READ_TIMEOUT`], which
//!   also closes keep-alive connections idle that long. Response bodies are
//!   not limited: the log stream and live view stay open as long as needed;
//! - `ConnectInfo<SocketAddr>` is set on every request, as
//!   `into_make_service_with_connect_info` does, for the login throttle;
//! - upgrades (the audio WebSockets) work as before. An upgraded connection
//!   leaves hyper, so it no longer counts towards the cap; the audio routes
//!   bound those themselves (one talker, `MAX_AUDIO_LISTENERS` listeners).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::Router;
use hyper_util::rt::{TokioIo, TokioTimer};
use tower_service::Service;

/// Plain-HTTP connections served at once.
pub const MAX_CONNECTIONS: usize = 32;
/// A request's headers, or the next request on a kept-alive connection,
/// must arrive within this.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(20);

/// The knobs of [`serve`], fixed in production and small in tests.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_connections: usize,
    pub header_read_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_connections: MAX_CONNECTIONS,
            header_read_timeout: HEADER_READ_TIMEOUT,
        }
    }
}

/// Resolves once `stop` is true (or its sender is gone). The `Ref` that
/// `wait_for` returns is not `Send`, so it must not outlive this function.
async fn stopped(stop: &mut tokio::sync::watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// Serves `router` on `listener` until `stop` turns true, then lets every
/// open connection finish gracefully. The caller bounds how long that takes.
pub async fn serve(
    listener: tokio::net::TcpListener,
    router: Router,
    mut stop: tokio::sync::watch::Receiver<bool>,
    limits: Limits,
) {
    let slots = Arc::new(tokio::sync::Semaphore::new(limits.max_connections));
    loop {
        let permit = tokio::select! {
            () = stopped(&mut stop) => break,
            permit = Arc::clone(&slots).acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => break,
            },
        };
        let (stream, peer) = tokio::select! {
            () = stopped(&mut stop) => break,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    tracing::warn!(%error, "accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let router = router.clone();
        let mut stop = stop.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let service = hyper::service::service_fn(move |mut request| {
                request.extensions_mut().insert(ConnectInfo(peer));
                router.clone().call(request)
            });
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(limits.header_read_timeout);
            let connection = builder
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            tokio::pin!(connection);
            tokio::select! {
                result = connection.as_mut() => {
                    if let Err(error) = result {
                        tracing::trace!(%error, %peer, "connection ended");
                    }
                    return;
                }
                () = stopped(&mut stop) => {}
            }
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        });
    }
    // Wait until every connection has finished (its permit came back).
    let _ = slots
        .acquire_many(u32::try_from(limits.max_connections).unwrap_or(u32::MAX))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use std::net::SocketAddr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn start(limits: Limits) -> (SocketAddr, tokio::sync::watch::Sender<bool>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/peer",
            get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.ip().to_string() }),
        );
        let (tx, rx) = tokio::sync::watch::channel(false);
        tokio::spawn(serve(listener, router, rx, limits));
        (addr, tx)
    }

    async fn get_peer(addr: SocketAddr) -> String {
        let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
        conn.write_all(b"GET /peer HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut reply = String::new();
        conn.read_to_string(&mut reply).await.unwrap();
        reply
    }

    #[tokio::test(flavor = "current_thread")]
    async fn serves_with_the_peer_address() {
        let (addr, _stop) = start(Limits::default()).await;
        let reply = get_peer(addr).await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.ends_with("127.0.0.1"), "{reply}");
    }

    /// M8: a client that never finishes its headers is closed.
    #[tokio::test(flavor = "current_thread")]
    async fn slow_headers_are_cut_off() {
        let limits = Limits {
            header_read_timeout: Duration::from_millis(300),
            ..Limits::default()
        };
        let (addr, _stop) = start(limits).await;
        let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
        conn.write_all(b"GET /peer HTTP/1.1\r\nHost:")
            .await
            .unwrap();
        let mut rest = Vec::new();
        let closed =
            tokio::time::timeout(Duration::from_secs(5), conn.read_to_end(&mut rest)).await;
        assert!(closed.is_ok(), "the connection was not closed");
    }

    /// M8: a connection that sends nothing is closed too, so idle sockets
    /// cannot hold the places.
    #[tokio::test(flavor = "current_thread")]
    async fn silent_connections_are_closed() {
        let limits = Limits {
            header_read_timeout: Duration::from_millis(300),
            ..Limits::default()
        };
        let (addr, _stop) = start(limits).await;
        let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut rest = Vec::new();
        let closed =
            tokio::time::timeout(Duration::from_secs(5), conn.read_to_end(&mut rest)).await;
        assert!(closed.is_ok(), "the idle connection was not closed");
    }

    /// M8: connections beyond the cap wait; a freed place serves them.
    #[tokio::test(flavor = "current_thread")]
    async fn connections_beyond_the_cap_wait() {
        let limits = Limits {
            max_connections: 2,
            header_read_timeout: Duration::from_secs(30),
        };
        let (addr, _stop) = start(limits).await;
        let held: Vec<_> =
            futures_util::future::join_all((0..2).map(|_| tokio::net::TcpStream::connect(addr)))
                .await;
        // Give the server time to take both into service.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let waiting = tokio::time::timeout(Duration::from_millis(300), get_peer(addr)).await;
        assert!(waiting.is_err(), "a third connection was served");
        drop(held);
        let reply = tokio::time::timeout(Duration::from_secs(5), get_peer(addr))
            .await
            .expect("served once a place was free");
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
}
