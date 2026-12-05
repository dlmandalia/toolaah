//! `PlainHttpTransport`: the real [`Transport`], one plain HTTP/1.1 `POST`
//! through the local step's `hyper` exchange (no TLS crate in the workspace).
//!
//! Only `http://` URLs whose host is a loopback IP literal are sent. Any
//! `https://` URL and any other host get `TransportError::Connect` without a
//! connection, so the `Authorization` header never leaves the host in clear
//! text. Dropping the future closes the socket.

use std::net::{IpAddr, SocketAddr};

use super::{OutgoingRequest, Reply, Transport, TransportError, TransportFuture};
use crate::local;

/// Sends [`OutgoingRequest`]s over plain HTTP to loopback only.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainHttpTransport;

impl Transport for PlainHttpTransport {
    fn send(&self, req: OutgoingRequest) -> TransportFuture {
        let Some((addr, path)) = loopback_target(&req.url) else {
            return Box::pin(std::future::ready(Err(TransportError::Connect)));
        };
        Box::pin(async move {
            let reply = local::exchange(addr, path, req.headers, req.body, req.max_reply_bytes)
                .await
                .map_err(|e| match e {
                    local::TransportError::Io => TransportError::Io,
                    local::TransportError::TooLarge => TransportError::TooLarge,
                })?;
            Ok(Reply {
                status: reply.status,
                body: reply.body,
            })
        })
    }
}

/// `(host:port, path)` of an `http://` URL whose host is a loopback IP literal.
fn loopback_target(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
    let addr = authority.parse::<SocketAddr>().ok().or_else(|| {
        authority
            .parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, 80))
    })?;
    addr.ip()
        .is_loopback()
        .then(|| (addr.to_string(), path.to_owned()))
}
