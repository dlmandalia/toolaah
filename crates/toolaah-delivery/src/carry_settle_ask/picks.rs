//! The FR-159 settle and FR-158 carry picks on an OPEN `carry_settle` ask, and the U2.57 note seam
//! (04-lld/10-delta-v053-txn.md §2; ADR-020 §6; NFR-17). Refusals are 2030 with zero writes.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, Ledger, Mono, NewEvent, Param, Side, Source, StoredResult,
    Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, Money, PartyId, Qty, TradeId, Version};

use crate::extra_short::closed_short_stamp::stamp_settle_closed_short;
use crate::extra_short_settlement::{short_carry_fwd_event, short_price_diff_event};

/// Step 0 (WA only): the `msg_claim` fence on `$1` (the claim key), with `attempt_id::bigint`
/// (`msg_claim.attempt_id` is `int` and `Tx::fetch_i64` decodes only `bigint`).
pub const MSG_CLAIM_FENCE_SQL: &str =
    "SELECT attempt_id::bigint FROM msg_claim WHERE key = $1 FOR UPDATE";

/// Step 1: locks trade `$1` and reads its version, for the event `version`, with `version::bigint`
/// (`trade.version` is `int` and `Tx::fetch_i64` decodes only `bigint`).
pub const TRADE_LOCK_SQL: &str = "SELECT version::bigint FROM trade WHERE id = $1 FOR UPDATE";

/// Step 2, plain read with no lock: ask `$1` is the OPEN `carry_settle` ask of trade `$2` (text).
pub const ASK_OPEN_READ_SQL: &str = "SELECT id FROM ask WHERE id = $1 AND kind = 'carry_settle' AND state = 'OPEN' AND payload->>'trade_id' = $2";

/// Step 2, plain read: the pending short of trade `$1` (0209 `trade_delivery_v`, clamped at 0).
pub const PENDING_READ_SQL: &str = "SELECT pending FROM trade_delivery_v WHERE trade_id = $1";

/// Step 6: the ask CAS, `$1` ask id, `$2` answer JSON, `$3` answered_by. 0 rows is 2030.
pub const ASK_ANSWER_CAS_SQL: &str = "UPDATE ask SET state = 'ANSWERED', answer = $2::jsonb, answered_by = $3, version = version + 1, updated_at = now() WHERE id = $1 AND state = 'OPEN'";

/// Step 8: one outbox row the note returned, `$1` kind, `$2` payload JSON.
pub const NOTE_OUTBOX_SQL: &str = "INSERT INTO outbox (kind, payload) VALUES ($1, $2::jsonb)";

/// A refused pick, or a port error passed through. None of them is a new `ErrorCode` variant.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum ShortPickError {
    /// 2030 `SHORT_PICK_REFUSED` (409): the ask is not OPEN, nothing is pending, the stamp hit 0
    /// rows or the ask CAS hit 0 rows. The transaction was dropped uncommitted.
    Refused,
    /// A port error, unchanged (e.g. `CLAIM_LEASE_LOST` from the step 0 fence).
    Port(Error),
}

impl ShortPickError {
    /// Error code of [`ShortPickError::Refused`] (04-lld/00-error-codes-2.md).
    pub const CODE: u16 = 2030;
    /// Error name of [`ShortPickError::Refused`].
    pub const NAME: &'static str = "SHORT_PICK_REFUSED";
    /// HTTP status of [`ShortPickError::Refused`].
    pub const HTTP_STATUS: u16 = 409;

    /// 2030 for a refusal, else the port error's code number.
    pub fn code(&self) -> u16 {
        match self {
            ShortPickError::Refused => Self::CODE,
            ShortPickError::Port(e) => e.code.num(),
        }
    }

    /// `SHORT_PICK_REFUSED` for a refusal, else the port error's name.
    pub fn name(&self) -> &'static str {
        match self {
            ShortPickError::Refused => Self::NAME,
            ShortPickError::Port(e) => e.code.as_str(),
        }
    }
}

impl From<Error> for ShortPickError {
    fn from(e: Error) -> ShortPickError {
        ShortPickError::Port(e)
    }
}

/// FR-127 rates of a settle, in paise per `rate_basis`; resolved by the caller before BEGIN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettleRates {
    /// Delivery-day (sq-off) rate; also the `SHORT_PRICE_DIFF` `rate_paise`.
    pub day_rate: Money,
    /// Booked rate.
    pub booked_rate: Money,
    /// The trade's rate basis (FR-77), 1e-4 units.
    pub rate_basis: Qty,
}

/// The client side and FR-127 data the caller passes through to the note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettleClient {
    /// The client's (trade's) side as booked.
    pub side: Side,
    /// FR-127 party.
    pub party: PartyId,
    /// FR-127 booking serial (sql/0003 `trade.serial`).
    pub booking_serial: i32,
}

/// One [`ShortSettleNote::issue`] call (txn.md §2 steps 4-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortSettleIssue {
    /// The settled trade.
    pub trade_id: TradeId,
    /// The step 3 stamp hit 1 row; always `true` here (a 0-row stamp is refused first).
    pub stamped: bool,
    /// The same `pending` the stamp wrote; it is the note qty.
    pub pending: Qty,
    /// The FR-127 rates.
    pub rates: SettleRates,
    /// Side and FR-127 data.
    pub client: SettleClient,
    /// FR-127 source.
    pub source: Source,
}

/// What the note did; `sign_rule` (e.g. `deliverer_pays`) goes into `SHORT_PRICE_DIFF`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortSettleNoteOutcome {
    /// The stamp hit 0 rows: no note.
    NotStamped,
    /// The amount rounds to Rs 0: no note, no series lock.
    ZeroDiff {
        /// The `short_settle_sign` rule used.
        sign_rule: &'static str,
    },
    /// A note was issued.
    Issued {
        /// The `short_settle_sign` rule used.
        sign_rule: &'static str,
        /// The note's events; the pick appends them after `SHORT_PRICE_DIFF`, at `ledger_head`.
        events: Vec<NewEvent>,
        /// The note's outbox rows `(kind, payload JSON)`; the pick inserts them at `outbox`.
        outbox: Vec<(String, String)>,
    },
}

/// The U2.57 FR-127 short-settle note, as wiring implements it with `toolaah_notes`.
///
/// Contract: runs in the caller's settle transaction, after the step 3 stamp and before the ask
/// CAS (txn.md §2 steps 4-5). It does the CN/DN `series` upsert and lock and the `note` +
/// `note_number` inserts (ADR-020 §1, §6). It never touches `ledger_head`, `ask` or `outbox`: it
/// returns its events and outbox rows so that the pick writes them at their F8 slots. It never
/// commits, opens a transaction or rolls back.
#[async_trait]
pub trait ShortSettleNote: Send + Sync {
    /// Issues the note for `req`, or reports why there is none.
    async fn issue(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &ShortSettleIssue,
    ) -> Result<ShortSettleNoteOutcome, Error>;
}

/// WA picks take the step 0 `msg_claim` fence; UI picks do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickChannel {
    Wa,
    Ui,
}

/// One pick on the OPEN `carry_settle` ask `ask_id` of `trade_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickReq {
    pub trade_id: TradeId,
    pub ask_id: AskId,
    /// Idempotency-Key (UI) or the WA message claim key; claimed before BEGIN.
    pub key: String,
    /// Source, actor and msg_id of the events; the actor is `answered_by`.
    pub ctx: WriteCtx,
    pub channel: PickChannel,
    /// Event time.
    pub at: UtcTime,
    /// Claim start on the core monotonic clock.
    pub t0: Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Settle,
    Carry,
}

impl Pick {
    const fn as_str(self) -> &'static str {
        match self {
            Pick::Settle => "settle",
            Pick::Carry => "carry",
        }
    }
}

/// The settle and carry picks over the M01 `Db`, M03 `Idem`, M02 `Ledger` and the note seam.
#[derive(Clone)]
pub struct CarrySettlePicks {
    db: Arc<dyn Db>,
    idem: Arc<dyn Idem>,
    ledger: Arc<dyn Ledger>,
    note: Arc<dyn ShortSettleNote>,
}

impl CarrySettlePicks {
    /// Picks over the given ports.
    pub fn new(
        db: Arc<dyn Db>,
        idem: Arc<dyn Idem>,
        ledger: Arc<dyn Ledger>,
        note: Arc<dyn ShortSettleNote>,
    ) -> CarrySettlePicks {
        CarrySettlePicks {
            db,
            idem,
            ledger,
            note,
        }
    }

    /// FR-159 settle, txn.md §2 in order: claim before BEGIN (`Done` is the stored 200), 0 fence
    /// (WA), 1 trade lock, 2 OPEN-ask and pending reads, 3 CR-034 stamp, 4-5 note, 6 ask CAS,
    /// 7 `Idem::finish`, 8 note outbox rows then `Ledger::append` of `SHORT_PRICE_DIFF` and the
    /// note's events, COMMIT. Any refusal or error drops the transaction uncommitted.
    pub async fn settle(
        &self,
        req: &PickReq,
        rates: &SettleRates,
        client: &SettleClient,
    ) -> Result<StoredResult, ShortPickError> {
        let attempt_id = match self.idem.claim(&req.key, req.t0).await? {
            Claim::Done(stored) => return Ok(stored),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(internal("unknown claim state").into()),
        };
        let mut tx = self.db.tx().await?;
        let (version, pending) = lock_and_check(&mut tx, req, attempt_id).await?;
        if !stamp_settle_closed_short(&mut tx, req.trade_id, pending).await? {
            return Err(ShortPickError::Refused);
        }
        let issue = ShortSettleIssue {
            trade_id: req.trade_id,
            stamped: true,
            pending,
            rates: *rates,
            client: *client,
            source: req.ctx.source,
        };
        let (sign_rule, note_events, note_outbox) = match self.note.issue(&mut tx, &issue).await? {
            ShortSettleNoteOutcome::NotStamped => {
                return Err(internal("note saw no stamp after a 1-row stamp").into());
            }
            ShortSettleNoteOutcome::ZeroDiff { sign_rule } => (sign_rule, Vec::new(), Vec::new()),
            ShortSettleNoteOutcome::Issued {
                sign_rule,
                events,
                outbox,
            } => (sign_rule, events, outbox),
        };
        answer_ask(&mut tx, req, Pick::Settle).await?;
        let stored = self.finish(&mut tx, req, attempt_id, Pick::Settle).await?;
        for (kind, payload) in note_outbox {
            tx.execute(
                NOTE_OUTBOX_SQL,
                &[Param::Text(kind.into()), Param::Text(payload.into())],
            )
            .await?;
        }
        let stamped_version = version
            .next()
            .map_err(|_| internal("trade version overflow"))?;
        let event = short_price_diff_event(
            req.at,
            &req.ctx,
            req.trade_id,
            stamped_version,
            rates.day_rate,
            pending,
            sign_rule,
        )?;
        self.ledger.append(&mut tx, event).await?;
        for event in note_events {
            self.ledger.append(&mut tx, event).await?;
        }
        tx.commit().await?;
        Ok(stored)
    }

    /// FR-158 carry: claim before BEGIN, 0 fence (WA), 1 trade lock, 2 the same refusals, ask CAS,
    /// `Idem::finish`, `Ledger::append` of `SHORT_CARRY_FWD`, COMMIT. No stamp, no note.
    pub async fn carry(&self, req: &PickReq) -> Result<StoredResult, ShortPickError> {
        let attempt_id = match self.idem.claim(&req.key, req.t0).await? {
            Claim::Done(stored) => return Ok(stored),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(internal("unknown claim state").into()),
        };
        let mut tx = self.db.tx().await?;
        let (version, pending) = lock_and_check(&mut tx, req, attempt_id).await?;
        answer_ask(&mut tx, req, Pick::Carry).await?;
        let stored = self.finish(&mut tx, req, attempt_id, Pick::Carry).await?;
        let event = short_carry_fwd_event(req.at, &req.ctx, req.trade_id, version, pending)?;
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;
        Ok(stored)
    }

    /// Step 7: stores the 200 result on the claim in this transaction.
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &PickReq,
        attempt_id: i32,
        pick: Pick,
    ) -> Result<StoredResult, Error> {
        let mut stored = StoredResult::default();
        stored.http_status = Some(200);
        stored.result = Some(format!(
            "{{\"pick\":\"{}\",\"trade_id\":{},\"ask_id\":{}}}",
            pick.as_str(),
            req.trade_id.get(),
            req.ask_id.get()
        ));
        self.idem
            .finish(tx, &req.key, attempt_id, stored.clone())
            .await?;
        Ok(stored)
    }
}

/// Steps 0-2: fence (WA), trade lock, then the unlocked OPEN-ask and pending reads. Returns the
/// locked trade version and the pending short; a non-OPEN ask or `pending <= 0` is 2030.
async fn lock_and_check(
    tx: &mut Box<dyn Tx>,
    req: &PickReq,
    attempt_id: i32,
) -> Result<(Version, Qty), ShortPickError> {
    if req.channel == PickChannel::Wa {
        let held = tx
            .fetch_i64(MSG_CLAIM_FENCE_SQL, &[Param::Text(req.key.clone().into())])
            .await?;
        if held != Some(i64::from(attempt_id)) {
            return Err(
                Error::new(ErrorCode::ClaimLeaseLost, "claim attempt is not current").into(),
            );
        }
    }
    let version = tx
        .fetch_i64(TRADE_LOCK_SQL, &[Param::I64(req.trade_id.get())])
        .await?
        .ok_or_else(|| Error::new(ErrorCode::NotFound, "trade not found"))?;
    let version = i32::try_from(version)
        .map(Version::new)
        .map_err(|_| internal("trade version out of range"))?;
    let open = tx
        .fetch_i64(
            ASK_OPEN_READ_SQL,
            &[
                Param::I64(req.ask_id.get()),
                Param::Text(req.trade_id.get().to_string().into()),
            ],
        )
        .await?;
    if open.is_none() {
        return Err(ShortPickError::Refused);
    }
    let pending = tx
        .fetch_i64(PENDING_READ_SQL, &[Param::I64(req.trade_id.get())])
        .await?
        .unwrap_or(0);
    if pending <= 0 {
        return Err(ShortPickError::Refused);
    }
    Ok((version, Qty::from_e4(pending)))
}

/// Step 6: the ask CAS; 0 rows is 2030 (the caller drops the transaction, undoing 3-5).
async fn answer_ask(tx: &mut Box<dyn Tx>, req: &PickReq, pick: Pick) -> Result<(), ShortPickError> {
    let rows = tx
        .execute(
            ASK_ANSWER_CAS_SQL,
            &[
                Param::I64(req.ask_id.get()),
                Param::Text(format!("{{\"pick\":\"{}\"}}", pick.as_str()).into()),
                Param::Text(req.ctx.actor.clone().into()),
            ],
        )
        .await?;
    if rows != 1 {
        return Err(ShortPickError::Refused);
    }
    Ok(())
}

fn internal(msg: &'static str) -> Error {
    Error::new(ErrorCode::Internal, msg)
}
