//! CR-082 DO-to-invoice link (ADR-024 amended 07-12 06:45): the one trade-to-invoice resolver that
//! `invoice_no`, `facts`, the pack `replay` (CR-095) and `insert_do` share, the pack txn's lock
//! statements, and the conflict alert (2019 `INVOICE_STATE`) written after the pack txn is dropped.

use sqlx::PgExecutor;
use toolaah_ports::{Clock, Db, Error, ErrorCode, Ledger, NewEvent, Param, Source};
use toolaah_types::Version;

use super::error::{DO_INVOICE_CONFLICT, invoice_state_conflict, map};
use super::series::{SERIES_INSERT_SQL, SERIES_LOCK_SQL};

/// Current invoices of the trades in `$1`: by `invoice.booking_id` and by `invoice_line.trade_id`,
/// `is_current` only, with how many of the trades each one covers.
pub const RESOLVE_SQL: &str = "SELECT m.invoice_id, count(DISTINCT m.trade_id) FROM (SELECT id AS invoice_id, booking_id AS trade_id FROM invoice WHERE is_current AND booking_id = ANY($1) UNION SELECT l.invoice_id, l.trade_id FROM invoice_line l JOIN invoice i ON i.id = l.invoice_id WHERE i.is_current AND l.trade_id = ANY($1)) m GROUP BY m.invoice_id ORDER BY m.invoice_id";

/// Pack step 1: the DO's trades, exclusive, in one statement (no FOR SHARE then upgrade).
pub const TRADE_LOCK_SQL: &str = "SELECT id FROM trade WHERE id = ANY($1) ORDER BY id FOR UPDATE";
/// Pack step 3: the DO `doc` row.
pub const DOC_INSERT_SQL: &str = "INSERT INTO doc (kind, issuer_id, vault_id, number, current_ver) VALUES ('DO', $1, $2, $3, 1) RETURNING id";
/// Pack step 3: v1 ISSUED; returns the snapshot's `invoice_no` for the step 4 check.
pub const DOC_VERSION_INSERT_SQL: &str = "INSERT INTO doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) VALUES ($1, 1, sha256(convert_to($2, 'UTF8')), 'ISSUED', 0, $2::jsonb) RETURNING id, snapshot ->> 'invoice_no'";
/// Pack step 4: the resolved invoice row, exclusive.
pub const INVOICE_LOCK_SQL: &str =
    "SELECT id, invoice_no, do_id FROM invoice WHERE id = $1 AND is_current FOR UPDATE";
/// Pack step 5: the DO number, after the `series` lock.
pub const DO_NUMBER_INSERT_SQL: &str = "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($1, $2, $3, 'ISSUED', $4)";
/// Pack step 6: the `do_id` stamp on the row locked in step 4, only while `do_id` is unset; 0 rows
/// (already linked to any DO) is the conflict.
pub const INVOICE_STAMP_SQL: &str = "UPDATE invoice SET do_id = $2, version = version + 1 WHERE id = $1 AND is_current AND do_id IS NULL";

/// Every locking statement of the pack txn (`PgDoStore::insert_do`) in run order, F8
/// (`contracts/sql/lock_order.txt`): trade, doc, doc_version, invoice, series (create then lock),
/// do_number (after `series`), then the `invoice` UPDATE that stamps `do_id` while it is unset, a
/// re-touch of the locked row.
pub const PACK_LOCK_SEQUENCE: &[&str] = &[
    TRADE_LOCK_SQL,
    DOC_INSERT_SQL,
    DOC_VERSION_INSERT_SQL,
    INVOICE_LOCK_SQL,
    SERIES_INSERT_SQL,
    SERIES_LOCK_SQL,
    DO_NUMBER_INSERT_SQL,
    INVOICE_STAMP_SQL,
];

/// Unlocked read of a resolved invoice: number and linked DO.
pub(super) const INVOICE_READ_SQL: &str = "SELECT invoice_no, do_id FROM invoice WHERE id = $1";

/// Unlocked read of a resolved invoice's issuer, the DO series issuer (CR-103). `issuer_id` is
/// immutable (sql/0221 triggers), so the row locked later carries the same value.
pub(super) const INVOICE_ISSUER_SQL: &str = "SELECT issuer_id FROM invoice WHERE id = $1";

/// Alert payload and the invoice's version, built in SQL (this crate has no JSON library).
const ALERT_PAYLOAD_SQL: &str = "SELECT jsonb_build_object('kind', 'do_invoice_conflict', 'invoice_id', id, 'invoice_no', invoice_no, 'linked_do_id', do_id, 'trade_ids', to_jsonb($2::bigint[]))::text, version FROM invoice WHERE id = $1";

/// LKS group notice; byte for byte `toolaah_docs::invoice::sql::OUTBOX_NOTIFY_LKS` (a test checks
/// the copy). Never to the supplier (FR-133 untouched).
pub const OUTBOX_NOTIFY_LKS: &str =
    "INSERT INTO outbox (kind, dest_class, payload) VALUES ('wa_reply', 'lks_group', $1::jsonb)";

/// What the trades resolve to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    /// No current invoice covers every trade (none, or partial).
    Unlinked,
    /// Two or more distinct current invoices.
    Ambiguous,
    /// Exactly one current invoice covers every trade.
    Linked(i64),
}

/// Runs [`RESOLVE_SQL`] for `trade_ids` (distinct). Reads only; takes no row lock.
pub(super) async fn resolve<'e>(ex: impl PgExecutor<'e>, trade_ids: &[i64]) -> Result<Link, Error> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(RESOLVE_SQL)
        .bind(trade_ids)
        .fetch_all(ex)
        .await
        .map_err(map)?;
    let want = i64::try_from(trade_ids.len())
        .map_err(|_| Error::new(ErrorCode::Internal, "too many trades"))?;
    Ok(match rows.as_slice() {
        [] => Link::Unlinked,
        [(id, covered)] if *covered == want => Link::Linked(*id),
        [_] => Link::Unlinked,
        _ => Link::Ambiguous,
    })
}

/// The trade ids as `bigint`s, ascending and distinct.
pub(super) fn distinct_ids(trade_ids: &[toolaah_types::TradeId]) -> Vec<i64> {
    let mut ids: Vec<i64> = trade_ids.iter().map(|t| t.get()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The ports the conflict alert writes through.
pub(super) struct Alert<'a> {
    pub pool: &'a sqlx::PgPool,
    pub db: &'a dyn Db,
    pub ledger: &'a dyn Ledger,
    pub clock: &'a dyn Clock,
}

impl Alert<'_> {
    /// Writes the conflict alert in one new txn (one LKS outbox row, one `do_invoice_conflict`
    /// event) and returns the conflict error; the alert txn's own error if it fails. Call only
    /// after the pack txn is dropped, or before any write.
    pub(super) async fn conflict(&self, invoice_id: i64, trade_ids: &[i64]) -> Error {
        match self.write(invoice_id, trade_ids).await {
            Ok(()) => invoice_state_conflict(),
            Err(e) => e,
        }
    }

    async fn write(&self, invoice_id: i64, trade_ids: &[i64]) -> Result<(), Error> {
        let (payload, version): (String, i32) = sqlx::query_as(ALERT_PAYLOAD_SQL)
            .bind(invoice_id)
            .bind(trade_ids)
            .fetch_optional(self.pool)
            .await
            .map_err(map)?
            .ok_or_else(|| Error::new(ErrorCode::Internal, "conflicting invoice row is missing"))?;
        let mut tx = self.db.tx().await?;
        tx.execute(OUTBOX_NOTIFY_LKS, &[Param::Text(payload.clone().into())])
            .await?;
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            "system",
            Source::System,
            DO_INVOICE_CONFLICT,
            "invoice",
            invoice_id.to_string(),
            Version::new(version),
        );
        event.after = Some(payload);
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await
    }
}
