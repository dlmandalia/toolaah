//! `DeliveryNet::deliver`: txn §3 steps 0-12 over `Db`, `Idem`, `Ledger`, `Settings` and the FR-55
//! seam (12-delta-v061-txn.md §3; ADR-017 F8).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use toolaah_ports::{
    Claim, Db, Error, ErrorCode, FieldErr, Idem, IstDate, Ledger, Mono, NewEvent, Param, Settings,
    StoredResult, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AllocationId, DocId, Qty, TradeId, Version};

use super::error::DeliveryNetError;
use super::read::{Live, Snapshot, TradeInfo, add, internal, overflow, read};
use super::seam::{Fr55Extra, NetFr55};
use super::sql::{
    ALLOC_DO_SQL, ALLOC_LOCK_SQL, ALLOC_STATE_SQL, ALLOC_VERSION_SQL, ASK_SERIES_BUMP_SQL,
    ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, CREDIT_INSERT_SQL, INVOICE_ROOT_SQL,
    LOCK_TIMEOUT_SQL, MEMBER_INSERT_SQL, MSG_CLAIM_FENCE_SQL, NET_ASK_EXPIRE_SQL,
    NET_ASK_INSERT_SQL, NET_CREDITED_SQL, NET_E4_SQL, NET_FULFIL_SQL, NET_INSERT_SQL,
    NET_INVOICE_INSERT_SQL, NET_KEY_EXISTS_SQL, NET_LOCK_SQL, RELEASE_SQL, TRADE_LOCK_SQL,
};
use super::{DEFAULT_ISSUER_KEY, FR60_DELIVERY_JID_KEY};
use crate::carry_settle_ask::format_q_no;

/// One delivery: a DO handover with its FR-56 final trades.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryNetReq {
    /// Idempotency-Key (UI) or the WA message claim key; claimed before BEGIN.
    pub key: String,
    /// Claim start on the core monotonic clock.
    pub t0: Mono,
    /// Source, actor and msg_id of the events.
    pub ctx: WriteCtx,
    /// Event time.
    pub at: UtcTime,
    /// The DO (`doc(kind='DO')`) handed over; stamped on every allocation and keys the new nets.
    pub do_id: DocId,
    /// The allocations handed over.
    pub allocations: Vec<AllocationId>,
    /// The physical handover date (FR-79).
    pub delivery_date: IstDate,
    /// Trades whose FR-56 final delivery this is (M10); the caller decides finality.
    pub final_trades: Vec<TradeId>,
}

/// The delivery txn over the M01 `Db`, M03 `Idem`, M02 `Ledger`, M04 `Settings` and the FR-55 seam.
#[derive(Clone)]
pub struct DeliveryNet {
    db: Arc<dyn Db>,
    idem: Arc<dyn Idem>,
    ledger: Arc<dyn Ledger>,
    settings: Arc<dyn Settings>,
    fr55: Arc<dyn NetFr55>,
}

/// One attempt's outcome: committed, or `$cand` / `$nets` changed under the trade lock.
enum Attempt {
    Done(StoredResult),
    Changed,
}

/// A net inserted at step 6 of this txn.
struct NewNet {
    id: i64,
    net_e4: i64,
    members: Vec<i64>,
}

impl DeliveryNet {
    /// The flow over the given ports.
    pub fn new(
        db: Arc<dyn Db>,
        idem: Arc<dyn Idem>,
        ledger: Arc<dyn Ledger>,
        settings: Arc<dyn Settings>,
        fr55: Arc<dyn NetFr55>,
    ) -> DeliveryNet {
        DeliveryNet {
            db,
            idem,
            ledger,
            settings,
            fr55,
        }
    }

    /// Runs txn §3: claim before BEGIN (`Done` is the stored 200 with no txn), then one attempt,
    /// retried once when the step 2 re-read differs or a statement hits 40P01. A second change is
    /// 3004 `BUSY`. Every refusal and error drops the txn uncommitted.
    pub async fn deliver(&self, req: &DeliveryNetReq) -> Result<StoredResult, DeliveryNetError> {
        let ids = sorted_ids(&req.allocations)?;
        let mut finals = req.final_trades.clone();
        finals.sort_unstable();
        finals.dedup();
        let attempt_id = match self.idem.claim(&req.key, req.t0).await? {
            Claim::Done(stored) => return Ok(stored),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(internal("unknown claim state").into()),
        };
        let mut retried = false;
        loop {
            match self.attempt(req, &ids, &finals, attempt_id).await {
                Ok(Attempt::Done(stored)) => return Ok(stored),
                Ok(Attempt::Changed) if !retried => {}
                Ok(Attempt::Changed) => {
                    return Err(DeliveryNetError::Port(Error::new(
                        ErrorCode::Busy,
                        "delivery trades or nets changed twice under the lock",
                    )));
                }
                Err(DeliveryNetError::Port(e))
                    if e.code == ErrorCode::RetryExhausted && !retried => {}
                Err(e) => return Err(e),
            }
            retried = true;
        }
    }

    /// Steps 0-12 in one txn. Returning drops `tx`, so any early return rolls back.
    async fn attempt(
        &self,
        req: &DeliveryNetReq,
        ids: &[AllocationId],
        finals: &[TradeId],
        attempt_id: i32,
    ) -> Result<Attempt, DeliveryNetError> {
        let mut tx = self.db.tx().await?;
        // Step 0: lock_timeout, then the claim fence.
        tx.execute(LOCK_TIMEOUT_SQL, &[]).await?;
        let held = tx
            .fetch_i64(MSG_CLAIM_FENCE_SQL, &[Param::Text(req.key.clone().into())])
            .await?;
        if held != Some(i64::from(attempt_id)) {
            return Err(
                Error::new(ErrorCode::ClaimLeaseLost, "claim attempt is not current").into(),
            );
        }

        // Steps 1-2: pre-read, the ONE trade lock statement, re-read.
        let pre = read(&mut tx, ids, finals).await?;
        let locked = tx
            .execute(TRADE_LOCK_SQL, &[id_array(&pre.lock_set)])
            .await?;
        if usize::try_from(locked).ok() != Some(pre.lock_set.len()) {
            return Err(internal("a trade to lock is missing").into());
        }
        let snap = read(&mut tx, ids, finals).await?;
        if !snap.same_sets(&pre) {
            return Ok(Attempt::Changed);
        }

        // Step 3: refusals under trade X, before any write.
        if snap.nets.iter().any(|n| n.1 == Live::PriceDiff) {
            return Err(DeliveryNetError::Refused);
        }
        let groups = groups(&snap)?;
        for &(party, commodity) in groups.keys() {
            let key = [
                Param::I64(req.do_id.get()),
                Param::I64(party),
                Param::I64(commodity),
            ];
            if tx.fetch_i64(NET_KEY_EXISTS_SQL, &key).await?.is_some() {
                return Err(DeliveryNetError::HandoverDone);
            }
        }

        // Step 4: allocations RELEASED and stamped with the DO.
        let released = release(&mut tx, req, ids).await?;
        // Step 5: credit (R-1 a).
        let fulfilled_sp = credit(&mut tx, &snap, req.do_id).await?;
        // Step 6: new nets.
        let new_nets = insert_nets(&mut tx, &snap, &groups, req.do_id).await?;

        // Step 7: FR-55 for every trade except this txn's new members (M3), on the uncredited extra.
        let skip: BTreeSet<i64> = new_nets
            .iter()
            .flat_map(|n| n.members.iter().copied())
            .collect();
        let mut seam_events = Vec::new();
        for t in snap.trades.iter().filter(|t| !skip.contains(&t.id)) {
            let extra = t
                .added
                .checked_sub(remainder(t)?)
                .ok_or_else(overflow)?
                .max(0);
            if extra > 0 {
                let call = Fr55Extra {
                    trade_id: TradeId::new(t.id),
                    extra: Qty::from_e4(extra),
                    new_member: false,
                };
                let events = self
                    .fr55
                    .bill_extra(&mut tx, &req.ctx, req.at, &call)
                    .await?;
                seam_events.extend(events);
            }
        }

        // Steps 8-9: series and the new net asks, then the FU-from-SP expiry.
        self.asks(&mut tx, &new_nets).await?;
        for net in fulfilled_sp {
            tx.execute(NET_ASK_EXPIRE_SQL, &[Param::Text(net.to_string().into())])
                .await?;
        }

        // Step 10 adds no outbox row of its own. Step 11: claim DONE. Step 12: head, last.
        let stored = stored_result(req, ids, &new_nets);
        self.idem
            .finish(&mut tx, &req.key, attempt_id, stored.clone())
            .await?;
        let event = handover_event(&req.ctx, req.delivery_date, &released, req.at);
        self.ledger.append(&mut tx, event).await?;
        for event in seam_events {
            self.ledger.append(&mut tx, event).await?;
        }
        tx.commit().await?;
        Ok(Attempt::Done(stored))
    }

    /// Steps 8-9 for the nets with `net_e4 <> 0`: the ASK series upsert and lock once, one bump per
    /// ask, then the asks by sign. 0 rows on a net created in this txn is `INTERNAL` (m3).
    async fn asks(&self, tx: &mut Box<dyn Tx>, nets: &[NewNet]) -> Result<(), DeliveryNetError> {
        let asking: Vec<&NewNet> = nets.iter().filter(|n| n.net_e4 != 0).collect();
        if asking.is_empty() {
            return Ok(());
        }
        let jid = delivery_jid(self.settings.as_ref())?;
        let issuer = [Param::I64(issuer(self.settings.as_ref())?)];
        tx.execute(ASK_SERIES_UPSERT_SQL, &issuer).await?;
        let next = tx
            .fetch_i64(ASK_SERIES_LOCK_SQL, &issuer)
            .await?
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| internal("ASK series has no next number"))?;
        for _ in &asking {
            tx.execute(ASK_SERIES_BUMP_SQL, &issuer).await?;
        }
        for (no, net) in (next..).zip(&asking) {
            let kind = if net.net_e4 > 0 {
                "net_fix"
            } else {
                "carry_settle"
            };
            let rows = tx
                .execute(
                    NET_ASK_INSERT_SQL,
                    &[
                        Param::Text(format_q_no(no).into()),
                        Param::Text(kind.into()),
                        Param::Text(jid.clone().into()),
                        Param::I64(net.id),
                    ],
                )
                .await?;
            if rows != 1 {
                return Err(
                    internal("net ask insert hit 0 rows on a net created in this txn").into(),
                );
            }
        }
        Ok(())
    }
}

/// Step 4: one lock statement for the allocations, every state and DO stamp checked before any
/// write (as `handover::flow::plan`), then one release per allocation. Returns `(id, new version)`.
async fn release(
    tx: &mut Box<dyn Tx>,
    req: &DeliveryNetReq,
    ids: &[AllocationId],
) -> Result<Vec<(AllocationId, Version)>, DeliveryNetError> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    tx.execute(ALLOC_LOCK_SQL, &[id_array(&raw)]).await?;
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        let p = [Param::I64(id.get())];
        let state = tx
            .fetch_i64(ALLOC_STATE_SQL, &p)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "allocation not found"))?;
        match state {
            1 | 2 => {}
            0 | 5 => return Err(invalid("state", "allocation is not booked").into()),
            3 | 4 => {
                return Err(Error::new(
                    ErrorCode::ReleasedLocked,
                    "allocation already handed over",
                )
                .into());
            }
            _ => return Err(internal("unknown allocation state").into()),
        }
        if let Some(stamped) = tx.fetch_i64(ALLOC_DO_SQL, &p).await?
            && stamped != req.do_id.get()
        {
            return Err(DeliveryNetError::NetImmut);
        }
        let version = tx
            .fetch_i64(ALLOC_VERSION_SQL, &p)
            .await?
            .and_then(|v| i32::try_from(v).ok())
            .map(Version::new)
            .ok_or_else(|| internal("allocation version out of range"))?;
        rows.push((*id, version));
    }
    let date = ymd(req.delivery_date);
    let mut done = Vec::with_capacity(rows.len());
    for (id, version) in rows {
        let params = [
            Param::I64(id.get()),
            Param::Text(date.clone().into()),
            Param::I64(req.do_id.get()),
            Param::I64(i64::from(version.get())),
        ];
        if tx.execute(RELEASE_SQL, &params).await? == 0 {
            return Err(Error::new(ErrorCode::VersionStale, "allocation version moved").into());
        }
        let next = version
            .next()
            .map_err(|_| internal("allocation version out of range"))?;
        done.push((id, next));
    }
    Ok(done)
}

/// Step 5 (R-1 a): ONE net lock statement, then per net (ascending id) and member (ascending
/// trade) `credit = LEAST(rem_t, add_t, p_rem)` with all three running. Returns the nets moved
/// SP > FULFILLED (their `carry_settle` ask expires at step 9).
async fn credit(
    tx: &mut Box<dyn Tx>,
    snap: &Snapshot,
    do_id: DocId,
) -> Result<Vec<i64>, DeliveryNetError> {
    if snap.nets.is_empty() {
        return Ok(Vec::new());
    }
    let net_ids: Vec<i64> = snap.nets.iter().map(|n| n.0).collect();
    let locked = tx.execute(NET_LOCK_SQL, &[id_array(&net_ids)]).await?;
    if usize::try_from(locked).ok() != Some(net_ids.len()) {
        return Err(internal("a net to lock is missing").into());
    }
    let mut rem = BTreeMap::new();
    let mut added = BTreeMap::new();
    for t in &snap.trades {
        rem.insert(t.id, remainder(t)?);
        added.insert(t.id, t.added);
    }
    let mut fulfilled_sp = Vec::new();
    for (&(net, status), members) in snap.nets.iter().zip(&snap.members) {
        if !status.takes_credit() {
            continue;
        }
        let p = [Param::I64(net)];
        let net_e4 = must(tx, NET_E4_SQL, &p).await?;
        let credited = must(tx, NET_CREDITED_SQL, &p).await?;
        let mut p_rem = net_e4
            .checked_neg()
            .and_then(|n| n.checked_sub(credited))
            .ok_or_else(overflow)?;
        if p_rem <= 0 {
            continue;
        }
        for trade in members {
            let (Some(r), Some(a)) = (rem.get_mut(trade), added.get_mut(trade)) else {
                continue;
            };
            let credit = (*r).min(*a).min(p_rem);
            if credit <= 0 {
                continue;
            }
            let params = [
                Param::I64(net),
                Param::I64(*trade),
                Param::I64(do_id.get()),
                Param::I64(credit),
            ];
            if tx.execute(CREDIT_INSERT_SQL, &params).await? == 1 {
                *r -= credit;
                *a -= credit;
                p_rem -= credit;
            }
            if p_rem == 0 {
                tx.execute(NET_FULFIL_SQL, &p).await?;
                if status == Live::AwaitPick {
                    fulfilled_sp.push(net);
                }
                break;
            }
        }
    }
    Ok(fulfilled_sp)
}

/// Step 6: one net per `$cand` group in `ORDER BY party_id, commodity_id` (m7), its members, and
/// the invoice link when the DO's chain exists. Any error drops the whole txn (23505 is 2033).
async fn insert_nets(
    tx: &mut Box<dyn Tx>,
    snap: &Snapshot,
    groups: &BTreeMap<(i64, i64), Vec<i64>>,
    do_id: DocId,
) -> Result<Vec<NewNet>, DeliveryNetError> {
    let mut out = Vec::with_capacity(groups.len());
    for (&(party, commodity), trades) in groups {
        let members: Vec<&TradeInfo> = trades.iter().filter_map(|t| snap.trade(*t)).collect();
        let (mut net_e4, mut petis, mut w_e4) = (0_i64, 0_i64, 0_i64);
        for m in &members {
            net_e4 = add(net_e4, m.d)?;
            petis = add(petis, m.petis)?;
            w_e4 = add(w_e4, m.w)?;
        }
        let status = match net_e4 {
            0 => "NET_ZERO",
            n if n > 0 => "AWAIT_FIX",
            _ => "AWAIT_PICK",
        };
        let id = tx
            .fetch_i64(
                NET_INSERT_SQL,
                &[
                    Param::I64(do_id.get()),
                    Param::I64(party),
                    Param::I64(commodity),
                    Param::I64(net_e4),
                    Param::I64(petis),
                    Param::I64(w_e4),
                    Param::Text(status.into()),
                ],
            )
            .await?
            .ok_or_else(|| internal("net insert returned no id"))?;
        for m in &members {
            let after = add(m.delivered, m.added)?;
            let resid = m.qty.checked_sub(after).ok_or_else(overflow)?.max(0);
            tx.execute(
                MEMBER_INSERT_SQL,
                &[
                    Param::I64(id),
                    Param::I64(m.id),
                    Param::I64(m.petis),
                    Param::I64(m.w),
                    Param::I64(m.d),
                    Param::I64(resid),
                ],
            )
            .await?;
        }
        let key = [Param::I64(party), Param::I64(do_id.get())];
        if let Some(root) = tx.fetch_i64(INVOICE_ROOT_SQL, &key).await? {
            tx.execute(NET_INVOICE_INSERT_SQL, &[Param::I64(id), Param::I64(root)])
                .await?;
        }
        out.push(NewNet {
            id,
            net_e4,
            members: members.iter().map(|m| m.id).collect(),
        });
    }
    Ok(out)
}

/// `$cand` grouped by (`counterparty_id`, `commodity_id`), keys ascending.
fn groups(snap: &Snapshot) -> Result<BTreeMap<(i64, i64), Vec<i64>>, Error> {
    let mut out: BTreeMap<(i64, i64), Vec<i64>> = BTreeMap::new();
    for id in &snap.cand {
        let t = snap
            .trade(*id)
            .ok_or_else(|| internal("candidate trade not read"))?;
        let party = t
            .party
            .ok_or_else(|| internal("candidate is not a sell trade"))?;
        out.entry((party, t.commodity)).or_default().push(t.id);
    }
    Ok(out)
}

/// `rem_t = GREATEST(qty_t - delivered_before_t, 0)`.
fn remainder(t: &TradeInfo) -> Result<i64, Error> {
    Ok(t.qty.checked_sub(t.delivered).ok_or_else(overflow)?.max(0))
}

async fn must(tx: &mut Box<dyn Tx>, sql: &'static str, params: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, params)
        .await?
        .ok_or_else(|| internal("locked net row vanished"))
}

/// `{1,2,3}`, bound as `$1::text::bigint[]`.
fn id_array(ids: &[i64]) -> Param {
    let mut s = String::with_capacity(2 + 12 * ids.len());
    s.push('{');
    for (i, id) in ids.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        let _ = write!(s, "{sep}{id}");
    }
    s.push('}');
    Param::Text(s.into())
}

/// The ids ascending; `VALIDATION` on `allocations` when empty or repeated (as
/// `handover::flow::sorted_ids`).
fn sorted_ids(allocations: &[AllocationId]) -> Result<Vec<AllocationId>, Error> {
    if allocations.is_empty() {
        return Err(invalid("required", "no allocations to hand over"));
    }
    let mut ids = allocations.to_vec();
    ids.sort_unstable();
    if ids.windows(2).any(|w| w.first() == w.last()) {
        return Err(invalid("unique", "allocation listed twice"));
    }
    Ok(ids)
}

fn invalid(rule: &'static str, detail: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new("allocations", rule));
    e
}

/// The stored 200: the DO, the allocations released and the nets created.
fn stored_result(req: &DeliveryNetReq, ids: &[AllocationId], nets: &[NewNet]) -> StoredResult {
    let mut body = String::with_capacity(64 + 12 * (ids.len() + nets.len()));
    let _ = write!(body, r#"{{"do_id":{},"allocations":["#, req.do_id.get());
    for (i, id) in ids.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        let _ = write!(body, "{sep}{}", id.get());
    }
    body.push_str(r#"],"nets":["#);
    for (i, n) in nets.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        let _ = write!(body, "{sep}{}", n.id);
    }
    body.push_str("]}");
    let mut stored = StoredResult::default();
    stored.http_status = Some(200);
    stored.result = Some(body);
    stored
}

/// The `allocation.handover` event, same shape as `PgHandoverStore`'s: object ids comma-joined,
/// `after` = `{"delivery_date":..,"allocations":[{"id":..,"version":..}]}`.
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

/// `YYYY-MM-DD`, bound for `$2::date` and written in `after`.
fn ymd(d: IstDate) -> String {
    let mut s = String::with_capacity(10);
    let _ = write!(s, "{:04}-{:02}-{:02}", d.year, d.month, d.day);
    s
}

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// The Settings `fr60_delivery_jid`: a non-blank JSON string, quotes stripped and trimmed (as
/// `pg::PgCarrySettleAskHook`).
fn delivery_jid(settings: &dyn Settings) -> Result<String, Error> {
    let unset = || validation("fr60_delivery_jid is not set");
    let text = match settings.get(FR60_DELIVERY_JID_KEY) {
        Ok(s) => s.value,
        Err(e) if e.code == ErrorCode::NotFound => return Err(unset()),
        Err(e) => return Err(e),
    };
    let jid = text
        .trim()
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .map(str::trim)
        .filter(|j| !j.is_empty())
        .ok_or_else(unset)?;
    Ok(jid.to_owned())
}

/// The Settings `default_issuer`: a JSON integer or a JSON string of digits, > 0 (as
/// `pg::PgCarrySettleAskHook`).
fn issuer(settings: &dyn Settings) -> Result<i64, Error> {
    let text = match settings.get(DEFAULT_ISSUER_KEY) {
        Ok(s) => s.value,
        Err(e) if e.code == ErrorCode::NotFound => {
            return Err(validation("default_issuer is not set"));
        }
        Err(e) => return Err(e),
    };
    let text = text.trim();
    let raw = match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(inner) => inner,
        None => text,
    };
    raw.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .ok_or_else(|| validation("default_issuer is not an issuer id"))
}
