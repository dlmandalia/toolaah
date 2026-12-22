//! ORDER: 50
//! Wires wa: `/v1/wa/inbound`, `/v1/wa/outbox` and `/v1/wa/outbox/{id}/ack` (U2.08), and holds the
//! WA pending-delivery report handler (CR-073).
//!
//! Unit row (04-lld/02-w2-wiring §2): `WaFlow` (M24), `Idem` (M03), `WaParse` (M23), `Outbox`
//! (M21), `Notify` (M22) and `AiClient`: the `AiAdapter` port as an HTTP client to the adapter's
//! `POST {ai_adapter.url}/v1/extract`, with one keep-alive pool, a per-call timeout of
//! `cloud_window_ms` or `local_deadline_ms` + 200 ms (3003), `exhausted` mapped to 3002 (ask) and
//! busy to 3004 with no retry. `Outbox` is the M21 impl `Deps` already holds. With a `PgDb` this
//! unit sets `Idem` (CR-114): one `IdemService` over `PgMsgClaimStore` on `msg_claim` (sql/0011),
//! on the reads pool. It runs after `wire/trades.rs` (ORDER 50 > 10), so it replaces the REST
//! `Idem` that unit set: the slot read by the sweeper and the shutdown `release_own` is the WA
//! store, while `TradeService` keeps the REST `Idem` it was built with. Without a `PgDb` the slot is
//! left as it is. `WaFlow`, `WaParse` and `Notify` stay unset (mock in
//! test, exit 4 in prod): no impl buildable from `Deps` is a core-bin dependency. `AiClient` is not built: core-bin has no HTTP client dependency and
//! `Deps` carries no `ai_adapter.url` (evidence/U2.08/defects.md).
//!
//! Pending delivery (04-lld/10-delta-v053-api.md §2, §3, §5; FR-157): [`WaReport`] runs
//! `PendingDelivery::wa` on the shared report service (`wire/pending_delivery.rs`) with the
//! [`JidResolver`] adapter over `toolaah_party::jid_lookup::resolve_actor`, reading only through the
//! report transaction, and renders the reply through `toolaah_notify::pending_delivery`, with names
//! from a [`ReportNames`] seam. The party never comes from the text. CR-203: [`PgReportNames`] is
//! the production names reader on the reads pool (party `display_name`; commodity `name`, with
//! `base_unit` as the unit code). [`ReportFlow`] is the `WaFlow` that `wire/pending_delivery.rs`
//! puts in front of `InboundFlow`: a report command in any chat, and any direct-message text,
//! goes to [`WaReport`] (claimed through `Idem`, acked `Accepted { eyes: false }` at once, the
//! replies enqueued with the claim finish in one transaction; `InboundFlow`'s budget check and
//! `TASK_DEADLINE` apply too, and its tasks count against the `TaskLimit` shared with
//! `InboundFlow` (#967: one `MAX_TASKS` cap for both); everything else passes to `InboundFlow`
//! unchanged.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::json;
#[cfg(feature = "postgres")]
use sqlx::PgPool;
use toolaah_clock::Clock;
#[cfg(feature = "postgres")]
use toolaah_idem::idem::{IdemService, PgMsgClaimStore};
use toolaah_notify::pending_delivery::{
    CommodityPending, DateRow, GrandTotals, PartyPending, PendingDeliverySnapshot,
    pending_delivery_body, pending_delivery_help,
};
use toolaah_party::jid_lookup::{ActorScope, DenialAudit, JidReader, ResolveError, resolve_actor};
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, InboundAck, Mono, Outbox, OutboxKind, StoredResult, WaFlow,
    WaInbound,
};
use toolaah_read::pending_delivery::{
    ActorResolver, CommodityLine, PendingDelivery, Report, ReportAudit, ReportError, ReportStore,
    ReportTx, Scope, StoreError, WaReply, is_report_command,
};
use toolaah_types::{CommodityId, PartyId, Qty};
use toolaah_wa_flow::inbound_flow::{TASK_DEADLINE, TaskLimit, TaskPermit};

use crate::state::{BoxFut, Deps, StateBuilder};

/// The reply to a refused sender (2027).
pub const REFUSED_TEXT: &str =
    "Sorry, this number cannot get the pending-delivery report. Please contact LKS.";
/// The reply when the report timed out (3007).
pub const RETRY_TEXT: &str = "The pending-delivery report is busy right now. Please try the same command again in a minute.";
/// The reply to any other failure, including a missing name.
pub const FAILED_TEXT: &str =
    "The pending-delivery report could not be made right now. Please try again later.";
/// A direct-message chat jid ends with this; group jids end with `@g.us`.
const DM_SUFFIX: &str = "@s.whatsapp.net";

/// Sets this unit's port slots from `deps`; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    // Unset here (evidence/U2.08/defects.md): WaFlow, WaParse, Notify, AiAdapter.
    b.set_outbox(deps.outbox.clone());
    // CR-114: Idem is the msg_claim store with a PgDb. ORDER 50 > 10, so this replaces the REST
    // Idem wire/trades.rs set: the sweeper and the shutdown release_own read the WA store, and
    // TradeService keeps the REST Idem it was built with.
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        let store = PgMsgClaimStore::new(pg.reads().clone(), deps.clock.clone());
        b.set_idem(Arc::new(IdemService::new(
            deps.clock.clone(),
            Arc::new(store),
        )));
    }
}

/// `ActorResolver` over `resolve_actor`: the 2027 is audited once there through `audit`; a
/// statement timeout on either read is 3007 and not audited as 2027.
pub struct JidResolver<D> {
    audit: D,
}

impl<D: DenialAudit> JidResolver<D> {
    /// A resolver that audits refusals through `audit`.
    pub fn new(audit: D) -> JidResolver<D> {
        JidResolver { audit }
    }
}

impl<T: ReportTx, D: DenialAudit> ActorResolver<T> for JidResolver<D> {
    async fn resolve(
        &self,
        tx: &mut T,
        sender_jid: &str,
        chat_jid: &str,
    ) -> Result<Scope, ReportError> {
        let mut reader = TxReader {
            tx,
            timed_out: false,
        };
        let resolved = resolve_actor(&mut reader, &self.audit, sender_jid, chat_jid).await;
        match resolved {
            Ok(ActorScope::Party(id)) => Ok(Scope::Party(id.get())),
            Ok(ActorScope::AllParties) => Ok(Scope::AllParties),
            Err(ResolveError::Denied(_)) => Err(ReportError::Actor),
            Err(ResolveError::Store(_)) if reader.timed_out => Err(ReportError::Timeout),
            Err(ResolveError::Store(e)) => Err(ReportError::Store(e)),
        }
    }
}

/// The handed report transaction as a `JidReader`; it opens, commits and locks nothing.
struct TxReader<'a, T> {
    tx: &'a mut T,
    timed_out: bool,
}

impl<T> TxReader<'_, T> {
    /// A read error as the port `Error`; a statement timeout is remembered for the 3007 mapping.
    fn read_err(&mut self, e: StoreError) -> Error {
        match e {
            StoreError::StatementTimeout => {
                self.timed_out = true;
                Error::new(ErrorCode::Internal, "statement timeout")
            }
            StoreError::Other(e) => e,
        }
    }
}

impl<T: ReportTx> JidReader for TxReader<'_, T> {
    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<PartyId>, Error> {
        match self.tx.party_ids_for_number(number).await {
            Ok(ids) => Ok(ids.into_iter().map(PartyId::new).collect()),
            Err(e) => Err(self.read_err(e)),
        }
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, Error> {
        match self.tx.dest_class(chat_jid).await {
            Ok(class) => Ok(class),
            Err(e) => Err(self.read_err(e)),
        }
    }
}

/// Display names for the WA body. A missing name is an error, never a blank or an id.
pub trait ReportNames: Send + Sync {
    /// The party's display name.
    fn party_name(&self, party_id: i64) -> impl Future<Output = Result<String, Error>> + Send;

    /// The commodity's name and unit code.
    fn commodity(
        &self,
        commodity_id: i64,
    ) -> impl Future<Output = Result<(String, String), Error>> + Send;
}

/// The WA pending-delivery handler over the shared report service.
pub struct WaReport<S, A, D, N> {
    reports: Arc<PendingDelivery<S, A>>,
    resolver: JidResolver<D>,
    names: N,
}

impl<S, A, D, N> WaReport<S, A, D, N>
where
    S: ReportStore,
    A: ReportAudit,
    D: DenialAudit,
    N: ReportNames,
{
    /// The handler over `reports` (the process's one instance), `resolver` and `names`.
    pub fn new(
        reports: Arc<PendingDelivery<S, A>>,
        resolver: JidResolver<D>,
        names: N,
    ) -> WaReport<S, A, D, N> {
        WaReport {
            reports,
            resolver,
            names,
        }
    }

    /// The reply messages for `text` from `sender_jid` in `chat_jid`: help, the report for the
    /// resolved party, or one refusal, retry or failure message with no report data.
    pub async fn reply(&self, text: &str, sender_jid: &str, chat_jid: &str) -> Vec<String> {
        let reply = PendingDelivery::wa(&self.reports, &self.resolver, text, sender_jid, chat_jid);
        match reply.await {
            Ok(WaReply::Help) => vec![pending_delivery_help()],
            Ok(WaReply::Report(report)) => match self.body(&report).await {
                Ok(messages) => messages,
                Err(_) => vec![FAILED_TEXT.to_owned()],
            },
            Err(ReportError::Actor) => vec![REFUSED_TEXT.to_owned()],
            Err(ReportError::Timeout) => vec![RETRY_TEXT.to_owned()],
            Err(_) => vec![FAILED_TEXT.to_owned()],
        }
    }

    /// The rendered body: sections grouped by party into buy and sell, no netted term, and no
    /// grand lines (`Report` has no per-commodity grand; evidence/CR-073/defects.md).
    async fn body(&self, report: &Report) -> Result<Vec<String>, Error> {
        let mut parties: Vec<PartyPending> = Vec::new();
        for section in &report.sections {
            let mut commodities = Vec::with_capacity(section.commodities.len());
            for line in &section.commodities {
                commodities.push(self.commodity(line).await?);
            }
            let party = match parties.last_mut() {
                Some(p) if p.party_id.get() == section.party_id => p,
                _ => {
                    parties.push(PartyPending {
                        party_id: PartyId::new(section.party_id),
                        party_name: self.names.party_name(section.party_id).await?,
                        buy: Vec::new(),
                        sell: Vec::new(),
                    });
                    parties
                        .last_mut()
                        .ok_or_else(|| Error::new(ErrorCode::Internal, "no party section"))?
                }
            };
            match section.side.as_str() {
                "buy" => party.buy = commodities,
                "sell" => party.sell = commodities,
                _ => return Err(Error::new(ErrorCode::Internal, "unknown report side")),
            }
        }
        pending_delivery_body(&PendingDeliverySnapshot {
            parties,
            grand_totals: GrandTotals {
                buy: Vec::new(),
                sell: Vec::new(),
            },
        })
    }

    async fn commodity(&self, line: &CommodityLine) -> Result<CommodityPending, Error> {
        let (commodity_name, unit_code) = self.names.commodity(line.commodity_id).await?;
        Ok(CommodityPending {
            commodity_id: CommodityId::new(line.commodity_id),
            commodity_name,
            unit_code,
            booked: Qty::from_e4(line.booked),
            delivered: Qty::from_e4(line.delivered),
            netted: Qty::from_e4(0),
            pending: Qty::from_e4(line.pending),
            rows: line
                .rows
                .iter()
                .map(|r| DateRow {
                    promised_date: r.promised_date.clone(),
                    pending: Qty::from_e4(r.pending),
                    incomplete_qty: Qty::from_e4(r.incomplete_qty),
                })
                .collect(),
        })
    }
}

/// The party's `display_name`, no lock; the same text as `wire/apply_deal.rs` `PARTY_NAME_SQL`.
#[cfg(feature = "postgres")]
const PARTY_NAME_SQL: &str = "SELECT display_name FROM party WHERE id = $1";
/// The commodity's name and base unit; report quantities are e4 of the base unit.
#[cfg(feature = "postgres")]
const COMMODITY_SQL: &str = "SELECT name, base_unit FROM commodity WHERE id = $1";

/// [`ReportNames`] on the `PgDb` reads pool. A missing row, a NULL or blank value, or a query
/// error is `INTERNAL` with a fixed detail.
#[cfg(feature = "postgres")]
pub struct PgReportNames {
    pool: PgPool,
}

#[cfg(feature = "postgres")]
impl PgReportNames {
    /// The reader over `pool` (`PgDb::reads()`); no I/O.
    pub fn new(pool: PgPool) -> PgReportNames {
        PgReportNames { pool }
    }
}

#[cfg(feature = "postgres")]
impl ReportNames for PgReportNames {
    async fn party_name(&self, party_id: i64) -> Result<String, Error> {
        let name = sqlx::query_scalar::<_, Option<String>>(PARTY_NAME_SQL)
            .bind(party_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| names_err("party name: database error"))?;
        filled(name.flatten()).ok_or_else(|| names_err("party name not found"))
    }

    async fn commodity(&self, commodity_id: i64) -> Result<(String, String), Error> {
        let row = sqlx::query_as::<_, (Option<String>, Option<String>)>(COMMODITY_SQL)
            .bind(commodity_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| names_err("commodity name: database error"))?;
        let (name, unit) = row.unwrap_or_default();
        match (filled(name), filled(unit)) {
            (Some(name), Some(unit)) => Ok((name, unit)),
            _ => Err(names_err("commodity name not found")),
        }
    }
}

/// `value` unless it is missing or blank.
#[cfg(feature = "postgres")]
fn filled(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

#[cfg(feature = "postgres")]
fn names_err(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// The parts the spawned report task needs.
struct FlowPorts<S, A, D, N> {
    report: WaReport<S, A, D, N>,
    idem: Arc<dyn Idem>,
    db: Arc<dyn Db>,
    outbox: Arc<dyn Outbox>,
    clock: Arc<dyn Clock>,
}

/// The `WaFlow` in front of `inner` (CR-203): a non-media text that is a report command (any
/// chat) or is in a direct message goes to [`WaReport`]; every other message goes to `inner`
/// unchanged and only to it.
pub struct ReportFlow<S, A, D, N> {
    inner: Arc<dyn WaFlow>,
    ports: Arc<FlowPorts<S, A, D, N>>,
    running: Arc<Mutex<HashSet<String>>>,
    limit: TaskLimit,
}

impl<S, A, D, N> ReportFlow<S, A, D, N>
where
    S: ReportStore + 'static,
    A: ReportAudit + 'static,
    D: DenialAudit + 'static,
    N: ReportNames + 'static,
{
    /// The flow over `inner`, answering through `report`, claiming on `idem` and writing the
    /// replies through `db` and `outbox`; t0 on `clock`; its tasks count against `limit`.
    pub fn new(
        inner: Arc<dyn WaFlow>,
        report: WaReport<S, A, D, N>,
        idem: Arc<dyn Idem>,
        db: Arc<dyn Db>,
        outbox: Arc<dyn Outbox>,
        clock: Arc<dyn Clock>,
        limit: TaskLimit,
    ) -> ReportFlow<S, A, D, N> {
        ReportFlow {
            inner,
            ports: Arc::new(FlowPorts {
                report,
                idem,
                db,
                outbox,
                clock,
            }),
            running: Arc::new(Mutex::new(HashSet::new())),
            limit,
        }
    }

    /// As `InboundFlow::handle`: a spent budget is `Deadline` and a full [`TaskLimit`] (shared
    /// with `InboundFlow`) is `Busy`, both before the claim; then the report on a spawned task, cancelled with no write
    /// at t0 + [`TASK_DEADLINE`]; the ack never waits for it. A message whose task is already
    /// running is acked with no second spawn.
    async fn handle(
        &self,
        msg: WaInbound,
        text: String,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> Result<InboundAck, Error> {
        if elapsed_ms >= budget_ms {
            return Err(Error::new(ErrorCode::Deadline, "inbound budget spent"));
        }
        let now = self.ports.clock.monotonic().as_duration();
        let t0 = Mono::from_duration(now.saturating_sub(Duration::from_millis(elapsed_ms.into())));
        let slot = {
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            if running.contains(&msg.msg_id) {
                None
            } else if let Some(permit) = self.limit.try_reserve() {
                running.insert(msg.msg_id.clone());
                Some(Slot {
                    running: Arc::clone(&self.running),
                    msg_id: msg.msg_id.clone(),
                    _permit: permit,
                })
            } else {
                return Err(Error::new(ErrorCode::Busy, "report tasks full"));
            }
        };
        let attempt_id = match self.ports.idem.claim(&msg.msg_id, t0).await? {
            Claim::Done(stored) => return Ok(InboundAck::Replay(stored)),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(Error::new(ErrorCode::Internal, "unknown claim state")),
        };
        let ack = InboundAck::Accepted { eyes: false };
        let Some(slot) = slot else {
            return Ok(ack);
        };
        let Some(deadline) = t0.checked_add(TASK_DEADLINE) else {
            return Ok(ack);
        };
        let ports = Arc::clone(&self.ports);
        tokio::spawn(async move {
            let _slot = slot;
            let expired = ports.clock.sleep_until(deadline);
            tokio::select! {
                biased;
                () = expired => {}
                () = run(&ports, &msg, attempt_id, &text) => {}
            }
        });
        Ok(ack)
    }
}

/// The task body: the report, then [`close`]; a failed close is one stderr line.
async fn run<S, A, D, N>(ports: &FlowPorts<S, A, D, N>, msg: &WaInbound, attempt_id: i32, text: &str)
where
    S: ReportStore,
    A: ReportAudit,
    D: DenialAudit,
    N: ReportNames,
{
    let replies = ports.report.reply(text, &msg.sender, &msg.chat_jid).await;
    if let Err(e) = close(ports, msg, attempt_id, &replies).await {
        eprintln!(
            "toolaah-core-bin: pending-delivery WA reply not written: {} msg {}",
            e.code.as_str(),
            msg.msg_id
        );
    }
}

/// One txn: each reply in order as a `wa_reply`, then the claim DONE (200), then COMMIT. Any
/// error drops the txn (rollback) and leaves the claim to the sweeper.
async fn close<S, A, D, N>(
    ports: &FlowPorts<S, A, D, N>,
    msg: &WaInbound,
    attempt_id: i32,
    replies: &[String],
) -> Result<(), Error> {
    let mut tx = ports.db.tx().await?;
    for text in replies {
        let payload = json!({"chat_jid": msg.chat_jid, "reply_to": msg.msg_id, "text": text});
        ports
            .outbox
            .enqueue(&mut tx, OutboxKind::WaReply, payload.to_string())
            .await?;
    }
    let mut result = StoredResult::default();
    result.http_status = Some(200);
    ports
        .idem
        .finish(&mut tx, &msg.msg_id, attempt_id, result)
        .await?;
    tx.commit().await
}

/// The text [`ReportFlow`] takes: no media, non-empty, and a report command or in a DM.
fn report_text(msg: &WaInbound) -> Option<String> {
    if msg.media_ref.is_some() {
        return None;
    }
    let text = msg.text.as_deref().filter(|t| !t.is_empty())?;
    (is_report_command(text) || msg.chat_jid.ends_with(DM_SUFFIX)).then(|| text.to_owned())
}

/// A running message id and its shared slot; dropping it frees both.
struct Slot {
    running: Arc<Mutex<HashSet<String>>>,
    msg_id: String,
    _permit: TaskPermit,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.msg_id);
    }
}

impl<S, A, D, N> WaFlow for ReportFlow<S, A, D, N>
where
    S: ReportStore + 'static,
    A: ReportAudit + 'static,
    D: DenialAudit + 'static,
    N: ReportNames + 'static,
{
    // Hand-written `async_trait` shape: `async-trait` is only a dev-dependency here.
    fn inbound<'life0, 'async_trait>(
        &'life0 self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> BoxFut<'async_trait, InboundAck>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match report_text(&msg) {
                Some(text) => self.handle(msg, text, elapsed_ms, budget_ms).await,
                None => self.inner.inbound(msg, elapsed_ms, budget_ms).await,
            }
        })
    }
}
