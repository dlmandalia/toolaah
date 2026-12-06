//! `NetAsks::fix_reply` (txn2 §2) and `NetAsks::pick` (txn2 §4) over `Db`, `Idem`, `Ledger` and the
//! three U2.64 seams (12-delta-v061-txn2.md; ADR-017 F8; NFR-17).

use std::sync::Arc;

use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, Ledger, Mono, NewEvent, Param, StoredResult, Tx, UtcTime,
    WriteCtx,
};
use toolaah_types::{AskId, IssuerId, TradeId, Version};

use super::error::{ALERT_PREFIX, NetAskError};
use super::events::{
    NO_INVOICE, NetEventKeys, fix_answer_json, net_extra_billed_event, net_short_carry_fwd_event,
};
use super::seam::{
    Fix, NetBill, NetBillOutcome, NetMember, NetMemberRates, NetRow, NetSettle, NetSettleOutcome,
};
use super::sql::{
    ASK_SERIES_BUMP_SQL, ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, CURRENT_INVOICE_SQL,
    FIX_ASK_ANSWER_CAS_SQL, FIX_ASK_OPEN_READ_SQL, FIX_ASK_STORE_SQL, INVOICE_NO_CHUNK_SQL,
    INVOICE_NO_LEN_SQL, LOCK_TIMEOUT_SQL, MEMBER_NEXT_SQL, MSG_CLAIM_FENCE_SQL, NET_E4_SQL,
    NET_EXTRA_BILLED_CAS_SQL, NET_FIX_ASK_INSERT_SQL, NET_FIX_ASK_OUTBOX_SQL, NET_LINK_SQL,
    NET_LOCK_SQL, NET_PETIS_SQL, NET_W_SQL, P_REM_SQL, PICK_ASK_ANSWER_CAS_SQL, PICK_NET_CAS_SQL,
    SEAM_OUTBOX_SQL, TRADE_LOCK_SQL, TRADE_VERSION_SQL,
};
use crate::carry_settle_ask::{PickChannel, format_q_no};

/// Longest `invoice_no` the carry reads into an event, in bytes.
const MAX_INVOICE_NO_BYTES: i64 = 64;

/// One `net_fix` reply, already parsed by the caller (`toolaah_wa_parse::net_fix`): an unparsable
/// text is 2032 there and never reaches [`NetAsks::fix_reply`]. WA only (bound by quote).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetFixReq {
    /// The WA message claim key; claimed before BEGIN.
    pub key: String,
    /// Claim start on the core monotonic clock.
    pub t0: Mono,
    /// Source, actor and msg_id of the events; the actor is `answered_by`.
    pub ctx: WriteCtx,
    /// Event time.
    pub at: UtcTime,
    /// The quoted `net_fix` ask.
    pub ask_id: AskId,
    /// The ask's net (`payload.net_id`).
    pub net_id: i64,
    /// `(fix_mcx_p, fix_prem_p, fix_rate_p)`.
    pub fix: Fix,
}

/// What a fix reply did; each carries the stored NFR-17 200.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetFixOutcome {
    /// EF with a link: EF > EB, billed, ask ANSWERED, K `EXTRA_BILLED` events.
    Billed(StoredResult),
    /// EF with no link: the fix stored on the OPEN ask for the link wake; nothing else written.
    Stored(StoredResult),
    /// PD: settled through the seam, ask ANSWERED, the seam's events.
    Settled(StoredResult),
}

impl NetFixOutcome {
    /// The stored 200 result.
    pub fn stored(&self) -> &StoredResult {
        match self {
            NetFixOutcome::Billed(s) | NetFixOutcome::Stored(s) | NetFixOutcome::Settled(s) => s,
        }
    }
}

/// The pick on a net `carry_settle` ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetPickKind {
    /// FR-158: SP > CARRIED, K `SHORT_CARRY_FWD` events.
    Carry,
    /// FR-159: SP > PRICE_DIFF_AWAIT_FIX and a new OPEN `net_fix` ask; no event.
    PriceDiff,
}

impl NetPickKind {
    const fn as_str(self) -> &'static str {
        match self {
            NetPickKind::Carry => "carry",
            NetPickKind::PriceDiff => "price_diff",
        }
    }

    const fn to_status(self) -> &'static str {
        match self {
            NetPickKind::Carry => "CARRIED",
            NetPickKind::PriceDiff => "PRICE_DIFF_AWAIT_FIX",
        }
    }
}

/// One pick on the OPEN net `carry_settle` ask `ask_id` of `net_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetPickReq {
    /// Idempotency-Key (UI) or the WA message claim key; claimed before BEGIN.
    pub key: String,
    /// Claim start on the core monotonic clock.
    pub t0: Mono,
    /// Source, actor and msg_id of the events; the actor is `answered_by`.
    pub ctx: WriteCtx,
    /// Event time.
    pub at: UtcTime,
    /// WA picks take the step 0 `msg_claim` fence; UI picks do not.
    pub channel: PickChannel,
    pub ask_id: AskId,
    pub net_id: i64,
    pub kind: NetPickKind,
    /// The issuer whose ASK series numbers the new `net_fix` ask (price diff).
    pub issuer_id: IssuerId,
    /// The LKS Delivery group JID the new `net_fix` ask posts to (price diff).
    pub chat_jid: String,
}

/// The fix reply and the pick over the M01 `Db`, M03 `Idem`, M02 `Ledger` and the U2.64 seams.
#[derive(Clone)]
pub struct NetAsks {
    db: Arc<dyn Db>,
    idem: Arc<dyn Idem>,
    ledger: Arc<dyn Ledger>,
    bill: Arc<dyn NetBill>,
    settle: Arc<dyn NetSettle>,
    rates: Arc<dyn NetMemberRates>,
}

/// The status codes of [`NET_LOCK_SQL`].
const AWAIT_FIX: i64 = 2;
const PRICE_DIFF_AWAIT_FIX: i64 = 6;

impl NetAsks {
    /// The service over the given ports and seams.
    pub fn new(
        db: Arc<dyn Db>,
        idem: Arc<dyn Idem>,
        ledger: Arc<dyn Ledger>,
        bill: Arc<dyn NetBill>,
        settle: Arc<dyn NetSettle>,
        rates: Arc<dyn NetMemberRates>,
    ) -> NetAsks {
        NetAsks {
            db,
            idem,
            ledger,
            bill,
            settle,
            rates,
        }
    }

    /// txn2 §2: claim before BEGIN (`Done` is the stored first result, no txn), then 0 fence,
    /// 1 member lock, 2 net FOR UPDATE, unlocked link read and OPEN-ask read, then by status: EF
    /// with a link bills, EF without one stores the answer, PD hands to settle. Any other status,
    /// a missing net or an answered ask is 2030. Every refusal or error drops the txn uncommitted.
    pub async fn fix_reply(&self, req: &NetFixReq) -> Result<NetFixOutcome, NetAskError> {
        let attempt_id = match self.idem.claim(&req.key, req.t0).await? {
            Claim::Done(stored) => return replay(stored),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(internal("unknown claim state").into()),
        };
        let mut tx = self.db.tx().await?;
        tx.execute(LOCK_TIMEOUT_SQL, &[]).await?;
        fence(&mut tx, &req.key, attempt_id).await?;
        let members = lock_members(&mut tx, req.net_id).await?;
        let status = tx
            .fetch_i64(NET_LOCK_SQL, &[Param::I64(req.net_id)])
            .await?
            .ok_or(NetAskError::Refused)?;
        let net = read_net(&mut tx, req.net_id).await?;
        let net_text = Param::Text(req.net_id.to_string().into());
        let open = tx
            .fetch_i64(
                FIX_ASK_OPEN_READ_SQL,
                &[Param::I64(req.ask_id.get()), net_text.clone()],
            )
            .await?;
        if open.is_none() {
            return Err(NetAskError::Refused);
        }
        let answer = Param::Text(fix_answer_json(req.fix).into());
        let ask_params = [
            Param::I64(req.ask_id.get()),
            answer,
            Param::Text(req.ctx.actor.clone().into()),
            net_text,
        ];
        let (mcx, prem, rate) = req.fix;

        match (status, net.link) {
            (AWAIT_FIX, Some(_)) => {
                let rows = tx
                    .execute(
                        NET_EXTRA_BILLED_CAS_SQL,
                        &[
                            Param::I64(req.net_id),
                            Param::I64(mcx.paise()),
                            Param::I64(prem.paise()),
                            Param::I64(rate.paise()),
                        ],
                    )
                    .await?;
                if rows != 1 {
                    return Err(NetAskError::Refused);
                }
                let billed = self
                    .bill
                    .bill(&mut tx, &req.ctx, req.at, &net, req.fix)
                    .await
                    .map_err(NetAskError::Port)?;
                let (inv_no, note_events, outbox) = match billed {
                    NetBillOutcome::Line { inv_no } => (inv_no, Vec::new(), Vec::new()),
                    NetBillOutcome::NetExtraNote {
                        inv_no,
                        events,
                        outbox,
                    } => (inv_no, events, outbox),
                };
                answer_ask(&mut tx, FIX_ASK_ANSWER_CAS_SQL, &ask_params).await?;
                write_outbox(&mut tx, outbox).await?;
                let stored = self
                    .finish(&mut tx, &req.key, attempt_id, fix_body("billed", req))
                    .await?;
                let keys = NetEventKeys {
                    net_id: req.net_id,
                    inv_no: &inv_no,
                    petis: net.petis,
                    net_e4: net.net_e4,
                };
                for m in &members {
                    let event = net_extra_billed_event(req.at, &req.ctx, *m, &keys, rate)?;
                    self.ledger.append(&mut tx, event).await?;
                }
                self.append_all(&mut tx, note_events).await?;
                tx.commit().await?;
                Ok(NetFixOutcome::Billed(stored))
            }
            (AWAIT_FIX, None) => {
                answer_ask(&mut tx, FIX_ASK_STORE_SQL, &ask_params).await?;
                let stored = self
                    .finish(&mut tx, &req.key, attempt_id, fix_body("stored", req))
                    .await?;
                tx.commit().await?;
                Ok(NetFixOutcome::Stored(stored))
            }
            (PRICE_DIFF_AWAIT_FIX, _) => {
                let settled = self
                    .settle
                    .settle(&mut tx, &req.ctx, req.at, &net, &members, req.fix)
                    .await
                    .map_err(NetAskError::Port)?;
                let (events, outbox) = match settled {
                    NetSettleOutcome::Refused => return Err(NetAskError::Refused),
                    NetSettleOutcome::RateIncomplete => return Err(NetAskError::RateIncomplete),
                    NetSettleOutcome::Settled { events, outbox } => (events, outbox),
                };
                answer_ask(&mut tx, FIX_ASK_ANSWER_CAS_SQL, &ask_params).await?;
                write_outbox(&mut tx, outbox).await?;
                let stored = self
                    .finish(&mut tx, &req.key, attempt_id, fix_body("settled", req))
                    .await?;
                self.append_all(&mut tx, events).await?;
                tx.commit().await?;
                Ok(NetFixOutcome::Settled(stored))
            }
            _ => Err(NetAskError::Refused),
        }
    }

    /// txn2 §4: claim before BEGIN, 0 fence (WA), 1 member lock, 2 (price diff) the 2031 pre-check,
    /// 3 net CAS SP > CF / PD (the CAS takes the row lock; no FOR UPDATE before it), 3b `p_rem`,
    /// 4 (price diff) ASK `series`, 5 the `carry_settle` ask CAS, 6 (price diff) the `net_fix` ask
    /// and its `wa_reply` row, 7 `Idem::finish`, 8 (carry) K `SHORT_CARRY_FWD` events, COMMIT.
    pub async fn pick(&self, req: &NetPickReq) -> Result<StoredResult, NetAskError> {
        let attempt_id = match self.idem.claim(&req.key, req.t0).await? {
            Claim::Done(stored) => return Ok(stored),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(internal("unknown claim state").into()),
        };
        let mut tx = self.db.tx().await?;
        tx.execute(LOCK_TIMEOUT_SQL, &[]).await?;
        if req.channel == PickChannel::Wa {
            fence(&mut tx, &req.key, attempt_id).await?;
        }
        let members = lock_members(&mut tx, req.net_id).await?;
        if req.kind == NetPickKind::PriceDiff
            && !self
                .rates
                .all_present(&mut tx, &members)
                .await
                .map_err(NetAskError::Port)?
        {
            return Err(NetAskError::RateIncomplete);
        }
        let net_id = Param::I64(req.net_id);
        let rows = tx
            .execute(
                PICK_NET_CAS_SQL,
                &[net_id.clone(), Param::Text(req.kind.to_status().into())],
            )
            .await?;
        if rows != 1 {
            return Err(NetAskError::Refused);
        }
        let p_rem = tx
            .fetch_i64(P_REM_SQL, std::slice::from_ref(&net_id))
            .await?
            .filter(|p| *p > 0)
            .ok_or_else(|| alert("net p_rem <= 0 at the pick"))?;

        let mut q_no = None;
        if req.kind == NetPickKind::PriceDiff {
            let issuer = [Param::I64(req.issuer_id.get())];
            tx.execute(ASK_SERIES_UPSERT_SQL, &issuer).await?;
            let next = tx
                .fetch_i64(ASK_SERIES_LOCK_SQL, &issuer)
                .await?
                .and_then(|n| u64::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| internal("ASK series has no next number"))?;
            tx.execute(ASK_SERIES_BUMP_SQL, &issuer).await?;
            q_no = Some(format_q_no(next));
        }

        answer_ask(
            &mut tx,
            PICK_ASK_ANSWER_CAS_SQL,
            &[
                Param::I64(req.ask_id.get()),
                Param::Text(format!("{{\"pick\":\"{}\"}}", req.kind.as_str()).into()),
                Param::Text(req.ctx.actor.clone().into()),
                Param::Text(req.net_id.to_string().into()),
            ],
        )
        .await?;

        if let Some(q_no) = q_no {
            let q_no = Param::Text(q_no.into());
            let jid = Param::Text(req.chat_jid.clone().into());
            let inserted = tx
                .execute(
                    NET_FIX_ASK_INSERT_SQL,
                    &[q_no.clone(), jid.clone(), net_id.clone()],
                )
                .await?;
            if inserted != 1 {
                return Err(alert("net_fix ask INSERT hit 0 rows at the pick").into());
            }
            tx.execute(
                NET_FIX_ASK_OUTBOX_SQL,
                &[jid, q_no, net_id, Param::I64(p_rem)],
            )
            .await?;
        }

        let body = format!(
            "{{\"pick\":\"{}\",\"net_id\":{},\"ask_id\":{}}}",
            req.kind.as_str(),
            req.net_id,
            req.ask_id.get()
        );
        if req.kind == NetPickKind::PriceDiff {
            let stored = self.finish(&mut tx, &req.key, attempt_id, body).await?;
            tx.commit().await?;
            return Ok(stored);
        }

        let net = read_net(&mut tx, req.net_id).await?;
        let inv_no = current_invoice_no(&mut tx, req.net_id).await?;
        let stored = self.finish(&mut tx, &req.key, attempt_id, body).await?;
        let keys = NetEventKeys {
            net_id: req.net_id,
            inv_no: inv_no.as_deref().unwrap_or(NO_INVOICE),
            petis: net.petis,
            net_e4: net.net_e4,
        };
        for m in &members {
            let event = net_short_carry_fwd_event(req.at, &req.ctx, *m, &keys, p_rem)?;
            self.ledger.append(&mut tx, event).await?;
        }
        tx.commit().await?;
        Ok(stored)
    }

    /// Stores the 200 result on the claim in this transaction.
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        body: String,
    ) -> Result<StoredResult, Error> {
        let mut stored = StoredResult::default();
        stored.http_status = Some(200);
        stored.result = Some(body);
        self.idem
            .finish(tx, key, attempt_id, stored.clone())
            .await?;
        Ok(stored)
    }

    /// Appends `events` in order, at `ledger_head`.
    async fn append_all(&self, tx: &mut Box<dyn Tx>, events: Vec<NewEvent>) -> Result<(), Error> {
        for event in events {
            self.ledger.append(tx, event).await?;
        }
        Ok(())
    }
}

/// The stored body of a fix reply: `{"fix":"<billed|stored|settled>","net_id":..,"ask_id":..}`.
fn fix_body(outcome: &str, req: &NetFixReq) -> String {
    format!(
        "{{\"fix\":\"{outcome}\",\"net_id\":{},\"ask_id\":{}}}",
        req.net_id,
        req.ask_id.get()
    )
}

/// A same-key replay: the stored first result, under the outcome its body names.
fn replay(stored: StoredResult) -> Result<NetFixOutcome, NetAskError> {
    let body = stored.result.as_deref().unwrap_or_default();
    if body.starts_with("{\"fix\":\"billed\"") {
        Ok(NetFixOutcome::Billed(stored))
    } else if body.starts_with("{\"fix\":\"stored\"") {
        Ok(NetFixOutcome::Stored(stored))
    } else if body.starts_with("{\"fix\":\"settled\"") {
        Ok(NetFixOutcome::Settled(stored))
    } else {
        Err(internal("stored fix result has no outcome").into())
    }
}

/// Step 0: the `msg_claim` fence; another attempt is `CLAIM_LEASE_LOST`.
async fn fence(tx: &mut Box<dyn Tx>, key: &str, attempt_id: i32) -> Result<(), NetAskError> {
    let held = tx
        .fetch_i64(MSG_CLAIM_FENCE_SQL, &[Param::Text(key.to_owned().into())])
        .await?;
    if held != Some(i64::from(attempt_id)) {
        return Err(Error::new(ErrorCode::ClaimLeaseLost, "claim attempt is not current").into());
    }
    Ok(())
}

/// Step 1: the plain member read, then ONE lock statement over them, then each locked version. A
/// net with no members (no such net) is 2030.
async fn lock_members(tx: &mut Box<dyn Tx>, net_id: i64) -> Result<Vec<NetMember>, NetAskError> {
    let mut ids = Vec::new();
    let mut after = 0;
    while let Some(trade) = tx
        .fetch_i64(MEMBER_NEXT_SQL, &[Param::I64(net_id), Param::I64(after)])
        .await?
    {
        ids.push(trade);
        after = trade;
    }
    if ids.is_empty() {
        return Err(NetAskError::Refused);
    }
    let list = format!(
        "{{{}}}",
        ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
    );
    let locked = tx
        .execute(TRADE_LOCK_SQL, &[Param::Text(list.into())])
        .await?;
    if usize::try_from(locked).ok() != Some(ids.len()) {
        return Err(internal("a member trade is missing").into());
    }
    let mut members = Vec::with_capacity(ids.len());
    for id in ids {
        let version = tx
            .fetch_i64(TRADE_VERSION_SQL, &[Param::I64(id)])
            .await?
            .and_then(|v| i32::try_from(v).ok())
            .map(Version::new)
            .ok_or_else(|| internal("member trade version is missing"))?;
        members.push(NetMember {
            trade_id: TradeId::new(id),
            version,
        });
    }
    Ok(members)
}

/// The immutable net columns and the unlocked link read.
async fn read_net(tx: &mut Box<dyn Tx>, net_id: i64) -> Result<NetRow, NetAskError> {
    let p = [Param::I64(net_id)];
    let net_e4 = must(tx, NET_E4_SQL, &p).await?;
    let petis = must(tx, NET_PETIS_SQL, &p).await?;
    let w_e4 = must(tx, NET_W_SQL, &p).await?;
    let link = tx.fetch_i64(NET_LINK_SQL, &p).await?;
    Ok(NetRow {
        id: net_id,
        net_e4,
        petis,
        w_e4,
        link,
    })
}

/// Carry (m6): the linked current invoice's `invoice_no`, read without a lock in 8-byte chunks;
/// `None` when the net has no link.
async fn current_invoice_no(
    tx: &mut Box<dyn Tx>,
    net_id: i64,
) -> Result<Option<String>, NetAskError> {
    let Some(invoice) = tx
        .fetch_i64(CURRENT_INVOICE_SQL, &[Param::I64(net_id)])
        .await?
    else {
        return Ok(None);
    };
    let len = must(tx, INVOICE_NO_LEN_SQL, &[Param::I64(invoice)]).await?;
    if !(1..=MAX_INVOICE_NO_BYTES).contains(&len) {
        return Err(internal("invoice_no length is out of range").into());
    }
    let mut bytes = Vec::new();
    let mut from = 1;
    while from <= len {
        let chunk = must(
            tx,
            INVOICE_NO_CHUNK_SQL,
            &[Param::I64(invoice), Param::I64(from)],
        )
        .await?;
        bytes.extend_from_slice(&chunk.to_be_bytes());
        from += 8;
    }
    bytes.truncate(usize::try_from(len).map_err(|_| internal("invoice_no length"))?);
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| internal("invoice_no is not UTF-8").into())
}

/// An ask CAS; anything but 1 row is 2030 (the caller drops the txn).
async fn answer_ask(
    tx: &mut Box<dyn Tx>,
    sql: &'static str,
    params: &[Param],
) -> Result<(), NetAskError> {
    if tx.execute(sql, params).await? != 1 {
        return Err(NetAskError::Refused);
    }
    Ok(())
}

/// The seam's outbox rows, at the `outbox` slot.
async fn write_outbox(
    tx: &mut Box<dyn Tx>,
    rows: Vec<(String, String)>,
) -> Result<(), NetAskError> {
    for (kind, payload) in rows {
        tx.execute(
            SEAM_OUTBOX_SQL,
            &[Param::Text(kind.into()), Param::Text(payload.into())],
        )
        .await?;
    }
    Ok(())
}

/// A value the row must have; no row is `INTERNAL`.
async fn must(tx: &mut Box<dyn Tx>, sql: &'static str, params: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, params)
        .await?
        .ok_or_else(|| internal("net row vanished"))
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// 500 + alert (m3): `INTERNAL` with an [`ALERT_PREFIX`] detail.
fn alert(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, format!("{ALERT_PREFIX}{detail}"))
}
