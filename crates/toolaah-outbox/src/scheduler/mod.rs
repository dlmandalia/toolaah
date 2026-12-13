#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! U1.47 M21 premium reminder pass: one `reminder` outbox row per trade that has waited N minutes
//! for its premium, N from Settings (02-prd-channels FR-72; 03-hld-modules §2 M21).
//!
//! Built against the ports only. `AwaitingPremium` is this unit's read seam; its Postgres impl is
//! `pg::PgAwaitingPremium` (behind the `postgres` feature, CR-137). The timer loop that sleeps on
//! `PassOutcome::next_wake`, and the wiring of the impl, belong to the W2 core-bin `scheduler`
//! worker (04-lld/02-w2-core-bin). Every `Err` drops the `Tx` uncommitted, so it writes nothing.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use toolaah_ports::{
    Clock, Db, Error, ErrorCode, FieldErr, Mono, Outbox, OutboxKind, Settings, Tx, UtcTime,
};
use toolaah_types::TradeId;

/// Settings key holding N, the reminder delay in whole minutes (02-prd-channels FR-72).
pub const REMINDER_MIN_KEY: &str = "reminder.premium_min";

/// N when `REMINDER_MIN_KEY` is not set (02-prd-channels FR-72: "default 30").
pub const DEFAULT_REMINDER_MIN: u32 = 30;

const MICROS_PER_MIN: i128 = 60_000_000;

/// Boxed `Send` future, the shape `async_trait` gives each method (03-hld-modules §2).
pub type ListFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<AwaitingTrade>, Error>> + Send + 'a>>;

/// A trade waiting for its premium, as `AwaitingPremium::list` reports it (02-prd-channels FR-68, FR-72).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwaitingTrade {
    /// The trade (sql/0003 `trade.id`).
    pub id: TradeId,
    /// The trade's ref, sent in the reminder (`toolaah_ports::Trade::ref`).
    pub r#ref: String,
    /// When the wait for premium started (02-prd-channels FR-72).
    pub waiting_since: UtcTime,
    /// Whether a reminder is already queued for this trade (02-prd-channels FR-72: 1 reminder).
    pub reminded: bool,
}

impl AwaitingTrade {
    /// Builds a waiting trade (02-prd-channels FR-72).
    pub fn new(
        id: TradeId,
        r#ref: impl Into<String>,
        waiting_since: UtcTime,
        reminded: bool,
    ) -> AwaitingTrade {
        AwaitingTrade {
            id,
            r#ref: r#ref.into(),
            waiting_since,
            reminded,
        }
    }
}

/// Lists the trades awaiting premium: not void, premium not arrived. An impl may read in the
/// caller's txn or outside it (`pg::PgAwaitingPremium` reads on its own pool). The pass trusts the
/// list (02-prd-channels FR-72; 03-hld-modules §2 M21).
///
/// The method is written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl AwaitingPremium`
/// with a plain `async fn list`.
pub trait AwaitingPremium: Send + Sync {
    /// Trades awaiting premium, with their wait start and reminded flag (02-prd-channels FR-72).
    fn list<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
    ) -> ListFuture<'async_trait>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait;
}

/// Result of one pass (02-prd-channels FR-72; 04-lld/02-w2-core-bin `scheduler`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassOutcome {
    /// Reminder rows queued and committed by the pass (02-prd-channels FR-72).
    pub queued: u32,
    /// Monotonic deadline of the next trade to fall due, for `Clock::sleep_until`; `None` when no
    /// trade is waiting (03-hld-test §4; 04-lld/02-w2-core-bin `scheduler`).
    pub next_wake: Option<Mono>,
}

/// The FR-72 premium reminder pass over the ports (02-prd-channels FR-72; 03-hld-modules §2 M21).
pub struct PremiumReminder {
    db: Arc<dyn Db>,
    settings: Arc<dyn Settings>,
    outbox: Arc<dyn Outbox>,
    clock: Arc<dyn Clock>,
    source: Arc<dyn AwaitingPremium>,
}

impl PremiumReminder {
    /// Pass over the given ports (03-hld-modules §2 M21).
    pub fn new(
        db: Arc<dyn Db>,
        settings: Arc<dyn Settings>,
        outbox: Arc<dyn Outbox>,
        clock: Arc<dyn Clock>,
        source: Arc<dyn AwaitingPremium>,
    ) -> PremiumReminder {
        PremiumReminder {
            db,
            settings,
            outbox,
            clock,
            source,
        }
    }

    /// Reads N, then queues one `reminder` row per trade waiting N minutes or more, in
    /// `(waiting_since, id)` order, in one txn. Any `Err` leaves the txn uncommitted
    /// (02-prd-channels FR-72; 04-lld/00-error-codes §3 single-txn rollback).
    pub async fn run_pass(&self) -> Result<PassOutcome, Error> {
        let wait = Duration::from_secs(u64::from(self.reminder_min()?) * 60);
        let now = self.clock.now_utc();
        let mut tx = self.db.tx().await?;
        let mut trades = self.source.list(&mut tx).await?;
        trades.sort_by_key(|t| (t.waiting_since, t.id));

        let mut queued = 0u32;
        let mut seen = HashSet::new();
        let mut next_due: Option<UtcTime> = None;
        for t in trades.iter().filter(|t| !t.reminded) {
            // An overflowing due time is never due.
            let Some(due_at) = t.waiting_since.checked_add(wait) else {
                continue;
            };
            if now < due_at {
                next_due = Some(next_due.map_or(due_at, |d| d.min(due_at)));
            } else if seen.insert(t.id) {
                self.outbox
                    .enqueue(&mut tx, OutboxKind::Reminder, payload(t, now))
                    .await?;
                queued = queued.saturating_add(1);
            }
        }
        tx.commit().await?;

        let next_wake = next_due.and_then(|due| {
            let left = u64::try_from(micros_between(now, due)).ok()?;
            self.clock
                .monotonic()
                .checked_add(Duration::from_micros(left))
        });
        Ok(PassOutcome { queued, next_wake })
    }

    /// N in minutes: `NOT_FOUND` gives the default, a bad value gives `VALIDATION`.
    fn reminder_min(&self) -> Result<u32, Error> {
        match self.settings.get(REMINDER_MIN_KEY) {
            Ok(setting) => parse_minutes(&setting.value),
            Err(e) if e.code == ErrorCode::NotFound => Ok(DEFAULT_REMINDER_MIN),
            Err(e) => Err(e),
        }
    }
}

/// Parses JSON text holding a whole number from 1 to `u32::MAX` (no sign, fraction, exponent or
/// leading zero, as JSON allows only around the number).
fn parse_minutes(value: &str) -> Result<u32, Error> {
    let digits = value.trim_matches([' ', '\t', '\n', '\r']);
    let json_int = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0');
    match digits.parse::<u32>() {
        Ok(n) if json_int => Ok(n),
        _ => {
            let mut e = Error::new(
                ErrorCode::Validation,
                "reminder.premium_min must be a whole number of minutes, 1 or more",
            );
            e.fields
                .push(FieldErr::new(REMINDER_MIN_KEY, "integer_min_1"));
            Err(e)
        }
    }
}

/// `to - from` in microseconds.
fn micros_between(from: UtcTime, to: UtcTime) -> i128 {
    i128::from(to.unix_micros()) - i128::from(from.unix_micros())
}

/// `{"trade_id":..,"trade_ref":"..","waited_min":..}`, keys in that order, no spaces.
fn payload(t: &AwaitingTrade, now: UtcTime) -> String {
    let waited_min = micros_between(t.waiting_since, now) / MICROS_PER_MIN;
    let mut out = format!(r#"{{"trade_id":{},"trade_ref":"#, t.id.get());
    push_json_str(&mut out, &t.r#ref);
    let _ = write!(out, r#","waited_min":{waited_min}}}"#);
    out
}

/// Appends `s` as a JSON string literal (RFC 8259 §7).
fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < '\u{20}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
