//! `PgHandoverStore`: `HandoverStore` on sql/0003 `allocation`, in the caller's `Tx`.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{
    Clock, Error, ErrorCode, IstDate, Ledger, NewEvent, Param, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AllocationId, TradeId, Version};

use crate::cut_fence::TRADE_SHARE_SQL;
use crate::handover::{AllocState, HandoverRow, HandoverStore, Release};

/// The allocation's trade, read before any lock (`allocation.trade_id` is never updated).
const TRADE_OF_SQL: &str = "SELECT trade_id FROM allocation WHERE id = $1";

/// Locks the allocation row and reads its version.
const LOCK_SQL: &str = "SELECT version::bigint FROM allocation WHERE id = $1 FOR UPDATE";

/// The allocation's state as the integer [`state_of`] reads; anything else is -1.
const STATE_SQL: &str = "\
SELECT CASE state
    WHEN 'PREVIEW' THEN 0
    WHEN 'COMMITTED' THEN 1
    WHEN 'BILLED' THEN 2
    WHEN 'RELEASED' THEN 3
    WHEN 'RECEIVED' THEN 4
    WHEN 'REVERSED' THEN 5
    ELSE -1
END::bigint
FROM allocation WHERE id = $1";

/// The allocation's `delivery_date` as `YYYYMMDD`.
const DATE_SQL: &str =
    "SELECT to_char(delivery_date, 'YYYYMMDD')::bigint FROM allocation WHERE id = $1";

/// Releases one row at its locked version; 0 rows means the version moved.
const RELEASE_SQL: &str = "\
UPDATE allocation SET state = 'RELEASED', delivery_date = $2::date, version = version + 1, \
updated_at = now() WHERE id = $1 AND version = $3";

/// Postgres `HandoverStore`; appends one `allocation.handover` event per non-empty `release`.
pub struct PgHandoverStore {
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

impl PgHandoverStore {
    /// Builds the store over the M02 ledger and the clock that stamps the event.
    pub fn new(ledger: Arc<dyn Ledger>, clock: Arc<dyn Clock>) -> PgHandoverStore {
        PgHandoverStore { ledger, clock }
    }
}

#[async_trait]
impl HandoverStore for PgHandoverStore {
    async fn lock(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<Vec<HandoverRow>, Error> {
        let mut trades = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(trade) = tx.fetch_i64(TRADE_OF_SQL, &[Param::I64(id.get())]).await? {
                trades.push(trade);
            }
        }
        trades.sort_unstable();
        trades.dedup();
        for trade in &trades {
            if tx
                .fetch_i64(TRADE_SHARE_SQL, &[Param::I64(*trade)])
                .await?
                .is_none()
            {
                return Err(internal("trade of an allocation is missing"));
            }
        }

        let mut rows = Vec::with_capacity(ids.len());
        for id in ids {
            let p = [Param::I64(id.get())];
            let Some(version) = tx.fetch_i64(LOCK_SQL, &p).await? else {
                continue;
            };
            let trade = read(tx, TRADE_OF_SQL, &p).await?;
            if trades.binary_search(&trade).is_err() {
                return Err(internal("allocation's trade was not share-locked"));
            }
            let state = state_of(read(tx, STATE_SQL, &p).await?)?;
            let delivery_date = date_of(read(tx, DATE_SQL, &p).await?)?;
            let version = i32::try_from(version)
                .map(Version::new)
                .map_err(|_| internal("allocation version out of range"))?;
            rows.push(HandoverRow {
                id: *id,
                trade_id: TradeId::new(trade),
                state,
                delivery_date,
                version,
            });
        }
        Ok(rows)
    }

    async fn release(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        rows: &[Release],
    ) -> Result<(), Error> {
        let Some(first) = rows.first() else {
            return Ok(());
        };
        let mut done = Vec::with_capacity(rows.len());
        for r in rows {
            let params = [
                Param::I64(r.id.get()),
                Param::Text(Cow::Owned(ymd(r.delivery_date))),
                Param::I64(i64::from(r.expected_version.get())),
            ];
            if tx.execute(RELEASE_SQL, &params).await? == 0 {
                return Err(Error::new(
                    ErrorCode::VersionStale,
                    "allocation version moved",
                ));
            }
            let version = r
                .expected_version
                .next()
                .map_err(|_| internal("allocation version out of range"))?;
            done.push((r.id, version));
        }
        done.sort_unstable_by_key(|&(id, _)| id);
        let event = handover_event(ctx, first.delivery_date, &done, self.clock.now_utc());
        self.ledger.append(tx, event).await?;
        Ok(())
    }
}

/// The one ledger event of a release; `after` is hand-built JSON.
fn handover_event(
    ctx: &WriteCtx,
    date: IstDate,
    done: &[(AllocationId, Version)],
    at: UtcTime,
) -> NewEvent {
    let mut ids = String::with_capacity(12 * done.len());
    let mut after = String::with_capacity(48 + 32 * done.len());
    let _ = write!(
        after,
        r#"{{"delivery_date":"{}","allocations":["#,
        ymd(date)
    );
    for (i, (id, version)) in done.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        let _ = write!(ids, "{sep}{}", id.get());
        let _ = write!(
            after,
            r#"{sep}{{"id":{},"version":{}}}"#,
            id.get(),
            version.get()
        );
    }
    after.push_str("]}");

    let mut event = NewEvent::new(
        at,
        ctx.actor.clone(),
        ctx.source,
        "allocation.handover",
        "allocation",
        ids,
        Version::INITIAL,
    );
    event.msg_id = ctx.msg_id.clone();
    event.after = Some(after);
    event
}

/// A column the locked row must have; no row here is `INTERNAL`.
async fn read(tx: &mut Box<dyn Tx>, sql: &'static str, params: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, params)
        .await?
        .ok_or_else(|| internal("locked allocation row vanished"))
}

fn state_of(v: i64) -> Result<AllocState, Error> {
    match v {
        0 => Ok(AllocState::Preview),
        1 => Ok(AllocState::Committed),
        2 => Ok(AllocState::Billed),
        3 => Ok(AllocState::Released),
        4 => Ok(AllocState::Received),
        5 => Ok(AllocState::Reversed),
        _ => Err(internal("unknown allocation state")),
    }
}

/// `YYYYMMDD` to a date; out-of-range parts are `INTERNAL`.
fn date_of(v: i64) -> Result<IstDate, Error> {
    let year = i32::try_from(v / 10_000).map_err(|_| internal("invalid delivery_date"))?;
    let month = u8::try_from(v / 100 % 100).map_err(|_| internal("invalid delivery_date"))?;
    let day = u8::try_from(v % 100).map_err(|_| internal("invalid delivery_date"))?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(internal("invalid delivery_date"));
    }
    Ok(IstDate { year, month, day })
}

/// `YYYY-MM-DD`, the text bound for `$2::date` and written in `after`.
fn ymd(d: IstDate) -> String {
    let mut s = String::with_capacity(10);
    let _ = write!(s, "{:04}-{:02}-{:02}", d.year, d.month, d.day);
    s
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}
