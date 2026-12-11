//! U2.54 M26 `pending_delivery` tests: the FR-157 report over in-memory transaction, audit and
//! actor-resolver fakes (04-lld/10-delta-v053-{data,api}.md v0.5; FR-157, FR-56, FR-158, FR-159, FR-55,
//! FR-17, FR-2; 2026, 2027, 3007).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the seam signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod http;
mod report;
mod sql;
mod timeout;
mod wa;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Semaphore;
use toolaah_read::pending_delivery::{
    ActorResolver, Entry, GroupRow, PendingDelivery, ReportAudit, ReportError, ReportStore,
    ReportTx, Scope, StoreError,
};

/// What the fakes saw, shared by the store, its transactions, the resolver and the audit sink.
#[derive(Debug, Default)]
pub struct Log {
    pub begins: u32,
    pub commits: u32,
    /// Transactions dropped without a commit (aborted).
    pub aborts: u32,
    /// `(tx id, party filter)` of each report query.
    pub queries: Vec<(u32, Option<i64>)>,
    /// Tx id the resolver was handed.
    pub resolved_on: Vec<u32>,
    /// `(tx id, read)` of each contact / dest-class read.
    pub actor_reads: Vec<(u32, String)>,
    pub audits: Vec<(Entry, u16)>,
}

/// How the fake store answers.
#[derive(Clone, Default)]
pub struct Plan {
    pub rows: Vec<GroupRow>,
    /// The report query fails with 57014.
    pub query_timeout: bool,
    /// The report query waits for a permit on this gate first.
    pub gate: Option<Arc<Semaphore>>,
}

#[derive(Clone)]
pub struct FakeStore {
    pub log: Arc<Mutex<Log>>,
    pub plan: Plan,
}

impl FakeStore {
    pub fn new(plan: Plan) -> FakeStore {
        FakeStore {
            log: Arc::new(Mutex::new(Log::default())),
            plan,
        }
    }
}

pub struct FakeTx {
    id: u32,
    log: Arc<Mutex<Log>>,
    plan: Plan,
    done: bool,
}

impl ReportStore for FakeStore {
    type Tx = FakeTx;

    async fn begin(&self) -> Result<FakeTx, StoreError> {
        let mut log = self.log.lock().unwrap();
        log.begins += 1;
        Ok(FakeTx {
            id: log.begins,
            log: self.log.clone(),
            plan: self.plan.clone(),
            done: false,
        })
    }
}

impl ReportTx for FakeTx {
    async fn report_rows(&mut self, party_id: Option<i64>) -> Result<Vec<GroupRow>, StoreError> {
        self.log.lock().unwrap().queries.push((self.id, party_id));
        if let Some(gate) = &self.plan.gate {
            let _ = gate.acquire().await;
        }
        if self.plan.query_timeout {
            return Err(StoreError::StatementTimeout);
        }
        Ok(self.plan.rows.clone())
    }

    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<i64>, StoreError> {
        let mut log = self.log.lock().unwrap();
        log.actor_reads.push((self.id, format!("number {number}")));
        Ok(vec![1])
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, StoreError> {
        let mut log = self.log.lock().unwrap();
        log.actor_reads.push((self.id, format!("class {chat_jid}")));
        Ok(None)
    }

    async fn commit(mut self) -> Result<(), StoreError> {
        self.done = true;
        self.log.lock().unwrap().commits += 1;
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        if !self.done {
            self.log.lock().unwrap().aborts += 1;
        }
    }
}

#[derive(Clone)]
pub struct FakeAudit {
    pub log: Arc<Mutex<Log>>,
}

impl ReportAudit for FakeAudit {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.log.lock().unwrap().audits.push((entry, code_num));
    }
}

/// Resolves with `outcome` after one contact read on the handed transaction.
pub struct FakeResolver {
    pub log: Arc<Mutex<Log>>,
    pub outcome: fn() -> Result<Scope, ReportError>,
}

impl ActorResolver<FakeTx> for FakeResolver {
    async fn resolve(
        &self,
        tx: &mut FakeTx,
        sender_jid: &str,
        _chat_jid: &str,
    ) -> Result<Scope, ReportError> {
        self.log.lock().unwrap().resolved_on.push(tx.id);
        let _ = tx.party_ids_for_number(sender_jid).await;
        (self.outcome)()
    }
}

/// A report service over `plan`, its shared log, and a resolver giving `outcome`.
pub fn service(
    plan: Plan,
    wait: Duration,
) -> (PendingDelivery<FakeStore, FakeAudit>, Arc<Mutex<Log>>) {
    let store = FakeStore::new(plan);
    let log = store.log.clone();
    let audit = FakeAudit { log: log.clone() };
    (PendingDelivery::with_acquire_wait(store, audit, wait), log)
}

pub fn resolver(
    log: &Arc<Mutex<Log>>,
    outcome: fn() -> Result<Scope, ReportError>,
) -> FakeResolver {
    FakeResolver {
        log: log.clone(),
        outcome,
    }
}

/// One grouping row with the flags of its set; `netted` is 0 unless set with [`Row::netted`].
pub struct Row;

impl Row {
    /// `row` with `netted` set (CR-062: live-net members' short not in pending).
    pub fn netted(row: GroupRow, netted: i64) -> GroupRow {
        GroupRow { netted, ..row }
    }

    fn base(side: &str, booked: i64, delivered: i64, pending: i64) -> GroupRow {
        GroupRow {
            g_party: false,
            g_date: false,
            g_commodity: false,
            party_id: None,
            side: side.to_string(),
            commodity_id: None,
            promised_date: None,
            booked,
            delivered,
            netted: 0,
            pending,
            incomplete_qty: 0,
            short_awaiting_decision: false,
        }
    }

    /// `(party, promised_date, commodity, side)`: a date row, or 'No date' when `date` is `None`.
    pub fn date(
        party: i64,
        side: &str,
        commodity: i64,
        date: Option<&str>,
        pending: i64,
    ) -> GroupRow {
        GroupRow {
            party_id: Some(party),
            commodity_id: Some(commodity),
            promised_date: date.map(str::to_string),
            ..Row::base(side, 0, 0, pending)
        }
    }

    /// `(party, commodity, side)`: the commodity working line.
    pub fn commodity(
        party: i64,
        side: &str,
        commodity: i64,
        booked: i64,
        delivered: i64,
        pending: i64,
    ) -> GroupRow {
        GroupRow {
            g_date: true,
            party_id: Some(party),
            commodity_id: Some(commodity),
            ..Row::base(side, booked, delivered, pending)
        }
    }

    /// `(party, side)`: the section total.
    pub fn section(party: i64, side: &str, booked: i64, delivered: i64, pending: i64) -> GroupRow {
        GroupRow {
            g_date: true,
            g_commodity: true,
            party_id: Some(party),
            ..Row::base(side, booked, delivered, pending)
        }
    }

    /// `(side)`: grand per side.
    pub fn grand(side: &str, booked: i64, delivered: i64, pending: i64) -> GroupRow {
        GroupRow {
            g_party: true,
            g_date: true,
            g_commodity: true,
            ..Row::base(side, booked, delivered, pending)
        }
    }
}

/// The PRD v0.56 fixture as grouping rows (silver = commodity 1, 1e-4 kg): party 1 sell 100 - 35 = 65
/// over two dates plus 'No date' 5; party 1 buy 30 in its own section; party 2 sell 20 INCOMPLETE
/// ('No date') plus 0.2 awaiting a carry/settle pick; party 2 buy 0.2 carried. Settled and extra
/// trades are not predicate rows, so they appear nowhere.
pub fn fixture_rows() -> Vec<GroupRow> {
    let mut incomplete = Row::date(2, "sell", 1, None, 200_000);
    incomplete.incomplete_qty = 200_000;
    let mut awaiting = Row::date(2, "sell", 1, Some("2026-12-05"), 2_000);
    awaiting.short_awaiting_decision = true;
    let mut p2_sell = Row::commodity(2, "sell", 1, 270_000, 68_000, 202_000);
    p2_sell.incomplete_qty = 200_000;
    p2_sell.short_awaiting_decision = true;
    let mut p2_sell_total = Row::section(2, "sell", 270_000, 68_000, 202_000);
    p2_sell_total.incomplete_qty = 200_000;
    p2_sell_total.short_awaiting_decision = true;
    vec![
        Row::grand("sell", 1_270_000, 418_000, 852_000),
        Row::date(1, "sell", 1, None, 50_000),
        Row::date(1, "sell", 1, Some("2026-12-20"), 300_000),
        Row::date(1, "sell", 1, Some("2026-12-10"), 300_000),
        Row::commodity(1, "sell", 1, 1_000_000, 350_000, 650_000),
        Row::section(1, "sell", 1_000_000, 350_000, 650_000),
        Row::date(1, "buy", 1, Some("2026-12-15"), 300_000),
        Row::commodity(1, "buy", 1, 300_000, 0, 300_000),
        Row::section(1, "buy", 300_000, 0, 300_000),
        incomplete,
        awaiting,
        p2_sell,
        p2_sell_total,
        Row::date(2, "buy", 1, Some("2026-12-01"), 2_000),
        Row::commodity(2, "buy", 1, 70_000, 68_000, 2_000),
        Row::section(2, "buy", 70_000, 68_000, 2_000),
        Row::grand("buy", 370_000, 68_000, 302_000),
    ]
}
