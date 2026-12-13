#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects
)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! CR-128 (D-608) M02 on Postgres: [`PgLedger`], the single `impl Ledger` (03-hld-modules §2 M02;
//! sql/0010 `event`, `ledger_head`; 04-lld/00-contracts-db-ledger §3).
//!
//! # Store
//! - `append` runs [`append_event`](crate::append::append_event) and `reverse` runs
//!   [`reverse`](crate::reverse::reverse) over the caller's `Tx`. Every write and the head lock go
//!   through `Tx::execute` / `Tx::fetch_i64` with static SQL and bound `Param`s, so they join the
//!   caller's txn and lock order (`ledger_head` last, `contracts/sql/lock_order.txt`). `PgLedger`
//!   never begins, commits or rolls back a txn.
//! - The `Tx` port has no NULL, bytea or row read (evidence/CR-051/defects.md (b)), so bytea is
//!   bound as lowercase hex through `decode(.., 'hex')`, a nullable column is a `Bool` flag plus a
//!   value (`CASE WHEN $k THEN $v END`), and `at` is microseconds since the Unix epoch.
//! - Head lock, 5 round trips: `SELECT last_seq .. FOR UPDATE`, then `last_hash` in four 8-byte
//!   chunks read as `bigint`, because `Tx::fetch_i64` reads only `bigint`. Under the lock only
//!   those reads, the payload encoding and SHA-256 (in an arena allocated before the lock), the
//!   event insert and the head update run.
//!
//! # JSON canonical form
//! `event.before`, `after` and `unit_snapshot` are `jsonb`, which rewrites JSON text (spacing,
//! key order, duplicate keys). Before `append_event` or `reverse` runs, and so before the head
//! lock, `PgLedger` replaces each present value with Postgres's own text of it
//! (`SELECT $1::jsonb::text, ..` on the reads pool; skipped when all three are absent). That text
//! is what is hashed and stored, so the stored `jsonb::text` is the hashed text and
//! `verify_chain` passes on the chain it wrote. Text that is not JSON is `VALIDATION`, with no
//! write and no head lock. The canonical payload v1 layout is unchanged.
//!
//! # Pools
//! - The reverse target check (`SELECT seq FROM event WHERE seq = $1`) runs in the caller's `Tx`,
//!   so an event appended earlier in the same txn is found.
//! - The JSON canonical-form query and every `verify_chain` read (`event` in batches of
//!   `VERIFY_BATCH`, then `ledger_head` with no lock) run on the `PgDb` reads pool `PgLedger`
//!   holds. `verify_chain` makes no writes.
//!
//! Every sqlx error is `INTERNAL` with a fixed detail (a JSON syntax error in the canonical-form
//! query is `VALIDATION`); no detail carries a DB message, SQL text or a bound value. `Tx` errors
//! pass through unchanged.

use std::borrow::Cow;
use std::fmt::Write;
use std::future::Future;
use std::pin::Pin;

use bumpalo::Bump;
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{
    Error, ErrorCode, Ledger, NewEvent, Param, ParseMethod, ParseStamp, Source, Tx, UtcTime,
};
use toolaah_types::{EventSeq, Version};

use crate::append::{self, ARENA_CAPACITY, AppendStore, append_event, event_hash_v1};
use crate::reverse::{self, Hash32, ReverseStore, StoredEvent};

/// Postgres's text of each JSON field; NULL in, NULL out.
const CANONICAL_JSON: &str = "SELECT $1::jsonb::text, $2::jsonb::text, $3::jsonb::text";

const HEAD_LOCK: &str = "SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE";

/// One 8-byte big-endian chunk of `last_hash` from byte `$1` (1-based).
const HEAD_HASH_CHUNK: &str = "SELECT ('x' || encode(substring(last_hash FROM $1::int FOR 8), \
     'hex'))::bit(64)::bigint FROM ledger_head WHERE id = 1 AND octet_length(last_hash) = 32";

/// `ledger_head` without a lock (`verify_chain`, reads pool).
const HEAD_READ: &str = "SELECT last_seq, last_hash FROM ledger_head WHERE id = 1";

const EVENT_EXISTS: &str = "SELECT seq FROM event WHERE seq = $1";

/// Every column; `$4` is `at` in microseconds since the Unix epoch, and each `CASE` is a
/// nullable column with its `Bool` flag.
const INSERT_EVENT: &str = "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, \
     object_type, object_id, before, after, version, msg_id, parse, unit_snapshot, asset_sha256, \
     reverses_seq) VALUES ($1, decode($2, 'hex'), decode($3, 'hex'), \
     timestamptz 'epoch' + $4 * interval '1 microsecond', $5, $6, $7, $8, $9, \
     CASE WHEN $10 THEN $11::jsonb END, CASE WHEN $12 THEN $13::jsonb END, $14::int, \
     CASE WHEN $15 THEN $16 END, CASE WHEN $17 THEN $18::jsonb END, \
     CASE WHEN $19 THEN $20::jsonb END, CASE WHEN $21 THEN decode($22, 'hex') END, \
     CASE WHEN $23 THEN $24::bigint END)";

const UPDATE_HEAD: &str =
    "UPDATE ledger_head SET last_seq = $1, last_hash = decode($2, 'hex') WHERE id = 1";

/// Up to `$2` events after seq `$1`; JSON as text, `at` in microseconds.
const EVENTS_AFTER: &str = "SELECT seq, prev_hash, hash, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us, actor, source, action, object_type, \
     object_id, before::text AS before, after::text AS after, version, msg_id, \
     parse::text AS parse, unit_snapshot::text AS unit_snapshot, asset_sha256, reverses_seq \
     FROM event WHERE seq > $1 ORDER BY seq LIMIT $2";

/// `INTERNAL` detail for a `Source`/`ParseMethod` variant this store cannot write.
const UNKNOWN_VARIANT: &str = "ledger: unknown enum variant";

type LedgerFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// The M02 `Ledger` on Postgres. Holds only the `PgDb` reads pool; writes use the caller's `Tx`.
#[derive(Clone)]
pub struct PgLedger {
    reads: PgPool,
}

impl PgLedger {
    /// A ledger whose out-of-txn reads run on `reads` (`PgDb::reads()`).
    pub fn new(reads: PgPool) -> PgLedger {
        PgLedger { reads }
    }

    /// `event` with `before`, `after` and `unit_snapshot` in Postgres's `jsonb::text` form.
    async fn canonical(&self, mut event: NewEvent) -> Result<NewEvent, Error> {
        if event.before.is_none() && event.after.is_none() && event.unit_snapshot.is_none() {
            return Ok(event);
        }
        let row = sqlx::query(CANONICAL_JSON)
            .bind(event.before.as_deref())
            .bind(event.after.as_deref())
            .bind(event.unit_snapshot.as_deref())
            .fetch_one(&self.reads)
            .await
            .map_err(json_err)?;
        event.before = row.try_get(0).map_err(db_err)?;
        event.after = row.try_get(1).map_err(db_err)?;
        event.unit_snapshot = row.try_get(2).map_err(db_err)?;
        Ok(event)
    }

    fn store(&self) -> PgStore<'_> {
        PgStore { reads: &self.reads }
    }
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
impl Ledger for PgLedger {
    fn append<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        event: NewEvent,
    ) -> LedgerFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let event = self.canonical(event).await?;
            append_event(&mut TxAppend { tx }, &event).await
        })
    }

    fn reverse<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        reverses: EventSeq,
        event: NewEvent,
    ) -> LedgerFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let event = self.canonical(event).await?;
            // Allocated before the head lock; the rule owns it so the future stays `Send`.
            let arena = Bump::with_capacity(ARENA_CAPACITY);
            let hash = move |prev: &Hash32, row: &reverse::EventRow| {
                event_hash_v1(prev, row.seq, row.reverses_seq, &row.event, &arena)
            };
            reverse::reverse(&self.store(), hash, tx, reverses, event).await
        })
    }

    fn verify_chain<'life0, 'async_trait>(&'life0 self) -> LedgerFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let hash = |prev: &Hash32, row: &reverse::EventRow| {
                event_hash_v1(prev, row.seq, row.reverses_seq, &row.event, &Bump::new())
            };
            reverse::verify_chain(&self.store(), hash).await
        })
    }
}

/// `AppendStore` over the caller's `Tx`.
struct TxAppend<'a> {
    tx: &'a mut Box<dyn Tx>,
}

impl AppendStore for TxAppend<'_> {
    async fn lock_head(&mut self) -> Result<append::Head, Error> {
        let head = lock_head(self.tx).await?;
        Ok(append::Head {
            last_seq: head.seq,
            last_hash: head.hash,
        })
    }

    async fn insert_event(&mut self, row: &append::EventRow<'_>) -> Result<(), Error> {
        let stored = Stored {
            seq: row.seq,
            prev_hash: &row.prev_hash,
            hash: &row.hash,
            reverses_seq: row.reverses_seq,
            event: row.event,
        };
        insert_event(self.tx, &stored).await
    }

    async fn update_head(&mut self, head: &append::Head) -> Result<(), Error> {
        update_head(self.tx, head.last_seq, &head.last_hash).await
    }
}

/// `ReverseStore`: reads in the caller's `Tx` or on the reads pool, writes in the caller's `Tx`.
struct PgStore<'a> {
    reads: &'a PgPool,
}

impl ReverseStore for PgStore<'_> {
    async fn event_exists(&self, tx: &mut Box<dyn Tx>, seq: EventSeq) -> Result<bool, Error> {
        Ok(tx
            .fetch_i64(EVENT_EXISTS, &[Param::I64(seq.get())])
            .await?
            .is_some())
    }

    async fn head(&self, tx: Option<&mut Box<dyn Tx>>) -> Result<reverse::Head, Error> {
        if let Some(tx) = tx {
            return lock_head(tx).await;
        }
        let row = sqlx::query(HEAD_READ)
            .fetch_optional(self.reads)
            .await
            .map_err(db_err)?
            .ok_or_else(|| internal("ledger_head row missing"))?;
        Ok(reverse::Head {
            seq: EventSeq::new(row.try_get("last_seq").map_err(db_err)?),
            hash: hash32(row.try_get("last_hash").map_err(db_err)?)?,
        })
    }

    async fn insert_event(&self, tx: &mut Box<dyn Tx>, event: &StoredEvent) -> Result<(), Error> {
        let stored = Stored {
            seq: event.row.seq,
            prev_hash: &event.row.prev_hash,
            hash: &event.hash,
            reverses_seq: event.row.reverses_seq,
            event: &event.row.event,
        };
        insert_event(tx, &stored).await
    }

    async fn update_head(&self, tx: &mut Box<dyn Tx>, head: reverse::Head) -> Result<(), Error> {
        update_head(tx, head.seq, &head.hash).await
    }

    async fn events_after(&self, after: EventSeq, limit: usize) -> Result<Vec<StoredEvent>, Error> {
        let limit = i64::try_from(limit).map_err(|_| internal("verify batch too large"))?;
        let rows = sqlx::query(EVENTS_AFTER)
            .bind(after.get())
            .bind(limit)
            .fetch_all(self.reads)
            .await
            .map_err(db_err)?;
        rows.iter().map(stored_event).collect()
    }
}

/// The columns of one `event` row to insert.
struct Stored<'a> {
    seq: EventSeq,
    prev_hash: &'a Hash32,
    hash: &'a Hash32,
    reverses_seq: Option<EventSeq>,
    event: &'a NewEvent,
}

/// The head lock: the row `FOR UPDATE`, then `last_hash` in four 8-byte chunks (the `Tx` port
/// reads only `bigint`; evidence/CR-051/defects.md (b)).
async fn lock_head(tx: &mut Box<dyn Tx>) -> Result<reverse::Head, Error> {
    let seq = tx
        .fetch_i64(HEAD_LOCK, &[])
        .await?
        .ok_or_else(|| internal("ledger_head row missing"))?;
    let mut hash: Hash32 = [0; 32];
    let (chunks, _) = hash.as_chunks_mut::<8>();
    for (from, chunk) in (1_i64..).step_by(8).zip(chunks) {
        let part = tx
            .fetch_i64(HEAD_HASH_CHUNK, &[Param::I64(from)])
            .await?
            .ok_or_else(|| internal("ledger_head last_hash is not 32 bytes"))?;
        *chunk = part.to_be_bytes();
    }
    Ok(reverse::Head {
        seq: EventSeq::new(seq),
        hash,
    })
}

async fn insert_event(tx: &mut Box<dyn Tx>, row: &Stored<'_>) -> Result<(), Error> {
    let e = row.event;
    let parse = e.parse.as_ref().map(parse_json).transpose()?;
    let params = [
        Param::I64(row.seq.get()),
        text(hex(row.prev_hash)),
        text(hex(row.hash)),
        Param::I64(e.at.unix_micros()),
        text(e.actor.clone()),
        Param::Text(Cow::Borrowed(source_str(e.source)?)),
        text(e.action.clone()),
        text(e.object_type.clone()),
        text(e.object_id.clone()),
        Param::Bool(e.before.is_some()),
        opt_json(e.before.as_deref()),
        Param::Bool(e.after.is_some()),
        opt_json(e.after.as_deref()),
        Param::I64(i64::from(e.version.get())),
        Param::Bool(e.msg_id.is_some()),
        text(e.msg_id.clone().unwrap_or_default()),
        Param::Bool(parse.is_some()),
        opt_json(parse.as_deref()),
        Param::Bool(e.unit_snapshot.is_some()),
        opt_json(e.unit_snapshot.as_deref()),
        Param::Bool(e.asset_sha256.is_some()),
        text(e.asset_sha256.as_ref().map(|a| hex(a)).unwrap_or_default()),
        Param::Bool(row.reverses_seq.is_some()),
        Param::I64(row.reverses_seq.map_or(0, EventSeq::get)),
    ];
    tx.execute(INSERT_EVENT, &params).await?;
    Ok(())
}

async fn update_head(tx: &mut Box<dyn Tx>, seq: EventSeq, hash: &Hash32) -> Result<(), Error> {
    let n = tx
        .execute(UPDATE_HEAD, &[Param::I64(seq.get()), text(hex(hash))])
        .await?;
    if n != 1 {
        return Err(internal("ledger_head update did not hit exactly one row"));
    }
    Ok(())
}

// ---------------------------------------------------------------- rows

/// One `EVENTS_AFTER` row; any column that does not decode is `INTERNAL`.
fn stored_event(row: &PgRow) -> Result<StoredEvent, Error> {
    let source = match row.try_get::<&str, _>("source").map_err(db_err)? {
        "wa" => Source::Wa,
        "ui" => Source::Ui,
        "system" => Source::System,
        _ => return Err(internal("event source unreadable")),
    };
    let mut event = NewEvent::new(
        UtcTime::from_unix_micros(row.try_get("at_us").map_err(db_err)?),
        row.try_get::<String, _>("actor").map_err(db_err)?,
        source,
        row.try_get::<String, _>("action").map_err(db_err)?,
        row.try_get::<String, _>("object_type").map_err(db_err)?,
        row.try_get::<String, _>("object_id").map_err(db_err)?,
        Version::new(row.try_get("version").map_err(db_err)?),
    );
    event.before = row.try_get("before").map_err(db_err)?;
    event.after = row.try_get("after").map_err(db_err)?;
    event.msg_id = row.try_get("msg_id").map_err(db_err)?;
    event.parse = row
        .try_get::<Option<&str>, _>("parse")
        .map_err(db_err)?
        .map(parse_stamp)
        .transpose()?;
    event.unit_snapshot = row.try_get("unit_snapshot").map_err(db_err)?;
    event.asset_sha256 = row
        .try_get::<Option<Vec<u8>>, _>("asset_sha256")
        .map_err(db_err)?
        .map(hash32)
        .transpose()?;
    let reverses_seq: Option<i64> = row.try_get("reverses_seq").map_err(db_err)?;
    Ok(StoredEvent {
        row: reverse::EventRow {
            seq: EventSeq::new(row.try_get("seq").map_err(db_err)?),
            prev_hash: hash32(row.try_get("prev_hash").map_err(db_err)?)?,
            event,
            reverses_seq: reverses_seq.map(EventSeq::new),
        },
        hash: hash32(row.try_get("hash").map_err(db_err)?)?,
    })
}

/// The `parse` jsonb object, the shape toolaah-notes `event_json` writes.
fn parse_json(p: &ParseStamp) -> Result<String, Error> {
    let method = match p.method {
        ParseMethod::Code => "code",
        ParseMethod::Ai => "ai",
        _ => return Err(internal(UNKNOWN_VARIANT)),
    };
    Ok(json!({
        "method": method,
        "provider": p.provider,
        "model": p.model,
        "prompt_ver": p.prompt_ver,
        "schema_ver": p.schema_ver,
        "rules_ver": p.rules_ver,
        "latency_ms": p.latency_ms,
    })
    .to_string())
}

/// [`parse_json`] read back; every key must be present with its type.
fn parse_stamp(text: &str) -> Result<ParseStamp, Error> {
    let bad = || internal("event parse unreadable");
    let v: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let method = match v.get("method").and_then(Value::as_str) {
        Some("code") => ParseMethod::Code,
        Some("ai") => ParseMethod::Ai,
        _ => return Err(bad()),
    };
    let latency_ms = v
        .get("latency_ms")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)?;
    let opt = |key: &str| match v.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => Err(bad()),
    };
    let mut stamp = ParseStamp::new(method, latency_ms);
    stamp.provider = opt("provider")?;
    stamp.model = opt("model")?;
    stamp.prompt_ver = opt("prompt_ver")?;
    stamp.schema_ver = opt("schema_ver")?;
    stamp.rules_ver = opt("rules_ver")?;
    Ok(stamp)
}

// ---------------------------------------------------------------- values

fn source_str(source: Source) -> Result<&'static str, Error> {
    match source {
        Source::Wa => Ok("wa"),
        Source::Ui => Ok("ui"),
        Source::System => Ok("system"),
        _ => Err(internal(UNKNOWN_VARIANT)),
    }
}

fn text(s: String) -> Param {
    Param::Text(Cow::Owned(s))
}

/// A JSON value for `CASE WHEN $k THEN $v::jsonb END`; absent is the valid JSON `null`, which the
/// `CASE` never stores.
fn opt_json(value: Option<&str>) -> Param {
    text(value.unwrap_or("null").to_owned())
}

/// Lowercase hex, read by `decode(.., 'hex')` in SQL.
fn hex(bytes: &[u8]) -> String {
    let mut s = String::new();
    for b in bytes {
        // Writing to a `String` cannot fail.
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn hash32(bytes: Vec<u8>) -> Result<Hash32, Error> {
    Hash32::try_from(bytes).map_err(|_| internal("stored hash is not 32 bytes"))
}

// ---------------------------------------------------------------- errors

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// Any sqlx error: `INTERNAL` with a fixed detail.
fn db_err(_: sqlx::Error) -> Error {
    internal("ledger: database error")
}

/// The canonical-form query: a JSON syntax error (`22P02`, `22P05`) is `VALIDATION`.
fn json_err(e: sqlx::Error) -> Error {
    if let sqlx::Error::Database(db) = &e
        && matches!(db.code().as_deref(), Some("22P02" | "22P05"))
    {
        return Error::new(
            ErrorCode::Validation,
            "ledger: before, after or unit_snapshot is not valid JSON",
        );
    }
    db_err(e)
}
