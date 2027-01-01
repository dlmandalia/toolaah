//! `MonConn`: the dedicated non-pool `toolaah_mon` connection, which reopens itself after Postgres
//! closes it (CR-215).
//!
//! A query that fails with a connection-level error (I/O, TLS, protocol, a crashed worker or a
//! closed connection; not a `Database` error with a SQLSTATE) drops the connection, and the next
//! call opens a new one first. Reconnect attempts back off on the `Clock` port: the first
//! [`RECONNECT_FIRST`] after the loss, then double up to [`RECONNECT_CAP`], back to
//! [`RECONNECT_FIRST`] after a successful reconnect. A call inside the backoff window opens no
//! socket and returns `INTERNAL` at once (detail starting with [`RECONNECTING`]), so no caller can
//! turn it into a tight loop.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgRow};
use sqlx::{Connection, FromRow, PgConnection};
use tokio::sync::Mutex;
use toolaah_ports::{Clock, Error, ErrorCode, Mono};

/// Delay from a lost connection to the first reconnect attempt.
pub const RECONNECT_FIRST: Duration = Duration::from_millis(200);
/// Largest delay between two reconnect attempts.
pub const RECONNECT_CAP: Duration = Duration::from_secs(2);
/// Start of the detail of the error a call inside the backoff window returns.
pub const RECONNECTING: &str = "mon: reconnecting";

/// When the next reconnect attempt may run, and the delay after it if it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Backoff {
    delay: Duration,
    next_at: Option<Mono>,
}

impl Backoff {
    fn new() -> Backoff {
        Backoff {
            delay: RECONNECT_FIRST,
            next_at: None,
        }
    }

    /// Time left before the next attempt may run; `None` when it may run now.
    fn wait(&self, now: Mono) -> Option<Duration> {
        let at = self.next_at?;
        let left = at.as_duration().saturating_sub(now.as_duration());
        (!left.is_zero()).then_some(left)
    }

    /// The open connection was lost at `now`.
    fn lost(&mut self, now: Mono) {
        self.delay = RECONNECT_FIRST;
        self.next_at = now.checked_add(self.delay);
    }

    /// A reconnect attempt failed at `now`.
    fn failed(&mut self, now: Mono) {
        self.delay = (self.delay * 2).min(RECONNECT_CAP);
        self.next_at = now.checked_add(self.delay);
    }

    /// A reconnect attempt succeeded.
    fn reconnected(&mut self) {
        *self = Backoff::new();
    }
}

struct State {
    conn: Option<PgConnection>,
    backoff: Backoff,
}

/// The `toolaah_mon` connection: one open `PgConnection` at a time, reopened with backoff.
pub struct MonConn {
    opts: PgConnectOptions,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

fn err(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, e.to_string())
}

/// `e` means the connection is gone, as opposed to a statement error on a live one.
fn is_lost(e: &sqlx::Error) -> bool {
    matches!(
        e,
        sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::Protocol(_)
            | sqlx::Error::WorkerCrashed
            | sqlx::Error::PoolClosed
    )
}

impl MonConn {
    /// Parses `url` and opens the first connection; an error if either fails.
    pub async fn connect(url: &str, clock: Arc<dyn Clock>) -> Result<MonConn, Error> {
        let opts = PgConnectOptions::from_str(url).map_err(err)?;
        MonConn::connect_with(opts, clock).await
    }

    /// Opens the first connection with `opts`; an error if it fails.
    pub async fn connect_with(
        opts: PgConnectOptions,
        clock: Arc<dyn Clock>,
    ) -> Result<MonConn, Error> {
        let conn = PgConnection::connect_with(&opts).await.map_err(err)?;
        Ok(MonConn {
            opts,
            clock,
            state: Mutex::new(State {
                conn: Some(conn),
                backoff: Backoff::new(),
            }),
        })
    }

    /// `sql` on the connection: its one row.
    pub async fn fetch_one<T>(&self, sql: &'static str) -> Result<T, Error>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let mut s = self.state.lock().await;
        let conn = self.open(&mut s).await?;
        let res = sqlx::query_as(sql).fetch_one(conn).await;
        self.settle(&mut s, res)
    }

    /// `sql` on the connection: all its rows.
    pub async fn fetch_all<T>(&self, sql: &'static str) -> Result<Vec<T>, Error>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let mut s = self.state.lock().await;
        let conn = self.open(&mut s).await?;
        let res = sqlx::query_as(sql).fetch_all(conn).await;
        self.settle(&mut s, res)
    }

    /// The open connection, reopened first when it was lost and the backoff allows an attempt.
    async fn open<'s>(&self, s: &'s mut State) -> Result<&'s mut PgConnection, Error> {
        if s.conn.is_none() {
            if let Some(left) = s.backoff.wait(self.clock.monotonic()) {
                return Err(Error::new(
                    ErrorCode::Internal,
                    format!("{RECONNECTING}, next attempt in {} ms", left.as_millis()),
                ));
            }
            match PgConnection::connect_with(&self.opts).await {
                Ok(conn) => {
                    s.backoff.reconnected();
                    s.conn = Some(conn);
                }
                Err(e) => {
                    s.backoff.failed(self.clock.monotonic());
                    return Err(err(e));
                }
            }
        }
        s.conn
            .as_mut()
            .ok_or_else(|| Error::new(ErrorCode::Internal, "mon: no connection"))
    }

    /// `res` as a port result; a connection-level error drops the connection and starts the backoff.
    fn settle<T>(&self, s: &mut State, res: Result<T, sqlx::Error>) -> Result<T, Error> {
        res.map_err(|e| {
            if is_lost(&e) {
                s.conn = None;
                s.backoff.lost(self.clock.monotonic());
            }
            err(e)
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex as StdMutex;

    use toolaah_ports::{IstDate, UtcTime};

    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    /// A fake clock moved only by `advance`: the `Clock` port without `toolaah-clock`, which is not
    /// a dependency of this crate.
    #[derive(Default)]
    struct FakeClock(StdMutex<Duration>);

    impl FakeClock {
        fn advance(&self, d: Duration) {
            *self.0.lock().unwrap() += d;
        }
    }

    impl Clock for FakeClock {
        fn now_utc(&self) -> UtcTime {
            UtcTime::from_unix_micros(0)
        }

        fn today_ist(&self) -> IstDate {
            IstDate::from_utc(self.now_utc())
        }

        fn monotonic(&self) -> Mono {
            Mono::from_duration(*self.0.lock().unwrap())
        }

        fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send>> {
            Box::pin(std::future::pending())
        }
    }

    /// A `MonConn` whose connection was just lost, aimed at `127.0.0.1:port`.
    fn lost(port: u16, clock: Arc<FakeClock>) -> MonConn {
        let opts = PgConnectOptions::new()
            .host("127.0.0.1")
            .port(port)
            .username("toolaah_mon");
        let mut backoff = Backoff::new();
        backoff.lost(clock.monotonic());
        MonConn {
            opts,
            clock,
            state: Mutex::new(State {
                conn: None,
                backoff,
            }),
        }
    }

    fn refusing_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    fn refused(e: &Error) -> bool {
        !e.detail.starts_with(RECONNECTING)
    }

    #[test]
    fn mon_constants() {
        assert_eq!(RECONNECT_FIRST, MS(200));
        assert_eq!(RECONNECT_CAP, Duration::from_secs(2));
    }

    #[test]
    fn mon_backoff_sequence_and_reset() {
        let mut b = Backoff::new();
        let mut now = Mono::from_duration(Duration::from_secs(10));
        b.lost(now);
        let mut gaps = Vec::new();
        for _ in 0..6 {
            let gap = b.wait(now).unwrap();
            gaps.push(gap);
            now = now.checked_add(gap).unwrap();
            assert_eq!(b.wait(now), None, "an attempt may run once the gap is over");
            b.failed(now);
        }
        assert_eq!(
            gaps,
            [MS(200), MS(400), MS(800), MS(1600), MS(2000), MS(2000)]
        );
        b.reconnected();
        assert_eq!(b.wait(now), None);
        b.lost(now);
        assert_eq!(
            b.wait(now),
            Some(MS(200)),
            "back to 200 ms after a reconnect"
        );
    }

    #[tokio::test]
    async fn mon_backoff_sequence_on_fake_clock() {
        let clock = Arc::new(FakeClock::default());
        let mon = lost(refusing_port(), clock.clone());
        for gap in [200, 400, 800, 1600, 2000, 2000] {
            let e = mon.fetch_one::<(i32,)>("SELECT 1").await.unwrap_err();
            assert_eq!(e.code, ErrorCode::Internal);
            assert_eq!(
                e.detail,
                format!("{RECONNECTING}, next attempt in {gap} ms"),
                "inside the window"
            );
            clock.advance(MS(gap - 1));
            let e = mon.fetch_one::<(i32,)>("SELECT 1").await.unwrap_err();
            assert_eq!(e.detail, format!("{RECONNECTING}, next attempt in 1 ms"));
            clock.advance(MS(1));
            let e = mon.fetch_one::<(i32,)>("SELECT 1").await.unwrap_err();
            assert!(refused(&e), "a real attempt at {gap} ms: {e}");
        }
    }

    #[tokio::test]
    async fn mon_call_inside_window_opens_no_socket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let clock = Arc::new(FakeClock::default());
        let mon = lost(port, clock.clone());
        for _ in 0..50 {
            let e = mon.fetch_all::<(i32,)>("SELECT 1").await.unwrap_err();
            assert!(e.detail.starts_with(RECONNECTING), "{e}");
        }
        clock.advance(MS(199));
        let e = mon.fetch_all::<(i32,)>("SELECT 1").await.unwrap_err();
        assert!(e.detail.starts_with(RECONNECTING), "{e}");
        match listener.accept() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            other => panic!("a call inside the window connected: {other:?}"),
        }
    }

    #[test]
    fn mon_lost_errors() {
        assert!(is_lost(&sqlx::Error::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof
        ))));
        assert!(is_lost(&sqlx::Error::Protocol("eof".into())));
        assert!(is_lost(&sqlx::Error::WorkerCrashed));
        assert!(!is_lost(&sqlx::Error::RowNotFound));
        assert!(!is_lost(&sqlx::Error::PoolTimedOut));
    }
}
