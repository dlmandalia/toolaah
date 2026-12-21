//! The invoice txns as `toolaah_app` runs them, for the races, the lock-order probe and the bench:
//! the `toolaah_docs::invoice::sql` statements in the `plan.rs` order (`INGEST_PLAN`,
//! `FIRST_CURRENT_PLAN`, `CONFIRM_UI_PLAN` `sheet_not_posted`), taking the `txn.rs` branches
//! (`first_current`, `confirm`) and the toolaah-notes `invoice_adjust::adjust` steps. toolaah-docs
//! has no PostgreSQL `InvoiceStore`, so the binds are done here. A [`Ctx`] adds the race barrier
//! and the `clock_timestamp()` reads, or the `pg_locks` probe; the bench runs with neither.

use std::sync::Arc;

use sqlx::encode::IsNull;
use sqlx::error::BoxDynError;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgArgumentBuffer, PgRow, PgTypeInfo};
use sqlx::{PgConnection, Postgres, Row};
use tokio::sync::Barrier;
use toolaah_docs::invoice::sql;

use crate::harness::{exec, received, scalar, sqlstate};

/// The actor on every adjust row.
pub const ACTOR: &str = "cr198";
/// The ingest `document_date`, 2026-12-01, as days since 2000-01-01 (the PostgreSQL DATE wire form).
const DOC_DATE: PgDate = PgDate(9831);
/// The ingest payload: two bars, so `INVOICE_BAR_INSERT` writes rows.
pub const INGEST_PAYLOAD: &str =
    r#"{"bars":[{"bar_no":"B1","weight":10000},{"bar_no":"B2","weight":20000}]}"#;

/// Every plan statement a runner takes, by its `sql.rs` name (the probe's step labels).
const NAMES: &[(&str, &str)] = &[
    ("INVOICE_READ", sql::INVOICE_READ),
    ("TRADE_SHARE", sql::TRADE_SHARE),
    ("INVOICE_INSERT", sql::INVOICE_INSERT),
    ("INVOICE_BAR_INSERT", sql::INVOICE_BAR_INSERT),
    ("LEDGER_HEAD", sql::LEDGER_HEAD),
    ("INVOICE_LOCK_RECEIVED", sql::INVOICE_LOCK_RECEIVED),
    ("SAVEPOINT_FIRST_CURRENT", sql::SAVEPOINT_FIRST_CURRENT),
    ("INVOICE_FIRST_CURRENT_CAS", sql::INVOICE_FIRST_CURRENT_CAS),
    ("ROLLBACK_FIRST_CURRENT", sql::ROLLBACK_FIRST_CURRENT),
    ("OUTBOX_NOTIFY_LKS", sql::OUTBOX_NOTIFY_LKS),
    ("INVOICE_LOCK_PAIR", sql::INVOICE_LOCK_PAIR),
    ("BIND_PROMPT_SHARE", sql::BIND_PROMPT_SHARE),
    ("DO_CURRENT_REV", sql::DO_CURRENT_REV),
    ("INVOICE_SUPERSEDE_OLD_CAS", sql::INVOICE_SUPERSEDE_OLD_CAS),
    ("INVOICE_CURRENT_NEW_CAS", sql::INVOICE_CURRENT_NEW_CAS),
    ("SETTLEMENT_SHARE", sql::SETTLEMENT_SHARE),
    ("ADJUST_READ", sql::ADJUST_READ),
    ("NOTE_LOCK_BY_REF", sql::NOTE_LOCK_BY_REF),
    ("NOTE_ADJUST", sql::NOTE_ADJUST),
    ("ADJUST_INSERT", sql::ADJUST_INSERT),
];

/// The `sql.rs` name of `stmt`.
pub fn name(stmt: &str) -> &'static str {
    NAMES
        .iter()
        .find(|(_, s)| *s == stmt)
        .map_or("UNKNOWN", |(n, _)| n)
}

/// A PostgreSQL DATE bind (days since 2000-01-01); sqlx has no date type without chrono or time.
struct PgDate(i32);

impl sqlx::Type<Postgres> for PgDate {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(1082))
    }
}

impl sqlx::Encode<'_, Postgres> for PgDate {
    fn encode_by_ref(&self, buf: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        self.0.encode_by_ref(buf)
    }
}

/// `clock_timestamp()` in microseconds since the epoch, read in the caller's txn.
async fn clock(c: &mut PgConnection) -> Result<i64, String> {
    sqlx::query_scalar("select (extract(epoch from clock_timestamp()) * 1000000)::bigint")
        .fetch_one(c)
        .await
        .map_err(|e| format!("clock_timestamp: {e}"))
}

/// `<NAME>: <SQLSTATE> <error>` of a failed statement.
fn fail(stmt: &str) -> impl Fn(sqlx::Error) -> String + '_ {
    move |e| {
        let code = sqlstate(&e).unwrap_or_default();
        format!("{}: {code} {e}", name(stmt))
    }
}

/// Records a backend's `pg_locks` after each statement, from a second (owner) connection.
pub struct LockProbe {
    owner: PgConnection,
    pid: i32,
    step: usize,
    seen: Vec<String>,
    /// `(table, id)` in first-lock order: the row ids the step returned for that table, or `0`
    /// when the statement returns no row id (a relation lock only, e.g. an INSERT with no
    /// RETURNING, or a FOR SHARE that matched no row).
    pub seq: Vec<(String, i64)>,
    /// The raw snapshots, one block per step.
    pub text: String,
}

/// Relation lock modes from `RowShareLock` up (pg_locks `mode`).
const ROW_SHARE_OR_STRONGER: &[&str] = &[
    "RowShareLock",
    "RowExclusiveLock",
    "ShareUpdateExclusiveLock",
    "ShareLock",
    "ShareRowExclusiveLock",
    "ExclusiveLock",
    "AccessExclusiveLock",
];

impl LockProbe {
    /// Watches `app`'s backend from `owner`.
    pub async fn new(owner: PgConnection, app: &mut PgConnection, label: &str) -> LockProbe {
        let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
            .fetch_one(app)
            .await
            .unwrap();
        LockProbe {
            owner,
            pid,
            step: 0,
            seen: Vec::new(),
            seq: Vec::new(),
            text: format!("== {label} (toolaah_app backend pid {pid})\n"),
        }
    }

    async fn snap(&mut self, stmt: &str, ids: &[(&str, &[i64])]) {
        self.step += 1;
        let rows = sqlx::query(
            "select c.relname::text, l.mode, l.granted from pg_locks l \
             join pg_class c on c.oid = l.relation \
             where l.locktype = 'relation' and l.pid = $1 \
             and l.database = (select oid from pg_database where datname = current_database()) \
             and c.relkind = 'r' and l.mode = any($2) order by c.relname, l.mode",
        )
        .bind(self.pid)
        .bind(ROW_SHARE_OR_STRONGER)
        .fetch_all(&mut self.owner)
        .await
        .unwrap();
        self.text
            .push_str(&format!("-- step {} {}\n", self.step, name(stmt)));
        for r in &rows {
            let (rel, mode, granted): (String, String, bool) = (r.get(0), r.get(1), r.get(2));
            self.text
                .push_str(&format!("   {rel} {mode} granted={granted}\n"));
            if self.seen.contains(&rel) {
                continue;
            }
            self.seen.push(rel.clone());
            match ids.iter().find(|(t, _)| *t == rel).map(|(_, v)| *v) {
                Some(v) if !v.is_empty() => self.seq.extend(v.iter().map(|id| (rel.clone(), *id))),
                _ => self.seq.push((rel, 0)),
            }
        }
    }
}

/// Per-txn options: the race barrier with the two clock reads, the lock probe, and the statements
/// run, in order.
#[derive(Default)]
pub struct Ctx {
    barrier: Option<Arc<Barrier>>,
    waits: u8,
    /// `clock_timestamp()` (µs) right after the barrier and just before COMMIT or ROLLBACK.
    pub t0: i64,
    pub t1: i64,
    pub probe: Option<LockProbe>,
    pub ran: Vec<&'static str>,
}

impl Ctx {
    pub fn race(barrier: Arc<Barrier>) -> Ctx {
        Ctx {
            barrier: Some(barrier),
            ..Ctx::default()
        }
    }

    pub fn probe(probe: LockProbe) -> Ctx {
        Ctx {
            probe: Some(probe),
            ..Ctx::default()
        }
    }

    /// The race point: wait for the other txn, read the clock, then wait again, so both reads are
    /// taken before either txn runs the contended statement (both txns are open by then).
    async fn meet(&mut self, c: &mut PgConnection) -> Result<(), String> {
        if let Some(b) = self.barrier.clone() {
            b.wait().await;
            self.waits += 1;
            let t0 = clock(c).await;
            b.wait().await;
            self.waits += 1;
            self.t0 = t0?;
        }
        Ok(())
    }

    /// An early error must still let the other txn pass both barrier waits.
    async fn release(&mut self) {
        if let Some(b) = &self.barrier {
            while self.waits < 2 {
                b.wait().await;
                self.waits += 1;
            }
        }
    }

    async fn step(&mut self, stmt: &'static str, ids: &[(&str, &[i64])]) {
        self.ran.push(stmt);
        if let Some(p) = &mut self.probe {
            p.snap(stmt, ids).await;
        }
    }

    async fn end(&mut self, c: &mut PgConnection, commit: bool) -> Result<(), String> {
        if self.barrier.is_some() {
            self.t1 = clock(c).await?;
        }
        let verb = if commit { "COMMIT" } else { "ROLLBACK" };
        exec(c, verb).await.map_err(|e| format!("{verb}: {e}"))
    }
}

/// First-CURRENT result: the CAS won, lost on 23505 (`unique_rollback` arm) or hit 0 rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstCurrent {
    Won,
    Unique,
    ZeroRows,
}

/// Confirm result: committed the supersede, replayed a finished one, or rolled back with no write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    Confirmed { adjust_id: i64 },
    Replay { adjust_id: Option<i64> },
    RolledBack(&'static str),
}

fn bookings(rows: &[PgRow]) -> Vec<i64> {
    let mut ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.get::<Option<i64>, _>(1))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn begin(c: &mut PgConnection) -> Result<(), String> {
    exec(c, "BEGIN").await.map_err(|e| format!("BEGIN: {e}"))
}

/// Rolls back after an error, so the connection is clean for the next round.
async fn abort<T>(c: &mut PgConnection, ctx: &mut Ctx, r: Result<T, String>) -> Result<T, String> {
    if r.is_err() {
        ctx.release().await;
        let _ = exec(c, "ROLLBACK").await;
    }
    r
}

/// txn.md §1 ingest, `INGEST_PLAN` `with_booking`: `trade FOR SHARE`, the RECEIVED INSERT, its
/// bars, `ledger_head`. Returns the new id.
pub async fn ingest(
    c: &mut PgConnection,
    ctx: &mut Ctx,
    no: &str,
    party: i64,
    trade: i64,
) -> Result<i64, String> {
    let r = ingest_txn(c, ctx, no, party, trade).await;
    abort(c, ctx, r).await
}

async fn ingest_txn(
    c: &mut PgConnection,
    ctx: &mut Ctx,
    no: &str,
    party: i64,
    trade: i64,
) -> Result<i64, String> {
    begin(c).await?;
    let trades: Vec<i64> = sqlx::query_scalar(sql::TRADE_SHARE)
        .bind([trade].as_slice())
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::TRADE_SHARE))?;
    ctx.step(sql::TRADE_SHARE, &[("trade", &trades)]).await;
    let id: i64 = sqlx::query_scalar(sql::INVOICE_INSERT)
        .bind(1_i64)
        .bind(no)
        .bind("2026-27")
        .bind(party)
        .bind(trade)
        .bind(None::<i64>)
        .bind(DOC_DATE)
        .bind(INGEST_PAYLOAD)
        .fetch_one(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_INSERT))?;
    ctx.step(sql::INVOICE_INSERT, &[("invoice", &[id])]).await;
    let bars = sqlx::query(sql::INVOICE_BAR_INSERT)
        .bind(id)
        .bind(INGEST_PAYLOAD)
        .execute(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_BAR_INSERT))?;
    if bars.rows_affected() != 2 {
        return Err(format!("INVOICE_BAR_INSERT: {} rows", bars.rows_affected()));
    }
    ctx.step(sql::INVOICE_BAR_INSERT, &[]).await;
    ledger_head(c, ctx).await?;
    ctx.end(c, true).await?;
    Ok(id)
}

async fn ledger_head(c: &mut PgConnection, ctx: &mut Ctx) -> Result<(), String> {
    sqlx::query(sql::LEDGER_HEAD)
        .fetch_one(&mut *c)
        .await
        .map_err(fail(sql::LEDGER_HEAD))?;
    ctx.step(sql::LEDGER_HEAD, &[("ledger_head", &[1])]).await;
    Ok(())
}

/// txn.md §2 first-CURRENT of `id` at `version`, `FIRST_CURRENT_PLAN`; the race barrier is after
/// `SAVEPOINT_FIRST_CURRENT`, right before the CAS. On 23505 it takes the `unique_rollback` arm;
/// both arms then take `ledger_head` and COMMIT. A 0-row CAS rolls back.
pub async fn first_current(
    c: &mut PgConnection,
    ctx: &mut Ctx,
    id: i64,
    version: i32,
) -> Result<FirstCurrent, String> {
    let r = first_current_txn(c, ctx, id, version).await;
    abort(c, ctx, r).await
}

async fn first_current_txn(
    c: &mut PgConnection,
    ctx: &mut Ctx,
    id: i64,
    version: i32,
) -> Result<FirstCurrent, String> {
    begin(c).await?;
    let heads = sqlx::query(sql::INVOICE_READ)
        .bind([id].as_slice())
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_READ))?;
    if heads.is_empty() {
        return Err("invoice not found".into());
    }
    ctx.step(sql::INVOICE_READ, &[]).await;
    let trades = bookings(&heads);
    if !trades.is_empty() {
        let locked: Vec<i64> = sqlx::query_scalar(sql::TRADE_SHARE)
            .bind(trades.as_slice())
            .fetch_all(&mut *c)
            .await
            .map_err(fail(sql::TRADE_SHARE))?;
        ctx.step(sql::TRADE_SHARE, &[("trade", &locked)]).await;
    }
    let row = sqlx::query(sql::INVOICE_LOCK_RECEIVED)
        .bind(id)
        .fetch_optional(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_LOCK_RECEIVED))?;
    let Some(row) = row else {
        return Err("invoice is not RECEIVED".into());
    };
    let locked: i64 = row.get(0);
    ctx.step(sql::INVOICE_LOCK_RECEIVED, &[("invoice", &[locked])])
        .await;
    sqlx::raw_sql(sql::SAVEPOINT_FIRST_CURRENT)
        .execute(&mut *c)
        .await
        .map_err(fail(sql::SAVEPOINT_FIRST_CURRENT))?;
    ctx.step(sql::SAVEPOINT_FIRST_CURRENT, &[]).await;
    ctx.meet(c).await?;
    let cas = sqlx::query(sql::INVOICE_FIRST_CURRENT_CAS)
        .bind(id)
        .bind(version)
        .execute(&mut *c)
        .await;
    let out = match cas {
        Ok(r) if r.rows_affected() == 1 => {
            ctx.step(sql::INVOICE_FIRST_CURRENT_CAS, &[]).await;
            FirstCurrent::Won
        }
        Ok(_) => {
            ctx.step(sql::INVOICE_FIRST_CURRENT_CAS, &[]).await;
            ctx.end(c, false).await?;
            return Ok(FirstCurrent::ZeroRows);
        }
        Err(e) if sqlstate(&e).as_deref() == Some("23505") => {
            ctx.step(sql::INVOICE_FIRST_CURRENT_CAS, &[]).await;
            sqlx::raw_sql(sql::ROLLBACK_FIRST_CURRENT)
                .execute(&mut *c)
                .await
                .map_err(fail(sql::ROLLBACK_FIRST_CURRENT))?;
            ctx.step(sql::ROLLBACK_FIRST_CURRENT, &[]).await;
            sqlx::query(sql::OUTBOX_NOTIFY_LKS)
                .bind(format!(
                    r#"{{"kind":"invoice_bind_needed","invoice_id":{id}}}"#
                ))
                .execute(&mut *c)
                .await
                .map_err(fail(sql::OUTBOX_NOTIFY_LKS))?;
            ctx.step(sql::OUTBOX_NOTIFY_LKS, &[]).await;
            FirstCurrent::Unique
        }
        Err(e) => return Err(fail(sql::INVOICE_FIRST_CURRENT_CAS)(e)),
    };
    ledger_head(c, ctx).await?;
    ctx.end(c, true).await?;
    Ok(out)
}

/// One confirm request: the pair, the versions the client read, and the FR-156 token.
#[derive(Clone, Debug)]
pub struct Pair {
    pub old: i64,
    pub new: i64,
    pub old_version: i32,
    pub new_version: i32,
    pub token: String,
}

/// A row of `INVOICE_LOCK_PAIR`.
struct Locked {
    id: i64,
    status: String,
    chain_root_id: Option<i64>,
    supersedes_id: Option<i64>,
    do_id: Option<i64>,
}

/// txn.md §3 UI confirm, `CONFIRM_UI_PLAN` `sheet_not_posted`, following `txn.rs::confirm`. The
/// race barrier is after `INVOICE_READ` / `TRADE_SHARE`, before the pair lock.
pub async fn confirm(c: &mut PgConnection, ctx: &mut Ctx, p: &Pair) -> Result<Confirm, String> {
    let r = confirm_txn(c, ctx, p).await;
    abort(c, ctx, r).await
}

async fn confirm_txn(c: &mut PgConnection, ctx: &mut Ctx, p: &Pair) -> Result<Confirm, String> {
    let (old_id, new_id) = (p.old, p.new);
    begin(c).await?;
    let heads = sqlx::query(sql::INVOICE_READ)
        .bind([old_id, new_id].as_slice())
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_READ))?;
    if heads.len() != 2 {
        return Err("invoice not found".into());
    }
    ctx.step(sql::INVOICE_READ, &[]).await;
    let trades = bookings(&heads);
    if !trades.is_empty() {
        let locked: Vec<i64> = sqlx::query_scalar(sql::TRADE_SHARE)
            .bind(trades.as_slice())
            .fetch_all(&mut *c)
            .await
            .map_err(fail(sql::TRADE_SHARE))?;
        ctx.step(sql::TRADE_SHARE, &[("trade", &locked)]).await;
    }
    ctx.meet(c).await?;
    let rows: Vec<Locked> = sqlx::query(sql::INVOICE_LOCK_PAIR)
        .bind(old_id.min(new_id))
        .bind(old_id.max(new_id))
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_LOCK_PAIR))?
        .iter()
        .map(|r| Locked {
            id: r.get(0),
            status: r.get(1),
            chain_root_id: r.get(5),
            supersedes_id: r.get(6),
            do_id: r.get(8),
        })
        .collect();
    let locked: Vec<i64> = rows.iter().map(|r| r.id).collect();
    ctx.step(sql::INVOICE_LOCK_PAIR, &[("invoice", &locked)])
        .await;
    let (Some(old), Some(new)) = (
        rows.iter().find(|r| r.id == old_id),
        rows.iter().find(|r| r.id == new_id),
    ) else {
        return Err("invoice not found".into());
    };
    let named: Option<(i64, i64)> = sqlx::query_as(sql::BIND_PROMPT_SHARE)
        .bind(p.token.as_str())
        .fetch_optional(&mut *c)
        .await
        .map_err(fail(sql::BIND_PROMPT_SHARE))?;
    ctx.step(sql::BIND_PROMPT_SHARE, &[]).await;
    if named != Some((old_id, new_id)) {
        ctx.end(c, false).await?;
        return Ok(Confirm::RolledBack("bind token stale"));
    }
    if old.status == "SUPERSEDED" && new.status == "CURRENT" && new.supersedes_id == Some(old_id) {
        let adjust_id = adjust_read(c, ctx, old_id, new_id).await?;
        ctx.end(c, true).await?;
        return Ok(Confirm::Replay { adjust_id });
    }
    if let Some(do_id) = old.do_id {
        let rev: Option<i16> = sqlx::query_scalar(sql::DO_CURRENT_REV)
            .bind(do_id)
            .fetch_optional(&mut *c)
            .await
            .map_err(fail(sql::DO_CURRENT_REV))?;
        ctx.step(sql::DO_CURRENT_REV, &[]).await;
        if rev.is_none_or(|r| r < 1) {
            ctx.end(c, false).await?;
            return Ok(Confirm::RolledBack("DO not reissued"));
        }
        if new.do_id.is_some_and(|id| id != do_id) {
            ctx.end(c, false).await?;
            return Ok(Confirm::RolledBack("new invoice on another DO"));
        }
    }
    let Some(chain_root_id) = old.chain_root_id else {
        ctx.end(c, false).await?;
        return Ok(Confirm::RolledBack("old invoice is not CURRENT"));
    };
    let n = sqlx::query(sql::INVOICE_SUPERSEDE_OLD_CAS)
        .bind(old_id)
        .bind(new_id)
        .bind(p.old_version)
        .execute(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_SUPERSEDE_OLD_CAS))?
        .rows_affected();
    ctx.step(sql::INVOICE_SUPERSEDE_OLD_CAS, &[]).await;
    if n != 1 {
        ctx.end(c, false).await?;
        return Ok(Confirm::RolledBack("supersede CAS hit 0 rows"));
    }
    let n = sqlx::query(sql::INVOICE_CURRENT_NEW_CAS)
        .bind(new_id)
        .bind(old_id)
        .bind(chain_root_id)
        .bind(p.new_version)
        .execute(&mut *c)
        .await
        .map_err(fail(sql::INVOICE_CURRENT_NEW_CAS))?
        .rows_affected();
    ctx.step(sql::INVOICE_CURRENT_NEW_CAS, &[]).await;
    if n != 1 {
        ctx.end(c, false).await?;
        return Ok(Confirm::RolledBack("current CAS hit 0 rows"));
    }
    let settlements: Vec<i64> = sqlx::query_scalar(sql::SETTLEMENT_SHARE)
        .bind(trades.as_slice())
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::SETTLEMENT_SHARE))?;
    ctx.step(sql::SETTLEMENT_SHARE, &[("settlement", &settlements)])
        .await;
    let adjust_id = adjust(c, ctx, old_id, new_id).await?;
    sqlx::query(sql::OUTBOX_NOTIFY_LKS)
        .bind(format!(
            r#"{{"kind":"invoice_superseded","old_invoice_id":{old_id},"new_invoice_id":{new_id}}}"#
        ))
        .execute(&mut *c)
        .await
        .map_err(fail(sql::OUTBOX_NOTIFY_LKS))?;
    ctx.step(sql::OUTBOX_NOTIFY_LKS, &[]).await;
    ledger_head(c, ctx).await?;
    ctx.end(c, true).await?;
    Ok(Confirm::Confirmed { adjust_id })
}

async fn adjust_read(
    c: &mut PgConnection,
    ctx: &mut Ctx,
    old: i64,
    new: i64,
) -> Result<Option<i64>, String> {
    let row: Option<(i64, i64)> = sqlx::query_as(sql::ADJUST_READ)
        .bind(old)
        .bind(new)
        .fetch_optional(&mut *c)
        .await
        .map_err(fail(sql::ADJUST_READ))?;
    ctx.step(sql::ADJUST_READ, &[]).await;
    Ok(row.map(|(id, _)| id))
}

/// The toolaah-notes `invoice_adjust::adjust` step: an existing adjust is returned as it is;
/// otherwise the old invoice's ISSUED DNs are locked by their stored ref and ADJUSTED in the new
/// one, then the one adjust row is inserted (delta 0: the fixtures carry no net amounts).
async fn adjust(c: &mut PgConnection, ctx: &mut Ctx, old: i64, new: i64) -> Result<i64, String> {
    if let Some(id) = adjust_read(c, ctx, old, new).await? {
        return Ok(id);
    }
    let notes: Vec<i64> = sqlx::query_scalar(sql::NOTE_LOCK_BY_REF)
        .bind(old)
        .fetch_all(&mut *c)
        .await
        .map_err(fail(sql::NOTE_LOCK_BY_REF))?;
    ctx.step(sql::NOTE_LOCK_BY_REF, &[("note", &notes)]).await;
    if !notes.is_empty() {
        let n = sqlx::query(sql::NOTE_ADJUST)
            .bind(new)
            .bind(notes.as_slice())
            .execute(&mut *c)
            .await
            .map_err(fail(sql::NOTE_ADJUST))?
            .rows_affected();
        ctx.step(sql::NOTE_ADJUST, &[]).await;
        if usize::try_from(n).ok() != Some(notes.len()) {
            return Err("locked DN is no longer ISSUED".into());
        }
    }
    let id: Option<i64> = sqlx::query_scalar(sql::ADJUST_INSERT)
        .bind(old)
        .bind(new)
        .bind(0_i64)
        .bind(ACTOR)
        .fetch_optional(&mut *c)
        .await
        .map_err(fail(sql::ADJUST_INSERT))?;
    let ids: Vec<i64> = id.into_iter().collect();
    ctx.step(sql::ADJUST_INSERT, &[("invoice_adjust", &ids)])
        .await;
    match id {
        Some(id) => Ok(id),
        None => adjust_read(c, ctx, old, new)
            .await?
            .ok_or_else(|| "invoice_adjust row missing after conflict".into()),
    }
}

/// Fixtures, on the owner connection.
///
/// A legal entity, a party and one sell trade (the booking every invoice links); returns its id.
pub async fn seed_trade(su: &mut PgConnection) -> i64 {
    scalar(
        su,
        "with le as (insert into legal_entity (name, gstin) values ('LKS', '24AAAAA0000A1Z5') \
         returning id), \
         p as (insert into party (code, display_name, legal_entity_id) \
         select 'P1', 'Party 1', id from le returning id) \
         insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         select 'sell', 'silver', 'OUTRIGHT', p.id, (select id from commodity where code = 'silver'), \
         10000, '{}'::jsonb, 'OPEN_PRICED', 1, 'S-1', 'ui', date '2026-12-01' from p returning id",
    )
    .await
}

/// One settlement on `trade` (with its `settle_prem` ask), so `SETTLEMENT_SHARE` locks a row.
pub async fn seed_settlement(su: &mut PgConnection, trade: i64) -> i64 {
    scalar(
        su,
        &format!(
            "with a as (insert into ask (q_no, kind, chat_jid, payload, state) \
             values ('Q-001', 'settle_prem', 'jid', '{{}}'::jsonb, 'OPEN') returning id) \
             insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist) \
             select {trade}, a.id, 100, '\\x01'::bytea, date '2026-12-01' from a returning id"
        ),
    )
    .await
}

/// A RECEIVED invoice made the first CURRENT with the real CAS; returns its id.
pub async fn seed_current(
    su: &mut PgConnection,
    no: &str,
    party: i64,
    booking: Option<i64>,
    do_id: Option<i64>,
) -> i64 {
    let id = received(su, no, Some(party), booking, do_id).await;
    let n = sqlx::query(sql::INVOICE_FIRST_CURRENT_CAS)
        .bind(id)
        .bind(1_i32)
        .execute(&mut *su)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 1, "seed first-CURRENT of {no}");
    id
}

async fn version(su: &mut PgConnection, id: i64) -> i32 {
    sqlx::query_scalar("select version from invoice where id = $1")
        .bind(id)
        .fetch_one(su)
        .await
        .unwrap()
}

/// A confirm pair on party `party` + booking `trade`: the new RECEIVED row first (so
/// `old.id > new.id`), then the old CURRENT row, the FR-156 token, and with `dn` one ISSUED DN whose
/// stored ref is the old invoice (needs [`crate::harness::seed_issuer`]). Returns the request and
/// the DN id.
pub async fn seed_pair(
    su: &mut PgConnection,
    tag: &str,
    party: i64,
    trade: i64,
    dn: bool,
) -> (Pair, Option<i64>) {
    let new = received(su, &format!("{tag}-N"), Some(party), Some(trade), None).await;
    let old = seed_current(su, &format!("{tag}-O"), party, Some(trade), None).await;
    let token: String = sqlx::query_scalar(sql::BIND_PROMPT_INSERT)
        .bind(format!("tok-{tag}"))
        .bind(old)
        .bind(new)
        .fetch_one(&mut *su)
        .await
        .unwrap();
    let note = if dn {
        Some(
            scalar(
                su,
                &format!(
                    "insert into note (issuer_id, fy, kind, status, amount_rupee, invoice_id) \
                     values (1, '2026-27', 'DN', 'ISSUED', 500, {old}) returning id"
                ),
            )
            .await,
        )
    } else {
        None
    };
    let pair = Pair {
        old,
        new,
        old_version: version(su, old).await,
        new_version: version(su, new).await,
        token,
    };
    (pair, note)
}
