//! The HTTP seam: one plain HTTP/1.1 `POST` over `tokio` + `hyper`, replaceable in tests.
//! `exchange` is shared with the openai step's plain-HTTP transport.

use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::{Pin, pin};
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST};
use hyper::rt::ReadBufCursor;
use hyper::{Method, Request};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::llama::PATH;

/// Largest reply body read; reading stops past it (04-lld/01-budgets-edge row M29).
pub const MAX_BODY: usize = 262_144;

/// Status and body of one reply. No `Debug`: the body is model output.
pub struct HttpReply {
    /// HTTP status code.
    pub status: u16,
    /// Reply body, at most `MAX_BODY` bytes.
    pub body: Vec<u8>,
}

/// Why no reply came back. Carries no request or reply text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    /// Connect, DNS, IO or HTTP protocol failure.
    Io,
    /// The reply body passed `MAX_BODY`.
    TooLarge,
}

/// Boxed `Send` future of one exchange.
pub type TransportFuture = Pin<Box<dyn Future<Output = Result<HttpReply, TransportError>> + Send>>;

/// Sends one JSON body to the llama.cpp server at `addr` (`host:port`).
pub trait Transport: Send + Sync {
    /// `POST`s `body` to the completion path; dropping the future drops the connection.
    fn post(&self, addr: &str, body: Vec<u8>) -> TransportFuture;
}

/// Real transport: a fresh `TcpStream` and `hyper` http1 connection per call.
#[derive(Clone, Copy, Debug, Default)]
pub struct HyperTransport;

impl Transport for HyperTransport {
    fn post(&self, addr: &str, body: Vec<u8>) -> TransportFuture {
        let headers = vec![(CONTENT_TYPE.to_string(), "application/json".to_owned())];
        Box::pin(exchange(
            addr.to_string(),
            PATH.to_owned(),
            headers,
            body,
            MAX_BODY,
        ))
    }
}

/// `POST`s `body` to `path` on `addr` (`host:port`) with `headers`, reading at
/// most `max_body` reply bytes. Sets `Host` and `Content-Length` itself.
pub(crate) async fn exchange(
    addr: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    max_body: usize,
) -> Result<HttpReply, TransportError> {
    let stream = TcpStream::connect(addr.as_str())
        .await
        .map_err(|_| TransportError::Io)?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(Io(stream))
        .await
        .map_err(|_| TransportError::Io)?;
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(HOST, addr.as_str());
    for (name, value) in &headers {
        req = req.header(name.as_str(), value.as_str());
    }
    let req = req
        .header(CONTENT_LENGTH, body.len())
        .body(Once(Some(Bytes::from(body))))
        .map_err(|_| TransportError::Io)?;
    let mut work = pin!(async move {
        let resp = sender
            .send_request(req)
            .await
            .map_err(|_| TransportError::Io)?;
        let status = resp.status().as_u16();
        let body = read_capped(resp.into_body(), max_body).await?;
        Ok(HttpReply { status, body })
    });
    // The connection is driven here, never spawned, so dropping this future closes the socket.
    let mut conn = pin!(conn);
    let first = tokio::select! {
        r = &mut work => Some(r),
        _ = &mut conn => None,
    };
    match first {
        Some(r) => r,
        // The connection ended first; the request side now sees its error or buffered reply.
        None => work.await,
    }
}

/// Collects the body, stopping with `TooLarge` once it passes `max_body`.
async fn read_capped(
    mut body: hyper::body::Incoming,
    max_body: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame = frame.map_err(|_| TransportError::Io)?;
        if let Ok(data) = frame.into_data() {
            if out.len().saturating_add(data.len()) > max_body {
                return Err(TransportError::TooLarge);
            }
            out.extend_from_slice(&data);
        }
    }
    Ok(out)
}

/// A request body sent as one frame.
struct Once(Option<Bytes>);

impl Body for Once {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.get_mut().0.take().map(|b| Ok(Frame::data(b))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        let len = self.0.as_ref().map_or(0, Bytes::len);
        SizeHint::with_exact(u64::try_from(len).unwrap_or(u64::MAX))
    }
}

/// Safe `hyper::rt` IO adapter over a `tokio` stream.
struct Io(TcpStream);

impl hyper::rt::Read for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        mut buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let mut tmp = [0u8; 8192];
        let n = buf.remaining().min(tmp.len());
        let mut rb = ReadBuf::new(&mut tmp[..n]);
        match Pin::new(&mut self.get_mut().0).poll_read(cx, &mut rb) {
            Poll::Ready(Ok(())) => {
                buf.put_slice(rb.filled());
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl hyper::rt::Write for Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().0).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_shutdown(cx)
    }
}
