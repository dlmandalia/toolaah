//! Read-only row checks: `psql` inside the primary container through
//! `docker compose exec -T` (SELECT only; no crate dependency, no product
//! hook). Columns follow the G4-PASS DDL `04-lld/08-delta-v042-data.md` §1
//! (`booking_post`, `booking_alert`, `outbox` booking columns, `trade.
//! booking_post_id`). Timestamps are read as microseconds since the epoch.
//!
//! Contract assumptions (adjust here only): the primary service is
//! `toolaah-postgres`, the database `toolaah_test` (03-hld-test.md §2), and
//! the container's local socket admits [`DB_USER`].

use super::ops::{Cmd, compose_cmd, run};
use crate::outbound::api::{E2eError, R, fail};

pub const DB_SERVICE: &str = "toolaah-postgres";
pub const DB_NAME: &str = "toolaah_test";
pub const DB_USER: &str = "postgres";
/// How `psql` prints SQL NULL here (never a legal value of a read column).
pub const NULL: &str = "<null>";

/// `docker compose -f compose.test.yml exec -T toolaah-postgres psql ...`:
/// unaligned, tuples only, `|`-separated, stops on the first error.
pub fn psql_cmd(sql: &str) -> Cmd {
    let null = format!("null={NULL}");
    compose_cmd(&[
        "exec",
        "-T",
        DB_SERVICE,
        "psql",
        "-X",
        "-A",
        "-t",
        "-q",
        "-F",
        "|",
        "-P",
        &null,
        "-v",
        "ON_ERROR_STOP=1",
        "-U",
        DB_USER,
        "-d",
        DB_NAME,
        "-c",
        sql,
    ])
}

pub type Row = Vec<Option<String>>;

/// `psql -A -t -F '|'` output to rows; [`NULL`] becomes `None`.
pub fn parse_rows(out: &str) -> Vec<Row> {
    out.lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .map(|l| {
            l.split('|')
                .map(|c| (c != NULL).then(|| c.to_string()))
                .collect()
        })
        .collect()
}

pub fn query(sql: &str) -> R<Vec<Row>> {
    Ok(parse_rows(&run(&psql_cmd(sql))?))
}

fn cell<'a>(row: &'a Row, i: usize, what: &str) -> R<Option<&'a str>> {
    row.get(i)
        .map(|c| c.as_deref())
        .ok_or_else(|| E2eError(format!("db row has no column {i} ({what}): {row:?}")))
}

fn req_i64(row: &Row, i: usize, what: &str) -> R<i64> {
    match cell(row, i, what)? {
        Some(s) => s
            .parse()
            .map_err(|e| E2eError(format!("{what} = {s:?} is not an integer: {e}"))),
        None => fail(format!("{what} is NULL: {row:?}")),
    }
}

fn opt_i64(row: &Row, i: usize, what: &str) -> R<Option<i64>> {
    match cell(row, i, what)? {
        Some(s) => s
            .parse()
            .map(Some)
            .map_err(|e| E2eError(format!("{what} = {s:?} is not an integer: {e}"))),
        None => Ok(None),
    }
}

fn opt_str(row: &Row, i: usize, what: &str) -> R<Option<String>> {
    Ok(cell(row, i, what)?.map(str::to_string))
}

fn opt_bool(row: &Row, i: usize, what: &str) -> R<Option<bool>> {
    match cell(row, i, what)? {
        Some("t") => Ok(Some(true)),
        Some("f") => Ok(Some(false)),
        Some(s) => fail(format!("{what} = {s:?} is not a boolean")),
        None => Ok(None),
    }
}

/// One `booking_post` row plus the counts the suite asserts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bp {
    pub id: i64,
    pub state: String,
    pub auto_attempts: i64,
    pub manual_resends: i64,
    pub attempt_seq: i64,
    pub version: i64,
    pub ack_kind: Option<String>,
    pub acked_by: Option<String>,
    pub seen_in_group: Option<bool>,
    pub ack_at_us: Option<i64>,
    pub posted_at_us: Option<i64>,
    pub chat_jid: String,
    /// `trade` rows with this `booking_post_id` (the "entry" count).
    pub trades: i64,
    /// Live (`NEW`/`CLAIMED`) booking outbox rows of this post.
    pub live_outbox: i64,
    /// Unretired `booking_alert` rows of kind `held`.
    pub held_alerts: i64,
}

const US: &str = "(extract(epoch from {c}) * 1000000)::bigint";

fn us(col: &str) -> String {
    US.replace("{c}", col)
}

pub fn bp_sql(id: i64) -> String {
    format!(
        "SELECT bp.id, bp.state, bp.auto_attempts, bp.manual_resends, bp.attempt_seq, \
         bp.version, bp.ack_kind, bp.acked_by, bp.seen_in_group, {}, {}, bp.chat_jid, \
         (SELECT count(*) FROM trade t WHERE t.booking_post_id = bp.id), \
         (SELECT count(*) FROM outbox o WHERE o.booking_post_id = bp.id \
            AND o.kind = 'booking_post' AND o.state IN ('NEW','CLAIMED')), \
         (SELECT count(*) FROM booking_alert a WHERE a.booking_post_id = bp.id \
            AND a.kind = 'held' AND a.retired_at IS NULL) \
         FROM booking_post bp WHERE bp.id = {id}",
        us("bp.ack_at"),
        us("bp.posted_at"),
    )
}

pub fn parse_bp(row: &Row) -> R<Bp> {
    Ok(Bp {
        id: req_i64(row, 0, "id")?,
        state: opt_str(row, 1, "state")?.ok_or_else(|| E2eError("state is NULL".into()))?,
        auto_attempts: req_i64(row, 2, "auto_attempts")?,
        manual_resends: req_i64(row, 3, "manual_resends")?,
        attempt_seq: req_i64(row, 4, "attempt_seq")?,
        version: req_i64(row, 5, "version")?,
        ack_kind: opt_str(row, 6, "ack_kind")?,
        acked_by: opt_str(row, 7, "acked_by")?,
        seen_in_group: opt_bool(row, 8, "seen_in_group")?,
        ack_at_us: opt_i64(row, 9, "ack_at")?,
        posted_at_us: opt_i64(row, 10, "posted_at")?,
        chat_jid: opt_str(row, 11, "chat_jid")?.unwrap_or_default(),
        trades: req_i64(row, 12, "trade count")?,
        live_outbox: req_i64(row, 13, "live outbox count")?,
        held_alerts: req_i64(row, 14, "held alert count")?,
    })
}

pub fn bp(id: i64) -> R<Bp> {
    let rows = query(&bp_sql(id))?;
    match rows.as_slice() {
        [row] => parse_bp(row),
        _ => fail(format!("booking_post {id}: expected 1 row, got {rows:?}")),
    }
}

/// One booking outbox row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub id: i64,
    pub attempt_no: i64,
    pub state: String,
}

pub fn outbox_rows(bp: i64) -> R<Vec<OutboxRow>> {
    query(&format!(
        "SELECT id, attempt_no, state FROM outbox \
         WHERE booking_post_id = {bp} AND kind = 'booking_post' ORDER BY attempt_no, id"
    ))?
    .iter()
    .map(|r| {
        Ok(OutboxRow {
            id: req_i64(r, 0, "outbox.id")?,
            attempt_no: req_i64(r, 1, "outbox.attempt_no")?,
            state: opt_str(r, 2, "outbox.state")?.unwrap_or_default(),
        })
    })
    .collect()
}

/// DB `clock_timestamp()` in microseconds since the epoch.
pub fn now_us() -> R<i64> {
    let rows = query(&format!("SELECT {}", us("clock_timestamp()")))?;
    match rows.first() {
        Some(r) => req_i64(r, 0, "clock_timestamp"),
        None => fail("SELECT clock_timestamp() gave no row"),
    }
}

/// `booking_post` ids created at or after `since_us` (DB clock), by id.
/// Under the stack lock nothing else confirms bookings.
pub fn bp_ids_since(since_us: i64) -> R<Vec<i64>> {
    query(&format!(
        "SELECT id FROM booking_post WHERE {} >= {since_us} ORDER BY id",
        us("created_at")
    ))?
    .iter()
    .map(|r| req_i64(r, 0, "booking_post.id"))
    .collect()
}

/// Booking outbox rows created at or after `since_us`.
pub fn booking_outbox_since(since_us: i64) -> R<i64> {
    let rows = query(&format!(
        "SELECT count(*) FROM outbox WHERE kind = 'booking_post' AND {} >= {since_us}",
        us("created_at")
    ))?;
    match rows.first() {
        Some(r) => req_i64(r, 0, "count"),
        None => fail("count(*) gave no row"),
    }
}

/// `booking_post` ids whose `idem_key` or payload text contains `needle`
/// (a WA msg id the test generated, hex only).
pub fn bp_ids_mentioning(needle: &str) -> R<Vec<i64>> {
    if !needle
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return fail(format!("refusing to search for {needle:?}"));
    }
    query(&format!(
        "SELECT id FROM booking_post WHERE idem_key LIKE '%{needle}%' \
         OR payload::text LIKE '%{needle}%' ORDER BY id"
    ))?
    .iter()
    .map(|r| req_i64(r, 0, "booking_post.id"))
    .collect()
}
