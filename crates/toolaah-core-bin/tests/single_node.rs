//! CR-205: PC-only `db.sync_mode = "single_node"` boots with no standby, while `vps` with no
//! standby stays fail-closed (503 / 3001 `QUORUM_LOST`, never an async fallback).
//! - `FakeConnector` boot: the registered `ack_gate` fills the ack slot by itself and `/v1/readyz`
//!   is 200 for `single_node`; for `vps` the slot stays empty and `/v1/readyz` is 503 3001.
//! - PG-backed boot (`postgres` feature; prints `SKIP db` without `TOOLAAH_TEST_DB_URL`): a real
//!   `PgDb` probing the standby `not_a_standby` (so no standby is in sync) and the `Deps` start-up
//!   builds from it. A write that runs in `Db::tx()` (`PATCH /v1/settings/payable-wording`, M04
//!   `SettingsStore::set`) is 2xx for `single_node` and 503 3001 for `vps`, with no row written.
//!   `POST /v1/parties` is not used: `PgPartyService` writes on the writes pool without `Db::tx()`
//!   (CR-117), so it never runs the quorum pre-check in either mode.

mod common;

use std::time::Duration;

use common::*;
use toolaah_core_bin::config::SyncMode;

fn code_num(body: &str) -> Option<u16> {
    let rest = body.split_once("\"code_num\":")?.1.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `startup` with `sync_mode` / `standbys_needed` set on the config and no manual `set_ack`.
async fn boot(mode: SyncMode, needed: u8) -> TestApp {
    let mut st = startup(clock(), FakeConnector::ok(FakeMon::healthy()), |_, _| {});
    st.config.sync_mode = mode;
    st.config.standbys_needed = needed;
    spawn_app(st).await
}

#[tokio::test]
async fn cr_205_single_node_boot_is_ready() {
    let app = boot(SyncMode::SingleNode, 0).await;
    assert_eq!(app.state.sync_mode(), SyncMode::SingleNode);
    // The registered ack_gate fills the slot on its first fresh read (wall time, bounded).
    let (code, body) = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (code, body) = get(app.addr, "/v1/readyz").await;
            if code == 200 {
                return (code, body);
            }
            settle().await;
        }
    })
    .await
    .expect("single_node never became ready");
    assert_eq!(code, 200, "{body}");
    assert!(
        app.state.ack_wait(0x9000).await.is_ok(),
        "the ack slot is filled"
    );
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[tokio::test]
async fn cr_205_vps_without_standby_is_not_ready() {
    let app = boot(SyncMode::Vps, 1).await;
    assert_eq!(app.state.sync_mode(), SyncMode::Vps);
    assert_eq!(app.state.sync_standbys(), ["vps".to_owned()]);
    for _ in 0..5 {
        settle().await;
    }
    let (code, body) = get(app.addr, "/v1/readyz").await;
    assert_eq!(code, 503, "{body}");
    assert_eq!(code_num(&body), Some(3001), "{body}");
    let e = app.state.ack_wait(0).await.unwrap_err();
    assert_eq!(e.code.num(), 3001, "the ack slot stays empty: {e}");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[cfg(feature = "postgres")]
mod pg {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use sqlx::{Connection, PgConnection};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use toolaah_clock::Clock;
    use toolaah_core_bin::app::{Connected, Connector, PgMon, StartConfig, Startup};
    use toolaah_core_bin::config::SyncMode;
    use toolaah_core_bin::state::{BoxFut, Mode, StateBuilder};
    use toolaah_db::db::{DbConfig, PgDb};
    use toolaah_ports::{Error, ErrorCode, MockRead};

    use super::code_num;
    use crate::common::*;

    /// `PgConnector` with the standby `not_a_standby`: no standby is ever in sync.
    struct NoStandby(Arc<dyn Clock>);

    impl Connector for NoStandby {
        fn connect<'a>(&'a self, cfg: &'a StartConfig) -> BoxFut<'a, Connected> {
            Box::pin(async move {
                let mut db_cfg = DbConfig::new(cfg.db_url.clone());
                db_cfg.standby_name = "not_a_standby".to_owned();
                db_cfg.standbys_needed = cfg.standbys_needed;
                let db = Arc::new(PgDb::new(db_cfg, self.0.clone())?);
                let mon = PgConnection::connect(&cfg.mon_url)
                    .await
                    .map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))?;
                Ok(Connected {
                    db: db.clone(),
                    pg: Some(db),
                    mon: Arc::new(PgMon::new(mon)),
                })
            })
        }
    }

    /// `PATCH path` with the write headers and `If-Match: 0`; status and body.
    async fn patch(addr: SocketAddr, path: &str, key: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "PATCH {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nIdempotency-Key: {key}\r\n\
             If-Match: 0\r\nX-Source: ui\r\nX-Actor: ui\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text
            .split(' ')
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
        (status, body)
    }

    /// Boots on a fresh full schema with `mode` / `needed` and the `Deps` start-up builds from the
    /// `PgDb` (so `Settings` is the M04 `SettingsStore`, whose `set` runs in `Db::tx()`), then
    /// patches one setting. Status, body and the `setting` rows written for that key.
    async fn write(name: &str, mode: SyncMode, needed: u8) -> Option<(u16, String, i64)> {
        let db = full_db(name).await?;
        let url = scoped_url(&db.schema);
        let clock = clock();
        let config = StartConfig {
            mon_url: url.clone(),
            db_url: url,
            standbys_needed: needed,
            sync_mode: mode,
            ..config()
        };
        let app = spawn_app(Startup {
            mode: Mode::Test,
            clock: clock.clone(),
            config,
            connector: Arc::new(NoStandby(clock.clone())),
            deps: None,
            wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &_| {
                b.set_read(Arc::new(MockRead::new()));
                b.mark_mock("Read");
            })),
        })
        .await;
        let path = "/v1/settings/payable-wording";
        let (status, res) = patch(app.addr, path, name, r#"{"value":"PAY <amount>"}"#).await;
        let mut c = db.connect().await;
        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM setting WHERE key = 'payable-wording'")
                .fetch_one(&mut c)
                .await
                .unwrap();
        app.stop();
        assert_eq!(app.done.await.unwrap(), 0);
        drop(c);
        db.drop_schema().await;
        Some((status, res, rows))
    }

    /// One test, so the two `full_db` schemas are never applied at the same time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cr_205_pg_write_single_node_and_vps_without_standby() {
        let Some((status, body, rows)) = write("cr205_single", SyncMode::SingleNode, 0).await
        else {
            return;
        };
        assert!(
            (200..300).contains(&status),
            "single_node write: {status} {body}"
        );
        assert_eq!(rows, 1, "the setting row is in Postgres");

        let Some((status, body, rows)) = write("cr205_vps", SyncMode::Vps, 1).await else {
            return;
        };
        assert_eq!(status, 503, "vps write: {body}");
        assert_eq!(code_num(&body), Some(3001), "{body}");
        assert_eq!(rows, 0, "nothing written without quorum");
    }
}
