#![cfg(feature = "postgres")]
//! CR-051 M38 Postgres stores: [`PgNoteStore`] (`NoteStore`), [`PgSettleStore`] (`SettleStore`),
//! [`TradeCutter`], the `Cutter` over M09 `cut_qty`, and [`ledger_event_hash`], the settle
//! hash rule over M02 `event_hash_v1` (04-lld/05-delta-v027-notes.md,
//! 04-lld/05-delta-v027-txn.md; contracts/sql/0200_note.sql, 0214; evidence/CR-051/defects.md).
//!
//! - A method that takes `tx` runs its statements only through `Tx::execute` / `Tx::fetch_i64`
//!   with static SQL and bound `Param`s, so it joins the caller's txn and lock order. The reads
//!   without `tx` (`note_get`, `note_list`, `ask_get`, `trade_get`, `settlement_get`,
//!   `settlement_list`) run on the pool.
//! - The `Tx` port has no NULL, bytea, date or row read, so: a nullable value is a `Bool` flag plus
//!   a value (`CASE WHEN $k THEN $v END`); a date is `YYYY-MM-DD` text cast `::date`; a timestamp
//!   is RFC 3339 text cast `::timestamptz`; bytea is lowercase hex through `decode(.., 'hex')`;
//!   a text enum is read as `CASE .. END::bigint`; and a `fetch_i64` query filters in `WHERE` so
//!   column 0 is never NULL ("no row" is `None`).
//! - Conflicts the trait docs map to codes use `ON CONFLICT .. DO NOTHING` and check the row count
//!   or `RETURNING`, so the caller's txn stays usable: `number_insert` is 2007 `SERIES_CONFLICT`,
//!   `settlement_insert` is 2009 `SETTLE_DUP_HELD`.
//! - `note_lock` takes `note FOR UPDATE` in the txn, then reads the row and its `note_number`
//!   through the pool; `stored` reads the settlement and its ISSUED note through the pool.
//!   Invariant: both reads run before the caller's txn writes those rows (txn §2 step 3, G11), so
//!   under READ COMMITTED the committed row is the row under the lock.
//! - `round_off` is not a column: a read recomputes it as `amount_rupee * 100 - trunc0(qty x
//!   diff_per_kg)` at the per-kg basis, the rule `Notes::issue` applies to settle amounts.
//! - Pool errors map to `BUSY` (pool timeout, `55P03`), `RETRY_EXHAUSTED` (`40001`, `40P01`) or
//!   `INTERNAL`; `Tx` errors pass through unchanged. No detail carries a DB message, SQL text or a
//!   bound value. JSON payloads are built and parsed only with `serde_json`.
//! - CR-165: `ask_insert` sets `outbox.ask_id` on the question row it queues. `head_write` adds
//!   `text` to the LKS Delivery row, built inside `HEAD_WRITE` from the settlement row of the same
//!   txn: `Qty cut settled on <ref>: <qty> <unit>, ₹<amount_rupee>.` and one `@<id>` per mention,
//!   `<id>` being the mention up to its first `@` (FR-128).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::borrow::Cow;
use std::fmt::Write;

use bumpalo::Bump;
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ledger::append::event_hash_v1;
use toolaah_ports::{
    Error, ErrorCode, FieldErr, IstDate, NewEvent, Note, NoteDirection, NoteFilter, NoteId,
    NoteKind, NoteStatus, Param, ParseMethod, Settlement, SettlementId, Source, Tx, UtcTime,
};
use toolaah_trade::cut_qty::{CutStore, cut_qty};
use toolaah_types::{
    AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version, value_at_rate,
};

use crate::note::{LockedNote, NoteRecord, NoteStore, NumberRef, SeriesRow};
use crate::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, CutAsk, Cutter, DeliveryPost, Hash32, Head,
    SettleStore, TradeRow,
};

/// `diff_per_kg` is paise per kg and qty is 1e-4 kg (the calc `PER_UNIT`).
const PER_KG: Qty = Qty::from_e4(10_000);

// ---------------------------------------------------------------- note SQL

const SERIES_SEED: &str = "INSERT INTO series (issuer_id, kind, fy, next_no) \
     VALUES ($1, $2, $3, $4::int) ON CONFLICT DO NOTHING";

const SERIES_LOCK: &str =
    "SELECT id FROM series WHERE issuer_id = $1 AND kind = $2 AND fy = $3 FOR UPDATE";

const SERIES_NEXT: &str = "SELECT next_no::bigint FROM series WHERE id = $1";

const SERIES_ADVANCE: &str = "UPDATE series SET next_no = $2::int + 1, version = version + 1, \
     updated_at = now() WHERE id = $1 AND next_no = $2::int";

const NOTE_INSERT: &str = "INSERT INTO note (issuer_id, fy, settlement_id, note_date, kind, \
     party_id, booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, diff_paise_per_kg, \
     amount_rupee, direction, source, note_number, status, supersedes_note_id, reverses_note_id) \
     VALUES ($1, $2, CASE WHEN $3 THEN $4::bigint END, $5::date, $6, $7, $8::int, \
     CASE WHEN $9 THEN $10::text END, $11, $12, $13, $14, $15, $16, $17, \
     CASE WHEN $18 THEN $19::text END, $20, CASE WHEN $21 THEN $22::bigint END, \
     CASE WHEN $23 THEN $24::bigint END) RETURNING id";

const NUMBER_INSERT: &str = "INSERT INTO note_number (series_id, n, rev, state, note_id) \
     VALUES ($1, $2::int, $3::smallint, 'ISSUED', $4) ON CONFLICT (series_id, n, rev) DO NOTHING";

const NOTE_LOCK: &str = "SELECT id FROM note WHERE id = $1 FOR UPDATE";

const NOTE_SUPERSEDE: &str = "UPDATE note SET status = 'SUPERSEDED', version = version + 1, \
     updated_at = now() WHERE id = $1 AND status = 'ISSUED'";

/// `max(rev)` as the top row, so column 0 is never NULL.
const MAX_REV: &str = "SELECT rev::bigint FROM note_number WHERE series_id = $1 AND n = $2::int \
     ORDER BY rev DESC LIMIT 1";

const BURN: &str = "UPDATE note_number SET state = 'BURNED' WHERE series_id = $1 AND n = $2::int";

const NOTE_GET: &str = "SELECT id, issuer_id, fy, settlement_id, version, supersedes_note_id, \
     reverses_note_id, extract(year FROM note_date)::int AS note_y, \
     extract(month FROM note_date)::int AS note_m, extract(day FROM note_date)::int AS note_d, \
     kind, party_id, booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, \
     diff_paise_per_kg, amount_rupee, direction, source, note_number, status \
     FROM note WHERE id = $1";

const NOTE_LIST: &str = "SELECT id, issuer_id, fy, settlement_id, version, supersedes_note_id, \
     reverses_note_id, extract(year FROM note_date)::int AS note_y, \
     extract(month FROM note_date)::int AS note_m, extract(day FROM note_date)::int AS note_d, \
     kind, party_id, booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, \
     diff_paise_per_kg, amount_rupee, direction, source, note_number, status \
     FROM note WHERE ($1::text IS NULL OR kind = $1) AND ($2::bigint IS NULL OR issuer_id = $2) \
     AND ($3::text IS NULL OR fy = $3) ORDER BY id";

/// The row read after `NOTE_LOCK`, with its own `note_number`.
const NOTE_LOCKED_READ: &str = "SELECT note.id, note.issuer_id, note.fy, note.settlement_id, \
     note.version, note.supersedes_note_id, note.reverses_note_id, \
     extract(year FROM note.note_date)::int AS note_y, \
     extract(month FROM note.note_date)::int AS note_m, \
     extract(day FROM note.note_date)::int AS note_d, note.kind, note.party_id, \
     note.booking_serial, note.reason, note.qty, note.booked_mcx_paise, note.sqoff_mcx_paise, \
     note.diff_paise_per_kg, note.amount_rupee, note.direction, note.source, note.note_number, \
     note.status, nn.series_id, nn.n, nn.rev \
     FROM note LEFT JOIN note_number nn ON nn.note_id = note.id WHERE note.id = $1";

/// The ISSUED note of a settlement (one at most: `note_settlement_issued_uq`).
const NOTE_OF_SETTLEMENT: &str = "SELECT id, issuer_id, fy, settlement_id, version, \
     supersedes_note_id, reverses_note_id, extract(year FROM note_date)::int AS note_y, \
     extract(month FROM note_date)::int AS note_m, extract(day FROM note_date)::int AS note_d, \
     kind, party_id, booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, \
     diff_paise_per_kg, amount_rupee, direction, source, note_number, status \
     FROM note WHERE settlement_id = $1 AND status = 'ISSUED'";

// ---------------------------------------------------------------- settle SQL

const ASK_GET: &str =
    "SELECT chat_jid, payload::text AS payload FROM ask WHERE id = $1 AND kind = 'settle_prem'";

const ASK_INSERT: &str = "INSERT INTO ask (kind, q_no, chat_jid, payload, state) \
     VALUES ('settle_prem', $1, $2, $3::jsonb, 'OPEN') RETURNING id";

/// The question for a new `settle_prem` ask, as the carry/settle `ASK_OUTBOX_SQL`: `$1` chat_jid,
/// `$2` q_no, `$3` trade id, `$4` cut qty e4, `$5` has a sq-off MCX, `$6` sq-off MCX paise, `$7`
/// the ask id (`outbox.ask_id`, CR-165). Qty and MCX are trimmed with `numeric`, never a float. 0
/// rows when the trade is missing.
const ASK_OUTBOX: &str = "INSERT INTO outbox (kind, payload, ask_id) SELECT 'wa_reply', \
     jsonb_build_object('chat_jid', $1::text, 'reply_to', NULL, 'text', $2::text || ' Cut on ' || \
     btrim(t.ref) || ': ' || trim_scale($4::bigint / 10000.0)::text || ' ' || btrim(c.base_unit) || \
     CASE WHEN $5 THEN ', sq-off MCX ' || trim_scale($6::bigint / 100.0)::text ELSE '' END || \
     '. Reply to this message with the buyback premium.'), $7 \
     FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $3";

const ASK_STATE: &str = "SELECT CASE state WHEN 'OPEN' THEN 0 WHEN 'ANSWERED' THEN 1 \
     WHEN 'EXPIRED' THEN 2 ELSE -1 END::bigint FROM ask WHERE id = $1";

const ASK_ANSWER: &str = "UPDATE ask SET state = 'ANSWERED' WHERE id = $1 AND state = 'OPEN'";

const ASK_EXPIRE: &str = "UPDATE ask SET state = 'EXPIRED' WHERE id = $1 AND state = 'OPEN'";

const TRADE_GET: &str = "SELECT version, qty, counterparty_id, serial, mcx_paise, premium_paise \
     FROM trade WHERE id = $1";

const TRADE_LOCK: &str = "SELECT id FROM trade WHERE id = $1 FOR UPDATE";

const TRADE_VERSION: &str = "SELECT version::bigint FROM trade WHERE id = $1";

const TRADE_QTY: &str = "SELECT qty FROM trade WHERE id = $1";

const TRADE_PARTY: &str = "SELECT counterparty_id FROM trade WHERE id = $1";

const TRADE_SERIAL: &str = "SELECT serial::bigint FROM trade WHERE id = $1";

const TRADE_MCX: &str = "SELECT mcx_paise FROM trade WHERE id = $1 AND mcx_paise IS NOT NULL";

const TRADE_PREMIUM: &str =
    "SELECT premium_paise FROM trade WHERE id = $1 AND premium_paise IS NOT NULL";

const CLAIM_LOCK: &str = "SELECT attempt_id::bigint FROM msg_claim WHERE key = $1 FOR UPDATE";

const CLAIM_STATE: &str = "SELECT CASE state WHEN 'IN_PROGRESS' THEN 0 WHEN 'DONE' THEN 1 \
     WHEN 'FAILED' THEN 2 WHEN 'ASKED' THEN 3 ELSE -1 END::bigint FROM msg_claim WHERE key = $1";

const CLAIM_DONE: &str = "UPDATE msg_claim SET state = 'DONE', result = $3::jsonb \
     WHERE key = $1 AND attempt_id = $2::int AND state = 'IN_PROGRESS'";

const SETTLEMENT_INSERT: &str = "INSERT INTO settlement (trade_id, ask_id, cut_msg_id, qty, \
     sell_net_paise, buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, \
     trade_version, settle_dup_key, dup_ord, today_ist, at) \
     VALUES ($1, $2, CASE WHEN $3 THEN $4::text END, $5, $6, $7, $8, $9, $10, $11::int, \
     decode($12, 'hex'), $13::smallint, $14::date, $15::timestamptz) \
     ON CONFLICT (settle_dup_key, dup_ord) DO NOTHING RETURNING id";

const SETTLEMENT_GET: &str = "SELECT id, trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
     buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, \
     settle_dup_key, dup_ord, extract(year FROM today_ist)::int AS today_y, \
     extract(month FROM today_ist)::int AS today_m, extract(day FROM today_ist)::int AS today_d, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us FROM settlement WHERE id = $1";

const SETTLEMENT_LIST: &str = "SELECT id, trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
     buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, \
     settle_dup_key, dup_ord, extract(year FROM today_ist)::int AS today_y, \
     extract(month FROM today_ist)::int AS today_m, extract(day FROM today_ist)::int AS today_d, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us FROM settlement ORDER BY id";

const SETTLEMENT_OF_ASK: &str = "SELECT id, trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
     buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, \
     settle_dup_key, dup_ord, extract(year FROM today_ist)::int AS today_y, \
     extract(month FROM today_ist)::int AS today_m, extract(day FROM today_ist)::int AS today_d, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us FROM settlement WHERE ask_id = $1";

const HEAD_LOCK: &str = "SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE";

/// One 8-byte big-endian chunk of `last_hash` from byte `$1` (1-based).
const HEAD_HASH_CHUNK: &str = "SELECT ('x' || encode(substring(last_hash FROM $1::int FOR 8), \
     'hex'))::bit(64)::bigint FROM ledger_head WHERE id = 1 AND octet_length(last_hash) = 32";

/// C-1 RT2 in one statement: the events, the head, then the `wa_reply` row, which is written
/// only when the head row was updated and every event was inserted. The row's payload is `$4`
/// plus `text` (FR-128, CR-165): the trade ref, the settled qty in the base unit and
/// `amount_rupee` of settlement `$6`, read in this statement, then the `@` mentions `$7`. The
/// settle inserts that settlement earlier in the same txn; when no such row is visible the payload
/// is `$4` alone.
const HEAD_WRITE: &str = "WITH ev AS ( \
     INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, \
     before, after, version, msg_id, parse, unit_snapshot, asset_sha256) \
     SELECT r.seq, decode(r.prev_hash, 'hex'), decode(r.hash, 'hex'), r.at, r.actor, r.source, \
     r.action, r.object_type, r.object_id, r.before::jsonb, r.after::jsonb, r.version, r.msg_id, \
     r.parse::jsonb, r.unit_snapshot::jsonb, decode(r.asset_sha256, 'hex') \
     FROM jsonb_to_recordset($1::jsonb) AS r(seq bigint, prev_hash text, hash text, \
     at timestamptz, actor text, source text, action text, object_type text, object_id text, \
     before text, after text, version int, msg_id text, parse text, unit_snapshot text, \
     asset_sha256 text) ORDER BY r.seq RETURNING seq), \
     head AS (UPDATE ledger_head SET last_seq = $2, last_hash = decode($3, 'hex') WHERE id = 1 \
     RETURNING id) \
     INSERT INTO outbox (kind, payload) SELECT 'wa_reply', $4::jsonb || coalesce(( \
     SELECT jsonb_build_object('text', 'Qty cut settled on ' || btrim(t.ref) || ': ' || \
     trim_scale(s.qty / 10000.0)::text || ' ' || btrim(c.base_unit) || ', ₹' || \
     s.amount_rupee::text || '.' || $7::text) \
     FROM settlement s JOIN trade t ON t.id = s.trade_id JOIN commodity c ON c.id = t.commodity_id \
     WHERE s.id = $6), '{}'::jsonb) FROM head \
     WHERE (SELECT count(*) FROM ev) = $5";

/// The Q series row, made once with the lowest issuer (`series.issuer_id` is NOT NULL).
const Q_SERIES_SEED: &str = "INSERT INTO series (issuer_id, kind, fy, next_no) \
     SELECT i.id, 'Q', '-', 1 FROM issuer i WHERE NOT EXISTS (SELECT 1 FROM series WHERE kind = 'Q') \
     ORDER BY i.id LIMIT 1 ON CONFLICT DO NOTHING";

const Q_SERIES_LOCK: &str = "SELECT id FROM series WHERE kind = 'Q' ORDER BY id LIMIT 1 FOR UPDATE";

// ---------------------------------------------------------------- PgNoteStore

/// `NoteStore` on Postgres (sql/0200 `note`, `note_number`, sql/0004 `series`).
#[derive(Clone)]
pub struct PgNoteStore {
    pool: PgPool,
}

impl PgNoteStore {
    /// Store over `pool`; the pool serves only the reads without `tx`.
    pub fn new(pool: PgPool) -> PgNoteStore {
        PgNoteStore { pool }
    }
}

impl NoteStore for PgNoteStore {
    /// Always `None`: contracts/sql has no `invoice` table yet, so every note takes Settings
    /// `default_issuer` (D-631; defects.md (a)). Runs no SQL.
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        Ok(None)
    }

    async fn series_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer: IssuerId,
        kind: NoteKind,
        fy: &str,
        seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        let key = [
            Param::I64(issuer.get()),
            code(kind_code(kind)),
            text(fy),
            Param::I64(i64::from(seed_next)),
        ];
        tx.execute(SERIES_SEED, &key).await?;
        let id = tx
            .fetch_i64(SERIES_LOCK, key.get(..3).unwrap_or_default())
            .await?
            .ok_or_else(|| internal("series row missing after upsert"))?;
        let next_no = next_no(tx, id).await?;
        Ok(SeriesRow { id, next_no })
    }

    async fn series_advance(
        &self,
        tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> Result<(), Error> {
        let params = [Param::I64(series_id), Param::I64(i64::from(n))];
        match tx.execute(SERIES_ADVANCE, &params).await? {
            0 => Err(series_conflict()),
            _ => Ok(()),
        }
    }

    async fn note_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        let n = &record.note;
        let source = match n.source {
            Source::Wa => "wa",
            Source::Ui => "ui",
            // sql/0200 `note.source` takes only `wa|ui`.
            _ => return Err(internal("note source must be wa or ui")),
        };
        let params = [
            Param::I64(n.issuer.get()),
            text(&n.fy),
            Param::Bool(n.settlement_id.is_some()),
            Param::I64(n.settlement_id.map_or(0, SettlementId::get)),
            Param::Text(Cow::Owned(date_text(n.note_date))),
            code(kind_code(n.kind)),
            Param::I64(n.party.get()),
            Param::I64(i64::from(n.booking_serial)),
            Param::Bool(n.reason.is_some()),
            text(n.reason.as_deref().unwrap_or_default()),
            Param::I64(n.qty.e4()),
            Param::I64(n.booked_mcx.paise()),
            Param::I64(n.sqoff_mcx.paise()),
            Param::I64(n.diff_per_kg.paise()),
            Param::I64(n.amount_rupee),
            code(direction_code(n.direction)),
            code(source),
            Param::Bool(n.note_number.is_some()),
            text(n.note_number.as_deref().unwrap_or_default()),
            code(status_code(n.status)),
            Param::Bool(n.supersedes.is_some()),
            Param::I64(n.supersedes.map_or(0, NoteId::get)),
            Param::Bool(n.reverses.is_some()),
            Param::I64(n.reverses.map_or(0, NoteId::get)),
        ];
        tx.fetch_i64(NOTE_INSERT, &params)
            .await?
            .map(NoteId::new)
            .ok_or_else(|| internal("note insert returned no id"))
    }

    async fn number_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        number: NumberRef,
        note: NoteId,
    ) -> Result<(), Error> {
        let params = [
            Param::I64(number.series_id),
            Param::I64(i64::from(number.n)),
            Param::I64(i64::from(number.rev)),
            Param::I64(note.get()),
        ];
        match tx.execute(NUMBER_INSERT, &params).await? {
            0 => Err(series_conflict()),
            _ => Ok(()),
        }
    }

    /// The lock is taken in `tx`; the row and its number are then read through the pool, before
    /// this txn writes them (module doc invariant; defects.md (b)).
    async fn note_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        if tx
            .fetch_i64(NOTE_LOCK, &[Param::I64(id.get())])
            .await?
            .is_none()
        {
            return Ok(None);
        }
        let row = sqlx::query(NOTE_LOCKED_READ)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .ok_or_else(|| internal("locked note not visible"))?;
        let record = note_record(&row)?;
        let series_id: Option<i64> = row.try_get("series_id").map_err(map)?;
        let number = match series_id {
            Some(series_id) => Some(NumberRef {
                series_id,
                n: row.try_get("n").map_err(map)?,
                rev: row.try_get("rev").map_err(map)?,
            }),
            None => None,
        };
        Ok(Some(LockedNote { record, number }))
    }

    async fn note_supersede(&self, tx: &mut Box<dyn Tx>, id: NoteId) -> Result<u64, Error> {
        tx.execute(NOTE_SUPERSEDE, &[Param::I64(id.get())]).await
    }

    async fn max_rev(&self, tx: &mut Box<dyn Tx>, series_id: i64, n: i32) -> Result<i16, Error> {
        let params = [Param::I64(series_id), Param::I64(i64::from(n))];
        tx.fetch_i64(MAX_REV, &params)
            .await?
            .and_then(|r| i16::try_from(r).ok())
            .ok_or_else(|| internal("note number has no rev"))
    }

    async fn burn(&self, tx: &mut Box<dyn Tx>, series_id: i64, n: i32) -> Result<u64, Error> {
        let params = [Param::I64(series_id), Param::I64(i64::from(n))];
        tx.execute(BURN, &params).await
    }

    async fn note_get(&self, id: NoteId) -> Result<Option<NoteRecord>, Error> {
        sqlx::query(NOTE_GET)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .map(|row| note_record(&row))
            .transpose()
    }

    async fn note_list(&self, filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        sqlx::query(NOTE_LIST)
            .bind(filter.kind.map(kind_code))
            .bind(filter.issuer.map(IssuerId::get))
            .bind(filter.fy.as_deref())
            .fetch_all(&self.pool)
            .await
            .map_err(map)?
            .iter()
            .map(note_record)
            .collect()
    }
}

// ---------------------------------------------------------------- PgSettleStore

/// `SettleStore` on Postgres (sql/0200 `settlement`, sql/0003 `trade`, 0005 `ask`, 0010 `event` and
/// `ledger_head`, 0011 `msg_claim`, 0012 `outbox`).
///
/// `ask_insert` also queues the ask's question as one `wa_reply` outbox row to the ask's
/// `chat_jid` in the caller's txn (CR-162), so a failed insert or a missing commit keeps neither.
/// The row's `ask_id` is the new ask (CR-165: the WA answer lookup finds an ask by its queued
/// question); `dest_class` stays NULL, as 0203 has producers insert it for the handoff to set.
#[derive(Clone)]
pub struct PgSettleStore {
    pool: PgPool,
}

impl PgSettleStore {
    /// Store over `pool`; the pool serves only the reads without `tx` and `stored`.
    pub fn new(pool: PgPool) -> PgSettleStore {
        PgSettleStore { pool }
    }
}

impl SettleStore for PgSettleStore {
    async fn ask_get(&self, ask: AskId) -> Result<Option<CutAsk>, Error> {
        let Some(row) = sqlx::query(ASK_GET)
            .bind(ask.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
        else {
            return Ok(None);
        };
        let chat_jid: String = row.try_get("chat_jid").map_err(map)?;
        let payload: String = row.try_get("payload").map_err(map)?;
        cut_ask_from(&payload, chat_jid).map(Some)
    }

    async fn trade_get(&self, trade: TradeId) -> Result<Option<TradeRow>, Error> {
        let Some(row) = sqlx::query(TRADE_GET)
            .bind(trade.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
        else {
            return Ok(None);
        };
        let version: i32 = row.try_get("version").map_err(map)?;
        let qty: i64 = row.try_get("qty").map_err(map)?;
        let party: i64 = row.try_get("counterparty_id").map_err(map)?;
        let serial: i32 = row.try_get("serial").map_err(map)?;
        let mcx: Option<i64> = row.try_get("mcx_paise").map_err(map)?;
        let premium: Option<i64> = row.try_get("premium_paise").map_err(map)?;
        trade_row(version, qty, party, serial, mcx, premium).map(Some)
    }

    async fn settlement_get(&self, id: SettlementId) -> Result<Option<Settlement>, Error> {
        sqlx::query(SETTLEMENT_GET)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .map(|row| settlement_from(&row))
            .transpose()
    }

    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error> {
        sqlx::query(SETTLEMENT_LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?
            .iter()
            .map(settlement_from)
            .collect()
    }

    async fn claim_lock(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<Option<ClaimRow>, Error> {
        let params = [text(key)];
        let Some(attempt) = tx.fetch_i64(CLAIM_LOCK, &params).await? else {
            return Ok(None);
        };
        let attempt_id =
            i32::try_from(attempt).map_err(|_| internal("msg_claim attempt_id out of range"))?;
        let state = match tx.fetch_i64(CLAIM_STATE, &params).await? {
            Some(0) => ClaimState::InProgress,
            Some(1) => ClaimState::Done,
            Some(2) => ClaimState::Failed,
            // An answer claim is never ASKED; `ClaimState` has no such variant.
            Some(3) => return Err(internal("answer claim is ASKED")),
            _ => return Err(internal("unknown msg_claim state")),
        };
        Ok(Some(ClaimRow { attempt_id, state }))
    }

    async fn trade_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        let id = [Param::I64(trade.get())];
        if tx.fetch_i64(TRADE_LOCK, &id).await?.is_none() {
            return Ok(None);
        }
        let missing = || internal("locked trade not visible");
        let version = tx
            .fetch_i64(TRADE_VERSION, &id)
            .await?
            .ok_or_else(missing)?;
        let qty = tx.fetch_i64(TRADE_QTY, &id).await?.ok_or_else(missing)?;
        let party = tx.fetch_i64(TRADE_PARTY, &id).await?.ok_or_else(missing)?;
        let serial = tx.fetch_i64(TRADE_SERIAL, &id).await?.ok_or_else(missing)?;
        let mcx = tx.fetch_i64(TRADE_MCX, &id).await?;
        let premium = tx.fetch_i64(TRADE_PREMIUM, &id).await?;
        let version = i32::try_from(version).map_err(|_| internal("trade version out of range"))?;
        let serial = i32::try_from(serial).map_err(|_| internal("trade serial out of range"))?;
        trade_row(version, qty, party, serial, mcx, premium).map(Some)
    }

    /// Read through the pool, no lock, before this txn writes a settlement (module doc
    /// invariant; defects.md (b)).
    async fn stored(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<(Settlement, Option<Note>)>, Error> {
        let Some(row) = sqlx::query(SETTLEMENT_OF_ASK)
            .bind(ask.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
        else {
            return Ok(None);
        };
        let settlement = settlement_from(&row)?;
        let note = sqlx::query(NOTE_OF_SETTLEMENT)
            .bind(settlement.id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .map(|row| note_record(&row).map(|r| r.note))
            .transpose()?;
        Ok(Some((settlement, note)))
    }

    async fn ask_state(&self, tx: &mut Box<dyn Tx>, ask: AskId) -> Result<Option<AskState>, Error> {
        match tx.fetch_i64(ASK_STATE, &[Param::I64(ask.get())]).await? {
            None => Ok(None),
            Some(0) => Ok(Some(AskState::Open)),
            Some(1) => Ok(Some(AskState::Answered)),
            Some(2) => Ok(Some(AskState::Expired)),
            Some(_) => Err(internal("unknown ask state")),
        }
    }

    async fn settlement_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        settlement: &Settlement,
    ) -> Result<SettlementId, Error> {
        let s = settlement;
        let params = [
            Param::I64(s.trade_id.get()),
            Param::I64(s.ask_id.get()),
            Param::Bool(s.cut_msg_id.is_some()),
            text(s.cut_msg_id.as_deref().unwrap_or_default()),
            Param::I64(s.qty.e4()),
            Param::I64(s.sell_net.paise()),
            Param::I64(s.buyback_net.paise()),
            Param::I64(s.diff_per_kg.paise()),
            Param::I64(s.sqoff_mcx.paise()),
            Param::I64(s.amount_rupee),
            Param::I64(i64::from(s.trade_version.get())),
            Param::Text(Cow::Owned(hex(&s.settle_dup_key))),
            Param::I64(i64::from(s.dup_ord)),
            Param::Text(Cow::Owned(date_text(s.today_ist))),
            Param::Text(Cow::Owned(rfc3339(s.at))),
        ];
        tx.fetch_i64(SETTLEMENT_INSERT, &params)
            .await?
            .map(SettlementId::new)
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::SettleDupHeld,
                    "a settlement with this settle_dup_key and dup_ord exists",
                )
            })
    }

    async fn ask_answer(&self, tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        tx.execute(ASK_ANSWER, &[Param::I64(ask.get())]).await
    }

    async fn claim_done(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        settlement: SettlementId,
    ) -> Result<u64, Error> {
        let result = json!({ "settlement_id": settlement.get() });
        let params = [
            text(key),
            Param::I64(i64::from(attempt_id)),
            Param::Text(Cow::Owned(result.to_string())),
        ];
        tx.execute(CLAIM_DONE, &params).await
    }

    /// RT1: the head row lock, then `last_hash` in four 8-byte chunks (the `Tx` port reads only
    /// `bigint`; defects.md (b)).
    async fn head_lock(&self, tx: &mut Box<dyn Tx>) -> Result<Head, Error> {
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
        Ok(Head {
            seq: EventSeq::new(seq),
            hash,
        })
    }

    async fn head_write(
        &self,
        tx: &mut Box<dyn Tx>,
        events: &[ChainedEvent],
        post: &DeliveryPost,
    ) -> Result<(), Error> {
        let Some(last) = events.last() else {
            return Err(internal("head write has no events"));
        };
        let rows: Vec<Value> = events.iter().map(event_json).collect();
        let payload = json!({
            "chat_jid": post.chat_jid,
            "mentions": post.mentions,
            "settlement_id": post.settlement.get(),
            "note_id": post.note.map(NoteId::get),
        });
        let count = i64::try_from(events.len()).map_err(|_| internal("too many events"))?;
        let mut mentions = String::new();
        for m in &post.mentions {
            let id = m.split('@').next().unwrap_or_default();
            let _ = write!(mentions, " @{id}");
        }
        let params = [
            Param::Text(Cow::Owned(Value::Array(rows).to_string())),
            Param::I64(last.seq.get()),
            Param::Text(Cow::Owned(hex(&last.hash))),
            Param::Text(Cow::Owned(payload.to_string())),
            Param::I64(count),
            Param::I64(post.settlement.get()),
            Param::Text(Cow::Owned(mentions)),
        ];
        match tx.execute(HEAD_WRITE, &params).await? {
            1 => Ok(()),
            _ => Err(internal("head write did not write every row")),
        }
    }

    async fn ask_series_lock(&self, tx: &mut Box<dyn Tx>) -> Result<SeriesRow, Error> {
        tx.execute(Q_SERIES_SEED, &[]).await?;
        let id = tx
            .fetch_i64(Q_SERIES_LOCK, &[])
            .await?
            .ok_or_else(|| internal("no issuer row for the Q series"))?;
        let next_no = next_no(tx, id).await?;
        Ok(SeriesRow { id, next_no })
    }

    async fn ask_expire(&self, tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        tx.execute(ASK_EXPIRE, &[Param::I64(ask.get())]).await
    }

    /// `ASK_INSERT`, then `ASK_OUTBOX` queues the question in the same txn with `ask_id` set
    /// (see [`PgSettleStore`]). A question row count other than 1 is `INTERNAL`.
    async fn ask_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        q_no: &str,
        ask: &CutAsk,
    ) -> Result<AskId, Error> {
        let payload = json!({
            "trade_id": ask.trade.get(),
            "trade_version": ask.trade_version.get(),
            "party_id": ask.party.get(),
            "booking_serial": ask.booking_serial,
            "qty_e4": ask.qty.e4(),
            "sell_net_paise": ask.sell_net.paise(),
            "sqoff_mcx_paise": ask.sqoff_mcx.map(Money::paise),
            "cut_msg_id": ask.cut_msg_id,
            "cut_sender": ask.cut_sender,
        });
        let params = [
            text(q_no),
            text(&ask.chat_jid),
            Param::Text(Cow::Owned(payload.to_string())),
        ];
        let id = tx
            .fetch_i64(ASK_INSERT, &params)
            .await?
            .map(AskId::new)
            .ok_or_else(|| internal("ask insert returned no id"))?;
        let question = [
            text(&ask.chat_jid),
            text(q_no),
            Param::I64(ask.trade.get()),
            Param::I64(ask.qty.e4()),
            Param::Bool(ask.sqoff_mcx.is_some()),
            Param::I64(ask.sqoff_mcx.map_or(0, Money::paise)),
            Param::I64(id.get()),
        ];
        match tx.execute(ASK_OUTBOX, &question).await? {
            1 => Ok(id),
            _ => Err(internal("ask question was not queued")),
        }
    }
}

// ---------------------------------------------------------------- TradeCutter

/// `Cutter` over M09 `toolaah_trade::cut_qty::cut_qty` with the M09 `CutStore` `C`; in prod `C`
/// is `toolaah_trade::pg::PgCutStore`.
pub struct TradeCutter<C> {
    store: C,
}

impl<C: CutStore> TradeCutter<C> {
    /// Adapter over `store`.
    pub fn new(store: C) -> TradeCutter<C> {
        TradeCutter { store }
    }
}

impl<C: CutStore> Cutter for TradeCutter<C> {
    /// The new `trade.qty`; `cut_qty` errors pass through unchanged.
    async fn cut(&self, tx: &mut Box<dyn Tx>, trade: TradeId, qty: Qty) -> Result<Qty, Error> {
        cut_qty(&self.store, tx, trade, qty)
            .await
            .map(|outcome| outcome.qty)
    }
}

// ---------------------------------------------------------------- hash rule

/// The settle's hash rule `H`: M02 `event_hash_v1(prev, seq, None, event)`, the rule the ledger
/// itself chains with (a settle event reverses nothing). Its error (an unknown future `Source` or
/// `ParseMethod`) is returned as it is, never replaced by a hash.
pub fn ledger_event_hash(prev: &Hash32, seq: EventSeq, event: &NewEvent) -> Result<Hash32, Error> {
    event_hash_v1(prev, seq, None, event, &Bump::new())
}

// ---------------------------------------------------------------- rows

/// `series.next_no` of a row this txn holds.
async fn next_no(tx: &mut Box<dyn Tx>, id: i64) -> Result<i32, Error> {
    tx.fetch_i64(SERIES_NEXT, &[Param::I64(id)])
        .await?
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| internal("series next_no unreadable"))
}

/// A `note` row of the shared column list, with `round_off` recomputed.
fn note_record(row: &PgRow) -> Result<NoteRecord, Error> {
    let get_i64 = |c: &str| row.try_get::<i64, _>(c).map_err(map);
    let get_opt = |c: &str| row.try_get::<Option<i64>, _>(c).map_err(map);
    let get_text = |c: &str| row.try_get::<String, _>(c).map_err(map);
    let note = Note {
        id: NoteId::new(get_i64("id")?),
        issuer: IssuerId::new(get_i64("issuer_id")?),
        fy: get_text("fy")?,
        settlement_id: get_opt("settlement_id")?.map(SettlementId::new),
        version: Version::new(row.try_get("version").map_err(map)?),
        supersedes: get_opt("supersedes_note_id")?.map(NoteId::new),
        reverses: get_opt("reverses_note_id")?.map(NoteId::new),
        note_date: ist_date(row, "note_y", "note_m", "note_d")?,
        kind: match get_text("kind")?.as_str() {
            "CN" => NoteKind::Cn,
            "DN" => NoteKind::Dn,
            _ => return Err(internal("unknown note kind")),
        },
        party: PartyId::new(get_i64("party_id")?),
        booking_serial: row.try_get("booking_serial").map_err(map)?,
        reason: row.try_get("reason").map_err(map)?,
        qty: Qty::from_e4(get_i64("qty")?),
        booked_mcx: Money::from_paise(get_i64("booked_mcx_paise")?),
        sqoff_mcx: Money::from_paise(get_i64("sqoff_mcx_paise")?),
        diff_per_kg: Money::from_paise(get_i64("diff_paise_per_kg")?),
        amount_rupee: get_i64("amount_rupee")?,
        direction: match get_text("direction")?.as_str() {
            "RECEIVABLE" => NoteDirection::Receivable,
            "PAYABLE" => NoteDirection::Payable,
            _ => return Err(internal("unknown note direction")),
        },
        source: match get_text("source")?.as_str() {
            "wa" => Source::Wa,
            "ui" => Source::Ui,
            _ => return Err(internal("unknown note source")),
        },
        note_number: row.try_get("note_number").map_err(map)?,
        status: match get_text("status")?.as_str() {
            "ISSUED" => NoteStatus::Issued,
            "SUPERSEDED" => NoteStatus::Superseded,
            "CANCELLED" => NoteStatus::Cancelled,
            _ => return Err(internal("unknown note status")),
        },
    };
    let round_off = round_off(&note)?;
    Ok(NoteRecord { note, round_off })
}

/// FR-45 round-off on read: `amount_rupee * 100 - trunc0(qty x diff_per_kg)`, sub-paise truncated
/// toward zero as settle `exact_paise` does (defects.md (e): per-kg basis only).
fn round_off(note: &Note) -> Result<Money, Error> {
    let overflow = || internal("note round-off overflows");
    let exact = value_at_rate(note.qty, note.diff_per_kg, PER_KG).map_err(|_| overflow())?;
    let unrounded = exact
        .numer()
        .checked_div(exact.denom())
        .and_then(|p| i64::try_from(p).ok())
        .ok_or_else(overflow)?;
    note.amount_rupee
        .checked_mul(100)
        .and_then(|r| r.checked_sub(unrounded))
        .map(Money::from_paise)
        .ok_or_else(overflow)
}

/// A `settlement` row of the shared column list.
fn settlement_from(row: &PgRow) -> Result<Settlement, Error> {
    let get_i64 = |c: &str| row.try_get::<i64, _>(c).map_err(map);
    Ok(Settlement {
        id: SettlementId::new(get_i64("id")?),
        trade_id: TradeId::new(get_i64("trade_id")?),
        ask_id: AskId::new(get_i64("ask_id")?),
        cut_msg_id: row.try_get("cut_msg_id").map_err(map)?,
        qty: Qty::from_e4(get_i64("qty")?),
        sell_net: Money::from_paise(get_i64("sell_net_paise")?),
        buyback_net: Money::from_paise(get_i64("buyback_net_paise")?),
        diff_per_kg: Money::from_paise(get_i64("diff_paise_per_kg")?),
        sqoff_mcx: Money::from_paise(get_i64("sqoff_mcx_paise")?),
        amount_rupee: get_i64("amount_rupee")?,
        trade_version: Version::new(row.try_get("trade_version").map_err(map)?),
        settle_dup_key: row.try_get("settle_dup_key").map_err(map)?,
        dup_ord: row.try_get("dup_ord").map_err(map)?,
        today_ist: ist_date(row, "today_y", "today_m", "today_d")?,
        at: UtcTime::from_unix_micros(get_i64("at_us")?),
    })
}

fn ist_date(row: &PgRow, y: &str, m: &str, d: &str) -> Result<IstDate, Error> {
    let part = |c: &str| row.try_get::<i32, _>(c).map_err(map);
    let small = |v: i32| u8::try_from(v).map_err(|_| internal("date out of range"));
    Ok(IstDate {
        year: part(y)?,
        month: small(part(m)?)?,
        day: small(part(d)?)?,
    })
}

/// `TradeRow` with `sell_net = mcx_paise + premium_paise`; an unpriced trade is refused, never 0.
fn trade_row(
    version: i32,
    qty: i64,
    party: i64,
    serial: i32,
    mcx: Option<i64>,
    premium: Option<i64>,
) -> Result<TradeRow, Error> {
    let (Some(mcx), Some(premium)) = (mcx, premium) else {
        let rule = "trade has no mcx_paise or premium_paise; it cannot be settled";
        let mut e = Error::new(ErrorCode::Validation, rule);
        e.fields.push(FieldErr::new("trade", rule));
        return Err(e);
    };
    let sell_net = Money::from_paise(mcx)
        .checked_add(Money::from_paise(premium))
        .map_err(|_| internal("trade sell net overflows"))?;
    Ok(TradeRow {
        version: Version::new(version),
        qty: Qty::from_e4(qty),
        party: PartyId::new(party),
        booking_serial: serial,
        sell_net,
    })
}

/// The `settle_prem` payload written by `ask_insert`; any missing or mistyped key is `INTERNAL`.
fn cut_ask_from(payload: &str, chat_jid: String) -> Result<CutAsk, Error> {
    let bad = || internal("settle_prem ask payload is malformed");
    let v: Value = serde_json::from_str(payload).map_err(|_| bad())?;
    let field = |k: &str| v.get(k).ok_or_else(bad);
    let int = |k: &str| field(k)?.as_i64().ok_or_else(bad);
    let int32 = |k: &str| int(k).and_then(|n| i32::try_from(n).map_err(|_| bad()));
    let opt_int = |k: &str| match field(k)? {
        Value::Null => Ok(None),
        x => x.as_i64().map(Some).ok_or_else(bad),
    };
    let opt_text = |k: &str| match field(k)? {
        Value::Null => Ok(None),
        x => x.as_str().map(|s| Some(s.to_owned())).ok_or_else(bad),
    };
    Ok(CutAsk {
        trade: TradeId::new(int("trade_id")?),
        trade_version: Version::new(int32("trade_version")?),
        party: PartyId::new(int("party_id")?),
        booking_serial: int32("booking_serial")?,
        qty: Qty::from_e4(int("qty_e4")?),
        sell_net: Money::from_paise(int("sell_net_paise")?),
        sqoff_mcx: opt_int("sqoff_mcx_paise")?.map(Money::from_paise),
        cut_msg_id: opt_text("cut_msg_id")?,
        cut_sender: opt_text("cut_sender")?.ok_or_else(bad)?,
        chat_jid,
    })
}

/// One `jsonb_to_recordset` element of `HEAD_WRITE`.
fn event_json(c: &ChainedEvent) -> Value {
    let e = &c.event;
    let parse = e.parse.as_ref().map(|p| {
        let method = match p.method {
            ParseMethod::Code => "code",
            _ => "ai",
        };
        json!({
            "method": method,
            "provider": p.provider,
            "model": p.model,
            "prompt_ver": p.prompt_ver,
            "schema_ver": p.schema_ver,
            "rules_ver": p.rules_ver,
            "latency_ms": p.latency_ms,
        })
        .to_string()
    });
    let source = match e.source {
        Source::Wa => "wa",
        Source::Ui => "ui",
        _ => "system",
    };
    json!({
        "seq": c.seq.get(),
        "prev_hash": hex(&c.prev_hash),
        "hash": hex(&c.hash),
        "at": rfc3339(e.at),
        "actor": e.actor,
        "source": source,
        "action": e.action,
        "object_type": e.object_type,
        "object_id": e.object_id,
        "before": e.before,
        "after": e.after,
        "version": e.version.get(),
        "msg_id": e.msg_id,
        "parse": parse,
        "unit_snapshot": e.unit_snapshot,
        "asset_sha256": e.asset_sha256.map(|h| hex(&h)),
    })
}

// ---------------------------------------------------------------- values

fn text(s: &str) -> Param {
    Param::Text(Cow::Owned(s.to_owned()))
}

fn code(s: &'static str) -> Param {
    Param::Text(Cow::Borrowed(s))
}

fn kind_code(k: NoteKind) -> &'static str {
    match k {
        NoteKind::Cn => "CN",
        NoteKind::Dn => "DN",
    }
}

fn direction_code(d: NoteDirection) -> &'static str {
    match d {
        NoteDirection::Receivable => "RECEIVABLE",
        NoteDirection::Payable => "PAYABLE",
    }
}

fn status_code(s: NoteStatus) -> &'static str {
    match s {
        NoteStatus::Issued => "ISSUED",
        NoteStatus::Superseded => "SUPERSEDED",
        NoteStatus::Cancelled => "CANCELLED",
    }
}

/// `YYYY-MM-DD`, cast `::date` in SQL.
fn date_text(d: IstDate) -> String {
    let mut s = String::with_capacity(10);
    // Writing to a `String` cannot fail.
    let _ = write!(s, "{:04}-{:02}-{:02}", d.year, d.month, d.day);
    s
}

/// `YYYY-MM-DDTHH:MM:SS.ffffffZ` of a UTC instant, cast `::timestamptz` in SQL.
fn rfc3339(t: UtcTime) -> String {
    let micros = t.unix_micros();
    let secs = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (proleptic Gregorian, H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let mut s = String::with_capacity(27);
    // Writing to a `String` cannot fail.
    let _ = write!(
        s,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{frac:06}Z",
        sod / 3_600,
        sod % 3_600 / 60,
        sod % 60
    );
    s
}

/// Lowercase hex, read by `decode(.., 'hex')` in SQL.
fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        // Writing to a `String` cannot fail.
        let _ = write!(s, "{b:02x}");
    }
    s
}

// ---------------------------------------------------------------- errors

/// Maps a pool-path sqlx error to a port error with a fixed detail.
fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "database is busy"),
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("55P03") => Error::new(ErrorCode::Busy, "database is busy"),
            Some("40001" | "40P01") => {
                Error::new(ErrorCode::RetryExhausted, "database transaction conflicted")
            }
            _ => internal("database error"),
        },
        _ => internal("database error"),
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

fn series_conflict() -> Error {
    Error::new(ErrorCode::SeriesConflict, "note series number is taken")
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::error::Error as StdError;
    use std::fmt;

    use sqlx::error::{DatabaseError, ErrorKind};
    use toolaah_ports::{ErrorCode, UtcTime};

    use super::{hex, map, rfc3339};

    /// A DB error with a SQLSTATE and a message that must never leak.
    #[derive(Debug)]
    struct FakeDb {
        code: &'static str,
    }

    const SECRET: &str = "Key (reason)=('; DROP TABLE note; --) already exists";

    impl fmt::Display for FakeDb {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(SECRET)
        }
    }

    impl StdError for FakeDb {}

    impl DatabaseError for FakeDb {
        fn message(&self) -> &str {
            SECRET
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.code))
        }

        fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
            self
        }

        fn kind(&self) -> ErrorKind {
            ErrorKind::Other
        }
    }

    fn db(code: &'static str) -> sqlx::Error {
        sqlx::Error::Database(Box::new(FakeDb { code }))
    }

    fn code_of(e: sqlx::Error) -> ErrorCode {
        let err = map(e);
        assert!(!err.detail.contains("DROP"), "{err:?}");
        assert!(!err.detail.contains("Key"), "{err:?}");
        assert!(err.fields.is_empty(), "{err:?}");
        err.code
    }

    #[test]
    fn pool_timeout_and_lock_timeout_are_busy() {
        assert_eq!(code_of(sqlx::Error::PoolTimedOut), ErrorCode::Busy);
        assert_eq!(code_of(db("55P03")), ErrorCode::Busy);
    }

    #[test]
    fn serialization_and_deadlock_are_retry_exhausted() {
        assert_eq!(code_of(db("40001")), ErrorCode::RetryExhausted);
        assert_eq!(code_of(db("40P01")), ErrorCode::RetryExhausted);
    }

    #[test]
    fn unknown_sqlstate_and_other_errors_are_internal() {
        assert_eq!(code_of(db("XX000")), ErrorCode::Internal);
        assert_eq!(code_of(db("23505")), ErrorCode::Internal);
        assert_eq!(code_of(sqlx::Error::RowNotFound), ErrorCode::Internal);
        assert_eq!(map(db("XX000")).detail, "database error");
    }

    #[test]
    fn rfc3339_and_hex_text() {
        assert_eq!(
            rfc3339(UtcTime::from_unix_micros(0)),
            "1970-01-01T00:00:00.000000Z"
        );
        // 2026-11-10 06:00:00.123456 UTC (11:30 IST).
        assert_eq!(
            rfc3339(UtcTime::from_unix_micros(1_794_290_400_123_456)),
            "2026-11-10T06:00:00.123456Z"
        );
        assert_eq!(
            rfc3339(UtcTime::from_unix_micros(951_782_400_000_000)),
            "2000-02-29T00:00:00.000000Z"
        );
        assert_eq!(
            rfc3339(UtcTime::from_unix_micros(-1)),
            "1969-12-31T23:59:59.999999Z"
        );
        assert_eq!(hex(&[0x00, 0xab, 0xFF]), "00abff");
    }
}
