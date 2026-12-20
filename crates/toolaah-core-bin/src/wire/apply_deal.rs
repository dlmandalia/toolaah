//! CR-158 (D-638; ADR-049 rulings 4 and 5): [`PetiDeal`], the `ApplyDeal` behind the wired
//! `WaFlow` (`wire/wa_flow.rs`). It turns one parsed booking into one trade and writes the
//! trade, the 👍 `wa_react` outbox row, the `trade.create` event and the claim DONE in one
//! `Db::tx()` (04-lld/00-walkthrough §1 step 5). No `wire` fn; the U0.9 seed covers this file.
//!
//! CR-176 adds two kinds in the same one-txn shape: `top_up` (`N more`, FR-71; `Total N`, FR-70)
//! and `fix` (an MCX fix, FR-101). Their rules are `toolaah-trade`'s `TotalMore`, `FixCancel` and
//! `route_fix`, run over `TotalMoreStore` / `FixCancelStore` implementations on the claim's `Tx`
//! (`TxTrades`); the stores keep the ledger event, which is appended after the 👍.
//!
//! CR-178 adds the unit form of a booking: a `qty` in a named `unit` of a named `commodity` with
//! no peti count (the AI's `3000 GM` gram booking), booked in that commodity's base unit in the
//! same one-txn shape.
//!
//! CR-188: `apply` returns what it committed as an [`Applied`]. A `trade` booking (peti or unit
//! form) whose created trade is `FIXED_MCX` with `mcx_paise` set, `premium_paise` unset and
//! `trade_type` `INCOMPLETE` (FR-68) is `AwaitingPremium` with the trade's id and ref, its
//! counterparty's `party.display_name` and the quantity (`<peti> peti`, or the unit form's qty in
//! the trade's base unit as a plain decimal, e.g. `3 kg`); `InboundFlow` then opens the premium
//! ask. Every other booking, top-up, fix and "already booked" reply is `Done`. No error path is
//! added: a missing party row is `INTERNAL` and drops the txn.
//!
//! # Refusals
//! Before any statement, `apply` is `VALIDATION` when `kind` is not `trade`, `top_up` or `fix` (so
//! `cancel`) or `unsure_fields` is not empty. A `trade` is also `VALIDATION` when `side` is unset,
//! it has not exactly one quantity form, or `party_raw` is unset or normalizes to empty. The forms
//! are the peti form (`peti` > 0, `qty` unset) and the unit form (`peti` unset, `qty` > 0, `unit`
//! and `commodity` set and non-empty); both, neither, a 0 peti or a `qty` <= 0 is refused. A
//! `top_up` is `VALIDATION` when `peti` is unset or 0 or `total_mode` is not `more` or `total`,
//! and `AMBIGUOUS` with no `reply_to_msg_id`. A `fix` is `VALIDATION` with neither `mcx` nor
//! `fix_lines`, or a line with no peti. Inside the txn, an alias count other than 1 is
//! `VALIDATION`, a peti commodity count other than 1 or a `peti × package_qty` overflow is
//! `INTERNAL`; for the unit form, an active `commodity` count for the code other than 1, an
//! unknown unit, a `to_gram` <= 0 or an inexact or overflowing conversion is `VALIDATION`. Every
//! `Err` drops the txn uncommitted; `InboundFlow` then sends the code's group note and closes the
//! claim, or opens an ask for an `AMBIGUOUS` top-up or fix.
//!
//! # Mapping (v1)
//! - commodity: the one `active` row with `package_qty` set (silver);
//! - `qty`: `peti × package_qty` at 1e-4 of that commodity's `base_unit`;
//! - `qty_packages`: the peti count (stored in `trade.qty_packages`, CR-159);
//! - unit form (CR-178): the commodity is the one `active` row whose `code` is the Intent's
//!   `commodity`; `qty` is the Intent's `qty` converted exactly (`Qty::convert`) from its `unit`
//!   to that row's `base_unit` by their `unit.to_gram`; `qty_packages` is `None`;
//! - counterparty: the one `party_alias` row whose `alias_norm` is `normalize_alias(party_raw)`;
//! - `side` from the Intent, `trade_type` `NORMAL` (the creator's `resolve` sets INCOMPLETE);
//! - `pricing_type`: `OUTRIGHT` with `gst_incl_price`, else `FIXED_MCX` with `mcx`, else
//!   `UNFIXED_MCX_LATER`;
//! - `premium_paise`, `mcx_paise`, `gst_incl_price_paise` copied from the Intent; every other
//!   optional field, `promised_date` included, is `None`;
//! - the `WriteCtx` from `InboundFlow` is used as it is.
//!
//! # Top-up (CR-176)
//! The target is only the one non-void trade whose `src_msg_id` is the quoted
//! `reply_to_msg_id`, locked `FOR UPDATE`; none or more than one is `AMBIGUOUS`. There is no other
//! fallback and the party is never guessed.
//! - `more`: `TotalMore::more` inserts one trade of `peti` with the opener's terms through
//!   `create_in_tx`, with `qty_packages` the peti count and `src_msg_id` the `N more` message. Its
//!   event is `create_in_tx`'s `trade.create` (not `trade.more`).
//! - `total` above booked: `TotalMore::total` sets `qty` and `qty_packages` in one
//!   version-checked update; one `trade.total` event with the before and after rows.
//! - `total` equal to or below booked: no trade write, no event, no 👍; one `wa_reply`
//!   `Already <booked> peti booked. No change made.` (booked is `qty_packages`, else
//!   `qty / package_qty`) and the claim DONE in the same txn.
//!
//! # Fix (CR-176)
//! - Party: the quoted trade's (`src_msg_id`, one non-void row), else the one alias `party_raw`
//!   names (none or several is `VALIDATION`), else `AMBIGUOUS`.
//! - Candidates: that party's non-void `UNFIXED_MCX_LATER` / `OPEN_UNPRICED` trades with
//!   `qty_packages > 0` (no fix lines are stored, so all of it is open), locked `FOR UPDATE` in id
//!   order and read as one JSON array.
//! - `route_fix` with the peti sum of `fix_lines`, or `None` for a whole fix. Its `AMBIGUOUS`
//!   (premiums differ) is returned as it is and its `NOT_FOUND` (no candidate) becomes `AMBIGUOUS`;
//!   the candidate ids stay in `fields`. Nothing is written.
//! - The trade it picks gets `FixCancel::fix` (whole, `mcx`) or `FixCancel::fix_lines`: `mcx_paise`
//!   and `OPEN_PRICED` in one version-checked update, one `trade.fix` event. As in
//!   `PgFixCancelStore`, more than one line, or lines that do not price every open peti, is
//!   `VALIDATION` `lines`/`part_fix_unsupported`. A fix is never split across trades.
//!
//! # Statement order
//! 1. the claim row, `FOR UPDATE` on `key`, IN_PROGRESS and `attempt_id`; no row is
//!    `CLAIM_LEASE_LOST`;
//! 2. `trade`: the peti commodity: count, then `id`, `package_qty` and `base_unit` (unit form:
//!    the coded commodity: count, then `id` and `base_unit`, then the `to_gram` of the Intent's
//!    `unit` and of the `base_unit`); the alias: count, then `party_id`; then `create_in_tx`
//!    (CR-157), whose `Err`, `DUPLICATE_HELD`
//!    included, is returned as it is; then, only for a booking awaiting premium (CR-188), one plain
//!    `SELECT` (no lock) of the counterparty's `display_name`. `top_up`: the quoted trade (lock, id, version), then the
//!    rule's reads and its one write. `fix`: the party, the candidate locks, the version, then the
//!    rule's read and its one write;
//! 3. `Outbox::enqueue` of the 👍 reaction (the "already" reply instead for a `Total N` that adds
//!    nothing); then, for a `trade.create` (booking, `N more`) or `trade.total` event only, one
//!    `OutboxKind::Reallot` row `{"trade_id", "version"}` of the event's trade and version
//!    (CR-185; none for a fix or that reply);
//! 4. `Ledger::append` of the event (none for that reply);
//! 5. `Idem::finish` with `http_status` 200 and no result body;
//! 6. COMMIT; only once it returns `Ok`, and only after a `reallot` row, `notify_one` on the
//!    process-wide `workers::reallot::REALLOT_WAKE` (`with_wake` swaps it in tests), so the worker
//!    claims after the row is visible.
//!
//! So `msg_claim` is locked first, then `trade` rows, `outbox`, and `ledger_head` last
//! (`contracts/sql/lock_order.txt`); the final claim DONE re-touches the row locked in step 1. The
//! `trade.total` and `trade.fix` events carry the `to_jsonb(trade)` before and after rows, as the
//! `toolaah-trade` pg `Writer` does.
//!
//! # v1 limits
//! Only bookings with a known alias; a peti count is stored as `qty_packages` (CR-159), a unit-form
//! booking stores none. `cancel`, part fixes across fix-line rows, the FR-5 party ask, FR-7
//! party-less trades and `delivery_hint` are follow-ups.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use tokio::sync::Notify;
use toolaah_clock::Clock;
use toolaah_party::numbers_alias::normalize_alias;
use toolaah_ports::{
    Db, Error, ErrorCode, FixLine, Idem, Intent, IstDate, Ledger, NewEvent, Outbox, OutboxKind,
    Param, PricingType, ReallotState, Side, StoredResult, Trade, TradeCreate, Tx, UnitQty,
    WriteCtx,
};
use toolaah_trade::create::create_in_tx;
use toolaah_trade::fix_cancel::{
    CancelPlan, FixCancel, FixCancelStore, FixCancelView, FixCandidate, FixLineRec, WriteOutcome,
    route_fix,
};
use toolaah_trade::total_more::{SetQty, StoreFuture, StoredTrade, TotalMore, TotalMoreStore};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, UnitFactor, Version};
use toolaah_wa_flow::inbound_flow::{Applied, ApplyDeal, ApplyFuture, AwaitingPremium, Reaction};

use crate::workers::reallot::REALLOT_WAKE;

/// Locks the claim row of the current attempt (04-lld/00-claim-state §3).
const CLAIM_LOCK_SQL: &str = "SELECT attempt_id::bigint FROM msg_claim \
     WHERE key = $1 AND state = 'IN_PROGRESS' AND attempt_id = $2 FOR UPDATE";

const PETI_COUNT_SQL: &str =
    "SELECT count(*) FROM commodity WHERE active AND package_qty IS NOT NULL";
const PETI_ID_SQL: &str = "SELECT id FROM commodity WHERE active AND package_qty IS NOT NULL";
const PETI_QTY_SQL: &str =
    "SELECT package_qty FROM commodity WHERE active AND package_qty IS NOT NULL";
const PETI_UNIT_SQL: &str =
    "SELECT base_unit FROM commodity WHERE active AND package_qty IS NOT NULL";

/// The unit form's commodity: the `active` rows whose `code` is `$1` (CR-178).
const UNIT_COMMODITY_COUNT_SQL: &str = "SELECT count(*) FROM commodity WHERE active AND code = $1";
const UNIT_COMMODITY_ID_SQL: &str = "SELECT id FROM commodity WHERE active AND code = $1";
const UNIT_COMMODITY_UNIT_SQL: &str = "SELECT base_unit FROM commodity WHERE active AND code = $1";
/// `unit.to_gram` (1e-4 g) of unit `$1` (CR-178).
const UNIT_FACTOR_SQL: &str = "SELECT to_gram FROM unit WHERE unit_code = $1";

const ALIAS_COUNT_SQL: &str = "SELECT count(*) FROM party_alias WHERE alias_norm = $1";
const ALIAS_PARTY_SQL: &str = "SELECT party_id FROM party_alias WHERE alias_norm = $1";
/// The `display_name` of party `$1`, no lock (CR-188).
const PARTY_NAME_SQL: &str = "SELECT display_name FROM party WHERE id = $1";

/// Locks the non-void trades a quote names (`src_msg_id`) and counts them (CR-176).
const QUOTED_LOCK_SQL: &str = "SELECT count(*) FROM (SELECT id FROM trade \
     WHERE src_msg_id = $1 AND NOT void ORDER BY id FOR UPDATE) q";
/// Counts the non-void trades a quote names, no lock (CR-176).
const QUOTED_COUNT_SQL: &str = "SELECT count(*) FROM trade WHERE src_msg_id = $1 AND NOT void";
const QUOTED_ID_SQL: &str = "SELECT id FROM trade WHERE src_msg_id = $1 AND NOT void";
const QUOTED_PARTY_SQL: &str =
    "SELECT counterparty_id FROM trade WHERE src_msg_id = $1 AND NOT void";
const VERSION_SQL: &str = "SELECT version::bigint FROM trade WHERE id = $1";
/// The booked peti of a trade: `qty_packages`, else `qty / package_qty`.
const BOOKED_SQL: &str = "SELECT coalesce(t.qty_packages, t.qty / c.package_qty)::bigint \
     FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1";
/// One trade as JSON text: the port `Trade` columns, `void`, `price_state`, `qty_packages` and
/// the commodity's `base_unit` and `package_qty` (the `Tx` port reads one column).
const TRADE_READ_SQL: &str = "SELECT jsonb_build_object('id', t.id, 'ref', t.ref, \
     'version', t.version, 'side', t.side, 'pricing_type', t.pricing_type, \
     'trade_type', t.trade_type, 'counterparty_id', t.counterparty_id, \
     'commodity_id', t.commodity_id, 'qty', t.qty, 'base_unit', c.base_unit, \
     'premium_paise', t.premium_paise, 'mcx_paise', t.mcx_paise, \
     'gst_incl_price_paise', t.gst_incl_price_paise, \
     'duty_inr_per_unit_paise', t.duty_inr_per_unit_paise, \
     'spot_usd_oz_e4', t.spot_usd_oz_e4, 'spot_prem_usd_oz_e4', t.spot_prem_usd_oz_e4, \
     'fx_usd_inr_e4', t.fx_usd_inr_e4, \
     'pd_year', extract(year from t.promised_date)::int, \
     'pd_month', extract(month from t.promised_date)::int, \
     'pd_day', extract(day from t.promised_date)::int, \
     'void', t.void, 'qty_packages', t.qty_packages, 'price_state', t.price_state, \
     'package_qty', c.package_qty)::text \
     FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1";
/// The event before / after image, as the `toolaah-trade` pg `Writer` stores it.
const ROW_JSON_SQL: &str = "SELECT to_jsonb(t)::text FROM trade t WHERE t.id = $1";
/// `TotalMore::total`'s one write; 0 rows is stale.
const SET_QTY_SQL: &str = "UPDATE trade SET qty = $2, qty_packages = $3, version = version + 1, \
     updated_at = now() WHERE id = $1 AND version = $4";
/// A whole fix's one write, as the pg `FIX_SQL`; 0 rows is stale.
const FIX_SQL: &str = "UPDATE trade SET mcx_paise = $2, price_state = 'OPEN_PRICED', \
     version = version + 1, updated_at = now() WHERE id = $1 AND version = $3";
/// The FR-101 candidates of party `$1`, locked in id order, as one JSON array.
const CANDIDATES_SQL: &str = "SELECT coalesce(jsonb_agg(jsonb_build_object('id', c.id, \
     'year', extract(year from c.trade_day)::int, 'month', extract(month from c.trade_day)::int, \
     'day', extract(day from c.trade_day)::int, 'serial', c.serial, \
     'premium', c.premium_paise, 'peti', c.qty_packages) ORDER BY c.id), '[]'::jsonb)::text \
     FROM (SELECT id, trade_day, serial, premium_paise, qty_packages FROM trade \
     WHERE counterparty_id = $1 AND NOT void AND pricing_type = 'UNFIXED_MCX_LATER' \
     AND price_state = 'OPEN_UNPRICED' AND qty_packages > 0 ORDER BY id FOR UPDATE) c";

/// `trade_type` of every booking; the creator's `resolve` may make it INCOMPLETE.
const TRADE_TYPE: &str = "NORMAL";
/// The `trade_type` `resolve` gives a booking with missing rates.
const INCOMPLETE: &str = "INCOMPLETE";

/// The Intent kinds `apply` writes.
const TRADE: &str = "trade";
const TOP_UP: &str = "top_up";
const FIX: &str = "fix";

/// The `ApplyDeal` for v1 bookings (peti or unit form), top-ups and fixes; built from ports
/// only, no I/O.
pub struct PetiDeal {
    db: Arc<dyn Db>,
    idem: Arc<dyn Idem>,
    outbox: Arc<dyn Outbox>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    wake: Arc<Notify>,
}

impl PetiDeal {
    /// A deal writer on these ports; `idem` must be the one `InboundFlow` claims with. A
    /// committed write with a `reallot` row wakes the process-wide `REALLOT_WAKE`.
    pub fn new(
        db: Arc<dyn Db>,
        idem: Arc<dyn Idem>,
        outbox: Arc<dyn Outbox>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> PetiDeal {
        PetiDeal {
            db,
            idem,
            outbox,
            ledger,
            clock,
            wake: Arc::clone(&REALLOT_WAKE),
        }
    }

    /// This deal waking `wake` instead of `REALLOT_WAKE`; a test seam (CR-185).
    pub fn with_wake(mut self, wake: Arc<Notify>) -> PetiDeal {
        self.wake = wake;
        self
    }

    /// The one write txn of the module doc for the Intent's kind; any `Err` drops it uncommitted.
    async fn write(
        &self,
        intent: Intent,
        ctx: WriteCtx,
        key: &str,
        attempt_id: i32,
        react: Reaction,
    ) -> Result<Applied, Error> {
        match intent.kind.as_deref() {
            Some(TOP_UP) => self.top_up(&intent, ctx, key, attempt_id, react).await?,
            Some(FIX) => self.fix(&intent, ctx, key, attempt_id, react).await?,
            _ => return self.booking(&intent, ctx, key, attempt_id, react).await,
        }
        Ok(Applied::Done)
    }

    /// A `trade` booking: one new trade; `AwaitingPremium` when it is saved awaiting premium.
    async fn booking(
        &self,
        intent: &Intent,
        ctx: WriteCtx,
        key: &str,
        attempt_id: i32,
        react: Reaction,
    ) -> Result<Applied, Error> {
        let booking = Booking::from_intent(intent)?;
        let mut tx = self.claim(key, attempt_id).await?;

        let (commodity, qty) = match &booking.amount {
            Amount::Peti(peti) => peti_commodity(&mut tx, *peti).await?,
            Amount::Unit {
                qty,
                unit,
                commodity,
            } => unit_commodity(&mut tx, *qty, unit, commodity).await?,
        };

        let party = alias_party(&mut tx, &booking.alias).await?;

        let body = booking.trade(PartyId::new(party), CommodityId::new(commodity), qty);
        let created = create_in_tx(
            &mut *tx,
            &ctx,
            body,
            self.idem.as_ref(),
            self.clock.as_ref(),
        )
        .await?;
        let outcome = if awaits_premium(&created.trade) {
            let trade = &created.trade;
            Applied::AwaitingPremium(AwaitingPremium {
                trade_id: trade.id,
                trade_ref: trade.r#ref.clone(),
                party: party_name(&mut tx, trade.counterparty_id).await?,
                quantity: booking.amount.label(&trade.qty),
            })
        } else {
            Applied::Done
        };
        self.applied(tx, key, attempt_id, &react, created.event)
            .await?;
        Ok(outcome)
    }

    /// A `top_up` on the quoted trade (module doc).
    async fn top_up(
        &self,
        intent: &Intent,
        ctx: WriteCtx,
        key: &str,
        attempt_id: i32,
        react: Reaction,
    ) -> Result<(), Error> {
        let top = TopUp::from_intent(intent)?;
        let mut tx = self.claim(key, attempt_id).await?;
        let quote = [Param::Text(top.quote.clone().into())];
        if tx.fetch_i64(QUOTED_LOCK_SQL, &quote).await? != Some(1) {
            return Err(ambiguous("the quote names no single live trade"));
        }
        let id = TradeId::new(
            tx.fetch_i64(QUOTED_ID_SQL, &quote)
                .await?
                .ok_or_else(|| internal("quoted trade not found"))?,
        );
        let version = trade_version(&mut tx, id).await?;

        let store = TxTrades::new(tx, &ctx, self.idem.as_ref(), self.clock.as_ref(), top.peti);
        let ruled = {
            let rules = TotalMore::new(&store);
            if top.more {
                rules.more(&ctx, id, top.peti).await.map(|_| ())
            } else {
                rules.total(&ctx, id, version, top.peti).await.map(|_| ())
            }
        };
        let (mut tx, event) = store.into_parts();
        let event = match ruled {
            Ok(()) => event,
            Err(e) if e.fields.iter().any(|f| f.rule == "not_below_booked") => None,
            Err(e) => return Err(e),
        };
        match event {
            Some(event) => self.applied(tx, key, attempt_id, &react, event).await,
            None => {
                let booked = tx
                    .fetch_i64(BOOKED_SQL, &[Param::I64(id.get())])
                    .await?
                    .ok_or_else(|| internal("quoted trade not found"))?;
                let text = format!("Already {booked} peti booked. No change made.");
                let reply = json!({
                    "chat_jid": react.chat_jid,
                    "reply_to": react.msg_id,
                    "text": text,
                });
                self.outbox
                    .enqueue(&mut tx, OutboxKind::WaReply, reply.to_string())
                    .await?;
                self.done(tx, key, attempt_id).await
            }
        }
    }

    /// An MCX `fix` routed to one trade of the party (module doc).
    async fn fix(
        &self,
        intent: &Intent,
        ctx: WriteCtx,
        key: &str,
        attempt_id: i32,
        react: Reaction,
    ) -> Result<(), Error> {
        let fix = Fix::from_intent(intent)?;
        let mut tx = self.claim(key, attempt_id).await?;
        let party = fix_party(&mut tx, intent).await?;
        let listed = tx
            .fetch_text(CANDIDATES_SQL, &[Param::I64(party)])
            .await?
            .ok_or_else(|| internal("fix candidates not read"))?;
        let candidates = parse_candidates(&listed)?;
        let id = route_fix(&candidates, fix.peti).map_err(|mut e| {
            if e.code == ErrorCode::NotFound {
                e.code = ErrorCode::Ambiguous;
            }
            e
        })?;
        let version = trade_version(&mut tx, id).await?;

        let store = TxTrades::new(tx, &ctx, self.idem.as_ref(), self.clock.as_ref(), 0);
        let ruled = {
            let rules = FixCancel::new(&store);
            match (&fix.lines, intent.mcx) {
                (Some(lines), _) => rules.fix_lines(&ctx, id, version, lines).await,
                (None, Some(mcx)) => rules.fix(&ctx, id, version, mcx).await,
                (None, None) => Err(validation("fix has no price")),
            }
        };
        let (tx, event) = store.into_parts();
        ruled?;
        let event = event.ok_or_else(|| internal("fix wrote no event"))?;
        self.applied(tx, key, attempt_id, &react, event).await
    }

    /// A txn with the claim row of this attempt locked (step 1).
    async fn claim(&self, key: &str, attempt_id: i32) -> Result<Box<dyn Tx>, Error> {
        let mut tx = self.db.tx().await?;
        tx.fetch_i64(
            CLAIM_LOCK_SQL,
            &[
                Param::Text(key.to_owned().into()),
                Param::I64(i64::from(attempt_id)),
            ],
        )
        .await?
        .ok_or_else(|| Error::new(ErrorCode::ClaimLeaseLost, "claim attempt is not current"))?;
        Ok(tx)
    }

    /// Steps 3 to 6 of a write: the 👍, the `reallot` row of a `trade.create` / `trade.total`,
    /// the event, the claim DONE and COMMIT, then that row's wake.
    async fn applied(
        &self,
        mut tx: Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        react: &Reaction,
        event: NewEvent,
    ) -> Result<(), Error> {
        self.outbox
            .enqueue(&mut tx, react.kind, react.payload())
            .await?;
        let reallot = matches!(event.action.as_str(), "trade.create" | "trade.total");
        if reallot {
            let trade_id: i64 = event
                .object_id
                .parse()
                .map_err(|_| internal("event object id is not a trade id"))?;
            let payload = json!({"trade_id": trade_id, "version": event.version.get()});
            self.outbox
                .enqueue(&mut tx, OutboxKind::Reallot, payload.to_string())
                .await?;
        }
        self.ledger.append(&mut tx, event).await?;
        self.done(tx, key, attempt_id).await?;
        if reallot {
            self.wake.notify_one();
        }
        Ok(())
    }

    /// The claim DONE with 200 and no result body, then COMMIT.
    async fn done(&self, mut tx: Box<dyn Tx>, key: &str, attempt_id: i32) -> Result<(), Error> {
        let mut done = StoredResult::default();
        done.http_status = Some(200);
        self.idem.finish(&mut tx, key, attempt_id, done).await?;
        tx.commit().await
    }
}

impl ApplyDeal for PetiDeal {
    fn apply<'a>(
        &'a self,
        intent: Intent,
        ctx: WriteCtx,
        key: &'a str,
        attempt_id: i32,
        react: Reaction,
    ) -> ApplyFuture<'a> {
        Box::pin(self.write(intent, ctx, key, attempt_id, react))
    }
}

/// The one active peti commodity and `peti × package_qty` of its `base_unit`; `INTERNAL` when
/// there is not exactly one or the product overflows.
async fn peti_commodity(tx: &mut Box<dyn Tx>, peti: u32) -> Result<(i64, UnitQty), Error> {
    if tx.fetch_i64(PETI_COUNT_SQL, &[]).await? != Some(1) {
        return Err(internal("not exactly one active peti commodity"));
    }
    let commodity = tx
        .fetch_i64(PETI_ID_SQL, &[])
        .await?
        .ok_or_else(|| internal("peti commodity not found"))?;
    let package_qty = tx
        .fetch_i64(PETI_QTY_SQL, &[])
        .await?
        .ok_or_else(|| internal("peti commodity not found"))?;
    let base_unit = tx
        .fetch_text(PETI_UNIT_SQL, &[])
        .await?
        .ok_or_else(|| internal("peti commodity not found"))?;
    Ok((
        commodity,
        UnitQty::new(peti_qty(peti, package_qty)?, base_unit),
    ))
}

/// The one active commodity coded `code` and `qty` of `unit` in its `base_unit` (CR-178); any
/// other count, an unknown unit or an inexact conversion is `VALIDATION`.
async fn unit_commodity(
    tx: &mut Box<dyn Tx>,
    qty: Qty,
    unit: &str,
    code: &str,
) -> Result<(i64, UnitQty), Error> {
    let code = [Param::Text(code.to_owned().into())];
    if tx.fetch_i64(UNIT_COMMODITY_COUNT_SQL, &code).await? != Some(1) {
        return Err(validation("commodity is not exactly one active row"));
    }
    let commodity = tx
        .fetch_i64(UNIT_COMMODITY_ID_SQL, &code)
        .await?
        .ok_or_else(|| validation("commodity not found"))?;
    let base_unit = tx
        .fetch_text(UNIT_COMMODITY_UNIT_SQL, &code)
        .await?
        .ok_or_else(|| validation("commodity not found"))?;
    let from = unit_factor(tx, unit).await?;
    let to = unit_factor(tx, &base_unit).await?;
    Ok((commodity, UnitQty::new(unit_qty(qty, from, to)?, base_unit)))
}

/// `unit.to_gram` of `unit`; a missing unit or a factor <= 0 is `VALIDATION`.
async fn unit_factor(tx: &mut Box<dyn Tx>, unit: &str) -> Result<UnitFactor, Error> {
    let to_gram = tx
        .fetch_i64(UNIT_FACTOR_SQL, &[Param::Text(unit.to_owned().into())])
        .await?
        .ok_or_else(|| validation("unit is not known"))?;
    UnitFactor::new(to_gram).map_err(|_| validation("unit factor is not positive"))
}

/// The party of the one `party_alias` row named `alias`; any other count is `VALIDATION`.
async fn alias_party(tx: &mut Box<dyn Tx>, alias: &str) -> Result<i64, Error> {
    let alias = [Param::Text(alias.to_owned().into())];
    if tx.fetch_i64(ALIAS_COUNT_SQL, &alias).await? != Some(1) {
        return Err(validation("party is not exactly one alias"));
    }
    tx.fetch_i64(ALIAS_PARTY_SQL, &alias)
        .await?
        .ok_or_else(|| validation("party alias not found"))
}

/// The `display_name` of `party`, read with no lock; no row is `INTERNAL` (CR-188).
async fn party_name(tx: &mut Box<dyn Tx>, party: PartyId) -> Result<String, Error> {
    tx.fetch_text(PARTY_NAME_SQL, &[Param::I64(party.get())])
        .await?
        .ok_or_else(|| internal("counterparty not found"))
}

/// True for a trade saved INCOMPLETE with MCX and no premium (FR-68; CR-188).
fn awaits_premium(trade: &Trade) -> bool {
    trade.pricing_type == PricingType::FixedMcx
        && trade.mcx_paise.is_some()
        && trade.premium_paise.is_none()
        && trade.trade_type == INCOMPLETE
}

/// The fix's party: the quoted trade's, else the alias `party_raw` names, else `AMBIGUOUS`.
async fn fix_party(tx: &mut Box<dyn Tx>, intent: &Intent) -> Result<i64, Error> {
    if let Some(quote) = &intent.reply_to_msg_id {
        let quote = [Param::Text(quote.clone().into())];
        if tx.fetch_i64(QUOTED_COUNT_SQL, &quote).await? == Some(1) {
            return tx
                .fetch_i64(QUOTED_PARTY_SQL, &quote)
                .await?
                .ok_or_else(|| internal("quoted trade not found"));
        }
    }
    match intent
        .party_raw
        .as_deref()
        .map(normalize_alias)
        .filter(|a| !a.is_empty())
    {
        Some(alias) => alias_party(tx, &alias).await,
        None => Err(ambiguous("the fix names no party")),
    }
}

/// The trade's current `version` (its row is locked).
async fn trade_version(tx: &mut Box<dyn Tx>, id: TradeId) -> Result<Version, Error> {
    let v = tx
        .fetch_i64(VERSION_SQL, &[Param::I64(id.get())])
        .await?
        .ok_or_else(|| internal("trade not found"))?;
    i32::try_from(v)
        .map(Version::new)
        .map_err(|_| internal("trade version out of range"))
}

/// A booking's quantity: a peti count, or a qty in a named unit of a named commodity (CR-178).
#[derive(Debug)]
enum Amount {
    Peti(u32),
    Unit {
        /// At 1e-4 of `unit`, > 0.
        qty: Qty,
        unit: String,
        /// The `commodity.code`.
        commodity: String,
    },
}

impl Amount {
    /// The quantity as the premium question names it (CR-188): `<peti> peti`, or `qty` (the
    /// trade's, in its base unit) as a plain decimal and its unit.
    fn label(&self, qty: &UnitQty) -> String {
        match self {
            Amount::Peti(peti) => format!("{peti} peti"),
            Amount::Unit { .. } => format!("{} {}", plain_qty(qty.value), qty.unit_code),
        }
    }
}

/// `qty` as a plain decimal with no trailing zeros, e.g. `3` or `1.5` (CR-188).
fn plain_qty(qty: Qty) -> String {
    let sign = if qty.e4() < 0 { "-" } else { "" };
    let abs = qty.e4().unsigned_abs();
    let (whole, frac) = (abs / 10_000, abs % 10_000);
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        let frac = format!("{frac:04}");
        format!("{sign}{whole}.{}", frac.trim_end_matches('0'))
    }
}

/// The Intent fields a v1 booking needs, checked with no statement.
#[derive(Debug)]
struct Booking {
    side: Side,
    amount: Amount,
    /// `normalize_alias(party_raw)`, never empty.
    alias: String,
    pricing_type: PricingType,
    premium: Option<Money>,
    mcx: Option<Money>,
    gst_incl_price: Option<Money>,
}

impl Booking {
    /// `VALIDATION` for each refusal of the module doc.
    fn from_intent(intent: &Intent) -> Result<Booking, Error> {
        if intent.kind.as_deref() != Some(TRADE) {
            return Err(validation("only a trade, top-up or fix is applied"));
        }
        let side = intent
            .side
            .ok_or_else(|| validation("booking has no side"))?;
        if !intent.unsure_fields.is_empty() {
            return Err(validation("booking has unsure fields"));
        }
        let amount = match (
            intent.peti,
            intent.qty,
            intent.unit.as_deref(),
            intent.commodity.as_deref(),
        ) {
            (Some(peti), None, _, _) if peti > 0 => Amount::Peti(peti),
            (None, Some(qty), Some(unit), Some(commodity))
                if qty.e4() > 0 && !unit.is_empty() && !commodity.is_empty() =>
            {
                Amount::Unit {
                    qty,
                    unit: unit.to_owned(),
                    commodity: commodity.to_owned(),
                }
            }
            _ => return Err(validation("booking has no single peti or unit quantity")),
        };
        let alias = intent
            .party_raw
            .as_deref()
            .map(normalize_alias)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| validation("booking has no party"))?;
        Ok(Booking {
            side,
            amount,
            alias,
            pricing_type: pricing_type(intent),
            premium: intent.premium,
            mcx: intent.mcx,
            gst_incl_price: intent.gst_incl_price,
        })
    }

    /// The `TradeCreate` of the module doc's mapping.
    fn trade(&self, party: PartyId, commodity: CommodityId, qty: UnitQty) -> TradeCreate {
        let mut body = TradeCreate::new(
            self.side,
            self.pricing_type,
            TRADE_TYPE,
            party,
            commodity,
            qty,
        );
        body.qty_packages = match self.amount {
            Amount::Peti(peti) => Some(peti),
            Amount::Unit { .. } => None,
        };
        body.premium_paise = self.premium;
        body.mcx_paise = self.mcx;
        body.gst_incl_price_paise = self.gst_incl_price;
        body
    }
}

/// The Intent fields a top-up needs, checked with no statement (CR-176).
#[derive(Debug)]
struct TopUp {
    /// `N more` (true) or `Total N` (false).
    more: bool,
    peti: u32,
    /// The quoted message id.
    quote: String,
}

impl TopUp {
    /// `VALIDATION` or `AMBIGUOUS` for each refusal of the module doc.
    fn from_intent(intent: &Intent) -> Result<TopUp, Error> {
        if !intent.unsure_fields.is_empty() {
            return Err(validation("top-up has unsure fields"));
        }
        let peti = intent
            .peti
            .filter(|n| *n > 0)
            .ok_or_else(|| validation("top-up has no peti count"))?;
        let more = match intent.total_mode.as_deref() {
            Some("more") => true,
            Some("total") => false,
            _ => return Err(validation("top-up is neither more nor total")),
        };
        let quote = intent
            .reply_to_msg_id
            .clone()
            .ok_or_else(|| ambiguous("top-up quotes no booking"))?;
        Ok(TopUp { more, peti, quote })
    }
}

/// The Intent fields an MCX fix needs, checked with no statement (CR-176).
#[derive(Debug)]
struct Fix {
    /// The part-fix lines, if any; else a whole fix at `intent.mcx`.
    lines: Option<Vec<FixLine>>,
    /// The lines' peti sum for `route_fix`; `None` for a whole fix.
    peti: Option<u32>,
}

impl Fix {
    /// `VALIDATION` for each refusal of the module doc.
    fn from_intent(intent: &Intent) -> Result<Fix, Error> {
        if !intent.unsure_fields.is_empty() {
            return Err(validation("fix has unsure fields"));
        }
        match (&intent.fix_lines, intent.mcx) {
            (Some(lines), _) => {
                let peti = lines
                    .iter()
                    .try_fold(0u32, |sum, l| l.peti.and_then(|p| sum.checked_add(p)))
                    .ok_or_else(|| validation("fix line has no peti"))?;
                Ok(Fix {
                    lines: Some(lines.clone()),
                    peti: Some(peti),
                })
            }
            (None, Some(_)) => Ok(Fix {
                lines: None,
                peti: None,
            }),
            (None, None) => Err(validation("fix has no price")),
        }
    }
}

/// The FR-101 candidates from [`CANDIDATES_SQL`]'s JSON array.
fn parse_candidates(text: &str) -> Result<Vec<FixCandidate>, Error> {
    let bad = || internal("fix candidates are not readable");
    let rows: Vec<Value> = serde_json::from_str(text).map_err(|_| bad())?;
    rows.iter()
        .map(|r| {
            let int = |k: &str| r.get(k).and_then(Value::as_i64).ok_or_else(bad);
            Ok(FixCandidate {
                id: TradeId::new(int("id")?),
                trade_day: IstDate {
                    year: i32::try_from(int("year")?).map_err(|_| bad())?,
                    month: u8::try_from(int("month")?).map_err(|_| bad())?,
                    day: u8::try_from(int("day")?).map_err(|_| bad())?,
                },
                serial: i32::try_from(int("serial")?).map_err(|_| bad())?,
                premium_paise: r
                    .get("premium")
                    .and_then(Value::as_i64)
                    .map(Money::from_paise),
                open_peti: u32::try_from(int("peti")?).map_err(|_| bad())?,
            })
        })
        .collect()
}

/// A trade read by [`TRADE_READ_SQL`] with the columns the stores need.
struct ReadTrade {
    trade: Trade,
    void: bool,
    priced: bool,
    qty_packages: Option<u32>,
    package_qty: Option<Qty>,
}

/// [`TRADE_READ_SQL`] on `tx`; `None` when the id is unknown.
async fn read_trade(tx: &mut Box<dyn Tx>, id: TradeId) -> Result<Option<ReadTrade>, Error> {
    match tx
        .fetch_text(TRADE_READ_SQL, &[Param::I64(id.get())])
        .await?
    {
        Some(text) => trade_from_json(&text).map(Some),
        None => Ok(None),
    }
}

/// Maps the [`TRADE_READ_SQL`] JSON; a value that does not fit is `INTERNAL`.
fn trade_from_json(text: &str) -> Result<ReadTrade, Error> {
    let bad = || internal("trade row is not readable");
    let r: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let opt = |k: &str| r.get(k).and_then(Value::as_i64);
    let int = |k: &str| opt(k).ok_or_else(bad);
    let txt = |k: &str| r.get(k).and_then(Value::as_str).ok_or_else(bad);
    let money = |k: &str| opt(k).map(Money::from_paise);
    let side = match txt("side")? {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        _ => return Err(bad()),
    };
    let pricing = match txt("pricing_type")? {
        "FIXED_MCX" => PricingType::FixedMcx,
        "UNFIXED_MCX_LATER" => PricingType::UnfixedMcxLater,
        "OUTRIGHT" => PricingType::Outright,
        "SPOT_USD" => PricingType::SpotUsd,
        _ => return Err(bad()),
    };
    let mut body = TradeCreate::new(
        side,
        pricing,
        txt("trade_type")?,
        PartyId::new(int("counterparty_id")?),
        CommodityId::new(int("commodity_id")?),
        UnitQty::new(Qty::from_e4(int("qty")?), txt("base_unit")?),
    );
    body.premium_paise = money("premium_paise");
    body.mcx_paise = money("mcx_paise");
    body.gst_incl_price_paise = money("gst_incl_price_paise");
    body.duty_inr_per_unit_paise = money("duty_inr_per_unit_paise");
    body.spot_usd_oz_e4 = opt("spot_usd_oz_e4");
    body.spot_prem_usd_oz_e4 = opt("spot_prem_usd_oz_e4");
    body.fx_usd_inr_e4 = opt("fx_usd_inr_e4");
    body.promised_date = match (opt("pd_year"), opt("pd_month"), opt("pd_day")) {
        (Some(year), Some(month), Some(day)) => Some(IstDate {
            year: i32::try_from(year).map_err(|_| bad())?,
            month: u8::try_from(month).map_err(|_| bad())?,
            day: u8::try_from(day).map_err(|_| bad())?,
        }),
        _ => None,
    };
    let qty_packages = opt("qty_packages")
        .map(|p| u32::try_from(p).map_err(|_| bad()))
        .transpose()?;
    body.qty_packages = qty_packages;
    let version = i32::try_from(int("version")?).map_err(|_| bad())?;
    Ok(ReadTrade {
        trade: Trade::new(
            TradeId::new(int("id")?),
            txt("ref")?,
            Version::new(version),
            ReallotState::Done,
            body,
        ),
        void: r.get("void").and_then(Value::as_bool).ok_or_else(bad)?,
        priced: txt("price_state")? == "OPEN_PRICED",
        qty_packages,
        package_qty: opt("package_qty").map(Qty::from_e4),
    })
}

/// `TotalMoreStore` and `FixCancelStore` on the claim's `Tx` (CR-176). Each write keeps its
/// ledger event for the caller, who appends it after the 👍; nothing here commits.
struct TxTrades<'a> {
    tx: tokio::sync::Mutex<Box<dyn Tx>>,
    event: Mutex<Option<NewEvent>>,
    ctx: &'a WriteCtx,
    idem: &'a dyn Idem,
    clock: &'a dyn Clock,
    /// The peti count an `N more` insert stores as `qty_packages`.
    peti: u32,
}

impl<'a> TxTrades<'a> {
    fn new(
        tx: Box<dyn Tx>,
        ctx: &'a WriteCtx,
        idem: &'a dyn Idem,
        clock: &'a dyn Clock,
        peti: u32,
    ) -> TxTrades<'a> {
        TxTrades {
            tx: tokio::sync::Mutex::new(tx),
            event: Mutex::new(None),
            ctx,
            idem,
            clock,
            peti,
        }
    }

    /// The `Tx` back, and the event of the write, if one was made.
    fn into_parts(self) -> (Box<dyn Tx>, Option<NewEvent>) {
        let event = self
            .event
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        (self.tx.into_inner(), event)
    }

    fn keep(&self, event: NewEvent) {
        *self.event.lock().unwrap_or_else(PoisonError::into_inner) = Some(event);
    }

    /// One version-checked update of `sql` (`$1` id, then `params`, then the version), with the
    /// `action` event of its before and after rows. `None` when the version was not `expected`.
    async fn update(
        &self,
        id: TradeId,
        expected: Version,
        action: &'static str,
        sql: &'static str,
        params: Vec<Param>,
    ) -> Result<Option<Trade>, Error> {
        let mut tx = self.tx.lock().await;
        let key = [Param::I64(id.get())];
        let before = tx.fetch_text(ROW_JSON_SQL, &key).await?;
        let mut all = vec![Param::I64(id.get())];
        all.extend(params);
        all.push(Param::I64(i64::from(expected.get())));
        if tx.execute(sql, &all).await? != 1 {
            return Ok(None);
        }
        let after = tx.fetch_text(ROW_JSON_SQL, &key).await?;
        let trade = read_trade(&mut tx, id)
            .await?
            .ok_or_else(|| internal("written trade not found"))?
            .trade;
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            self.ctx.actor.clone(),
            self.ctx.source,
            action,
            "trade",
            id.get().to_string(),
            trade.version,
        );
        event.before = before;
        event.after = after;
        event.msg_id = self.ctx.msg_id.clone();
        self.keep(event);
        Ok(Some(trade))
    }
}

impl TotalMoreStore for &TxTrades<'_> {
    fn read<'life0, 'async_trait>(
        &'life0 self,
        id: TradeId,
    ) -> StoreFuture<'async_trait, Option<StoredTrade>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut tx = self.tx.lock().await;
            Ok(read_trade(&mut tx, id).await?.map(|r| StoredTrade {
                trade: r.trade,
                void: r.void,
                package_qty: r.package_qty,
            }))
        })
    }

    fn set_qty<'life0, 'async_trait>(
        &'life0 self,
        id: TradeId,
        expected: Version,
        qty: Qty,
        peti: u32,
    ) -> StoreFuture<'async_trait, SetQty>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let params = vec![Param::I64(qty.e4()), Param::I64(i64::from(peti))];
            Ok(
                match self
                    .update(id, expected, "trade.total", SET_QTY_SQL, params)
                    .await?
                {
                    Some(trade) => SetQty::Updated(Box::new(trade)),
                    None => SetQty::Stale,
                },
            )
        })
    }

    fn insert<'life0, 'async_trait>(
        &'life0 self,
        body: TradeCreate,
    ) -> StoreFuture<'async_trait, Trade>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut body = body;
            body.qty_packages = Some(self.peti);
            let mut tx = self.tx.lock().await;
            let created = create_in_tx(&mut **tx, self.ctx, body, self.idem, self.clock).await?;
            self.keep(created.event);
            Ok(created.trade)
        })
    }
}

impl FixCancelStore for &TxTrades<'_> {
    /// The fix view; `fixed_peti`, the delivered and cancelled qty and the dependents are 0 or
    /// empty: a fix reads none of them and no fix lines are stored.
    async fn read(&self, id: TradeId) -> Result<Option<FixCancelView>, Error> {
        let mut tx = self.tx.lock().await;
        Ok(read_trade(&mut tx, id).await?.map(|r| FixCancelView {
            trade: r.trade,
            void: r.void,
            priced: r.priced,
            qty_packages: r.qty_packages,
            fixed_peti: 0,
            delivered_qty: Qty::from_e4(0),
            cancelled_qty: Qty::from_e4(0),
            dependents: Vec::new(),
        }))
    }

    /// The `PgFixCancelStore` limit: one line that prices every open peti.
    async fn write_fix(
        &self,
        id: TradeId,
        expected: Version,
        lines: Vec<FixLineRec>,
        fully_priced: bool,
    ) -> Result<WriteOutcome, Error> {
        let ([line], true) = (lines.as_slice(), fully_priced) else {
            return Err(field_validation("lines", "part_fix_unsupported"));
        };
        let params = vec![Param::I64(line.mcx_paise.paise())];
        Ok(
            match self
                .update(id, expected, "trade.fix", FIX_SQL, params)
                .await?
            {
                Some(trade) => WriteOutcome::Written(trade),
                None => WriteOutcome::Stale,
            },
        )
    }

    async fn write_cancel(
        &self,
        _id: TradeId,
        _expected: Version,
        _plan: CancelPlan,
    ) -> Result<WriteOutcome, Error> {
        Err(validation("cancel is not applied from WA"))
    }
}

/// `OUTRIGHT` with a GST-inclusive price, else `FIXED_MCX` with an MCX rate, else
/// `UNFIXED_MCX_LATER`.
fn pricing_type(intent: &Intent) -> PricingType {
    if intent.gst_incl_price.is_some() {
        PricingType::Outright
    } else if intent.mcx.is_some() {
        PricingType::FixedMcx
    } else {
        PricingType::UnfixedMcxLater
    }
}

/// `peti × package_qty` at 1e-4 of the base unit; `INTERNAL` on overflow.
fn peti_qty(peti: u32, package_qty: i64) -> Result<Qty, Error> {
    i64::from(peti)
        .checked_mul(package_qty)
        .map(Qty::from_e4)
        .ok_or_else(|| internal("peti quantity overflows"))
}

/// `qty` from the `from` unit to the `to` unit, exactly; inexact or overflow is `VALIDATION`.
fn unit_qty(qty: Qty, from: UnitFactor, to: UnitFactor) -> Result<Qty, Error> {
    qty.convert(from, to)
        .map_err(|_| validation("quantity does not convert exactly to the base unit"))
}

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// `VALIDATION` with one field, as `toolaah-trade` builds it.
fn field_validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "fix/cancel rule failed");
    err.fields.push(toolaah_ports::FieldErr::new(path, rule));
    err
}

fn ambiguous(detail: &'static str) -> Error {
    Error::new(ErrorCode::Ambiguous, detail)
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_ports::{Claim, IstDate, Mono, NewEvent, OutboxKind, Source, Tx};
    use tokio::sync::Notify;
    use toolaah_types::{EventSeq, OutboxId};

    use super::*;

    type Log = Arc<Mutex<Vec<&'static str>>>;

    const CLAIM_DONE_SQL: &str = "UPDATE msg_claim SET state = 'DONE' WHERE key = $1";
    const OUTBOX_SQL: &str = "INSERT INTO outbox (kind, payload) VALUES ($1, $2)";
    const HEAD_SQL: &str =
        "UPDATE ledger_head SET last_seq = last_seq + 1 WHERE id = 1 RETURNING last_seq";
    const COMMIT: &str = "COMMIT";
    /// Logged by a [`RecordingTx`] commit that finds the injected wake already sent (CR-185).
    const EARLY_WAKE: &str = "WAKE BEFORE COMMIT";

    /// What a [`RecordingTx`] answers.
    #[derive(Clone)]
    struct Script {
        /// The `party_alias` count.
        alias_count: i64,
        /// Whether the claim row of the attempt is there (IN_PROGRESS).
        claim: bool,
        /// The count of non-void trades the quote names (CR-176).
        quoted: i64,
        /// The [`TRADE_READ_SQL`] JSON (CR-176).
        trade: String,
        /// The [`CANDIDATES_SQL`] JSON (CR-176).
        candidates: String,
        /// The active `commodity` count for the unit form's code (CR-178).
        commodity_count: i64,
        /// That commodity's `base_unit` (CR-178).
        base_unit: &'static str,
        /// Whether COMMIT fails (CR-185).
        commit_fails: bool,
        /// The deal's injected wake, checked at COMMIT (CR-185).
        wake: Option<Arc<Notify>>,
        /// The counterparty's `display_name`; `None` is no `party` row (CR-188).
        party: Option<&'static str>,
    }

    impl Script {
        /// One alias, the claim current, one quoted trade: [`opener`] with 6 peti.
        fn new(alias_count: i64) -> Script {
            Script {
                alias_count,
                claim: true,
                quoted: 1,
                trade: opener(6),
                candidates: "[]".to_owned(),
                commodity_count: 1,
                base_unit: "g",
                commit_fails: false,
                wake: None,
                party: Some("Chintamani"),
            }
        }
    }

    /// Trade 41 (version 1) of party 25: `peti` peti of silver (30 kg each), -150 premium,
    /// `UNFIXED_MCX_LATER`, `OPEN_UNPRICED`, as [`TRADE_READ_SQL`] reads it.
    fn opener(peti: i64) -> String {
        json!({
            "id": 41, "ref": "T-0041", "version": 1, "side": "sell",
            "pricing_type": "UNFIXED_MCX_LATER", "trade_type": "NORMAL",
            "counterparty_id": 25, "commodity_id": 7, "qty": peti * 300_000, "base_unit": "kg",
            "premium_paise": -15_000, "mcx_paise": null, "gst_incl_price_paise": null,
            "duty_inr_per_unit_paise": null, "spot_usd_oz_e4": null, "spot_prem_usd_oz_e4": null,
            "fx_usd_inr_e4": null, "pd_year": null, "pd_month": null, "pd_day": null,
            "void": false, "qty_packages": peti, "price_state": "OPEN_UNPRICED",
            "package_qty": 300_000,
        })
        .to_string()
    }

    /// A [`CANDIDATES_SQL`] row: trade `id`, serial `serial` on 25-11-2026, `peti` open peti.
    fn candidate(id: i64, serial: i64, premium: i64, peti: i64) -> Value {
        json!({"id": id, "year": 2026, "month": 11, "day": 25, "serial": serial,
            "premium": premium, "peti": peti})
    }

    /// A `Tx` that records every SQL text and returns what its [`Script`] says.
    struct RecordingTx {
        log: Log,
        script: Script,
    }

    #[async_trait]
    impl Tx for RecordingTx {
        async fn commit(self: Box<Self>) -> Result<(), Error> {
            let mut log = self.log.lock().unwrap();
            if self.script.wake.as_deref().is_some_and(woken) {
                log.push(EARLY_WAKE);
            }
            log.push(COMMIT);
            if self.script.commit_fails {
                return Err(internal("commit failed"));
            }
            Ok(())
        }

        async fn execute(&mut self, sql: &'static str, _params: &[Param]) -> Result<u64, Error> {
            self.log.lock().unwrap().push(sql);
            Ok(1)
        }

        async fn fetch_i64(
            &mut self,
            sql: &'static str,
            params: &[Param],
        ) -> Result<Option<i64>, Error> {
            self.log.lock().unwrap().push(sql);
            let v = match sql {
                CLAIM_LOCK_SQL if !self.script.claim => return Ok(None),
                UNIT_COMMODITY_COUNT_SQL => self.script.commodity_count,
                UNIT_COMMODITY_ID_SQL => 9,
                UNIT_FACTOR_SQL => match params {
                    [Param::Text(u)] if u == "g" => 10_000,
                    [Param::Text(u)] if u == "kg" => 10_000_000,
                    _ => return Ok(None),
                },
                ALIAS_COUNT_SQL => self.script.alias_count,
                QUOTED_LOCK_SQL | QUOTED_COUNT_SQL => self.script.quoted,
                QUOTED_ID_SQL => 41,
                BOOKED_SQL => 6,
                ALIAS_PARTY_SQL => 25,
                PETI_ID_SQL => 7,
                PETI_QTY_SQL => 300_000,
                _ if sql.starts_with("INSERT INTO trade") => 41,
                _ => 1,
            };
            Ok(Some(v))
        }

        async fn fetch_text(
            &mut self,
            sql: &'static str,
            params: &[Param],
        ) -> Result<Option<String>, Error> {
            self.log.lock().unwrap().push(sql);
            match (sql, params) {
                (TRADE_READ_SQL, _) => return Ok(Some(self.script.trade.clone())),
                (CANDIDATES_SQL, _) => return Ok(Some(self.script.candidates.clone())),
                (PARTY_NAME_SQL, _) => return Ok(self.script.party.map(str::to_owned)),
                // The unit form's commodity (code, or id 9 as `create_in_tx` reads it).
                (UNIT_COMMODITY_UNIT_SQL, _) => return Ok(Some(self.script.base_unit.to_owned())),
                (_, [Param::I64(9)]) if sql.contains("base_unit") => {
                    return Ok(Some(self.script.base_unit.to_owned()));
                }
                _ => {}
            }
            let v = if sql.contains("base_unit") {
                "kg"
            } else if sql.contains("SET ref") {
                "T-0041"
            } else {
                "{\"id\": 41}"
            };
            Ok(Some(v.to_owned()))
        }
    }

    /// A `Db` handing out a [`RecordingTx`] on one log; counts `tx()` calls.
    struct RecordingDb {
        log: Log,
        script: Script,
        txs: Mutex<u32>,
    }

    #[async_trait]
    impl Db for RecordingDb {
        async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
            *self.txs.lock().unwrap() += 1;
            Ok(Box::new(RecordingTx {
                log: Arc::clone(&self.log),
                script: self.script.clone(),
            }))
        }

        async fn quorum_probe(&self) -> Result<(), Error> {
            Ok(())
        }
    }

    /// `finish` is one claim UPDATE on the given `Tx`; `dup_key` is fixed.
    struct TxIdem;

    #[async_trait]
    impl Idem for TxIdem {
        async fn claim(&self, _key: &str, _t0: Mono) -> Result<Claim, Error> {
            Err(internal("not used"))
        }

        async fn finish(
            &self,
            tx: &mut Box<dyn Tx>,
            key: &str,
            _attempt_id: i32,
            _result: StoredResult,
        ) -> Result<(), Error> {
            tx.execute(CLAIM_DONE_SQL, &[Param::Text(key.to_owned().into())])
                .await
                .map(|_| ())
        }

        async fn cas_takeover(&self, _key: &str) -> Result<Option<i32>, Error> {
            Err(internal("not used"))
        }

        async fn sweep(&self) -> Result<u32, Error> {
            Err(internal("not used"))
        }

        fn dup_key(
            &self,
            _party_id: PartyId,
            _commodity_id: CommodityId,
            _qty: Qty,
            _premium_paise: Option<Money>,
            _trade_day: IstDate,
        ) -> [u8; 32] {
            [0xab; 32]
        }

        async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
            Err(internal("not used"))
        }
    }

    /// `enqueue` is one outbox INSERT on the given `Tx`; the rows are kept.
    #[derive(Default)]
    struct TxOutbox {
        rows: Mutex<Vec<(OutboxKind, String)>>,
    }

    #[async_trait]
    impl Outbox for TxOutbox {
        async fn enqueue(
            &self,
            tx: &mut Box<dyn Tx>,
            kind: OutboxKind,
            payload: String,
        ) -> Result<OutboxId, Error> {
            tx.execute(OUTBOX_SQL, &[]).await?;
            self.rows.lock().unwrap().push((kind, payload));
            Ok(OutboxId::new(1))
        }
    }

    /// `append` bumps `ledger_head` on the given `Tx`; the events are kept.
    #[derive(Default)]
    struct HeadLedger {
        events: Mutex<Vec<NewEvent>>,
    }

    #[async_trait]
    impl Ledger for HeadLedger {
        async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
            let seq = tx.fetch_i64(HEAD_SQL, &[]).await?.unwrap_or(0);
            self.events.lock().unwrap().push(event);
            Ok(EventSeq::new(seq))
        }

        async fn reverse(
            &self,
            _tx: &mut Box<dyn Tx>,
            _reverses: EventSeq,
            _event: NewEvent,
        ) -> Result<EventSeq, Error> {
            Err(internal("not used"))
        }

        async fn verify_chain(&self) -> Result<EventSeq, Error> {
            Err(internal("not used"))
        }
    }

    /// The deal over a recording `Db` answering `alias_count`, and that `Db`.
    fn deal(alias_count: i64) -> (PetiDeal, Arc<RecordingDb>) {
        let (deal, db, _, _) = scripted(Script::new(alias_count));
        (deal, db)
    }

    /// The deal over a recording `Db` answering as `script` says, that `Db`, its outbox and its
    /// ledger.
    fn scripted(script: Script) -> (PetiDeal, Arc<RecordingDb>, Arc<TxOutbox>, Arc<HeadLedger>) {
        let db = Arc::new(RecordingDb {
            log: Arc::default(),
            script,
            txs: Mutex::new(0),
        });
        let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
            1_800_000_000_000_000,
        )));
        let outbox = Arc::new(TxOutbox::default());
        let ledger = Arc::new(HeadLedger::default());
        let deal = PetiDeal::new(
            db.clone(),
            Arc::new(TxIdem),
            outbox.clone(),
            ledger.clone(),
            clock,
        );
        (deal, db, outbox, ledger)
    }

    /// "1 peti -400 Usha Jwels" as the parser reads it.
    fn booking() -> Intent {
        let mut i = Intent::default();
        i.kind = Some("trade".into());
        i.side = Some(Side::Sell);
        i.party_raw = Some("Usha Jwels".into());
        i.peti = Some(1);
        i.premium = Some(Money::from_paise(-40_000));
        i
    }

    async fn apply(deal: &PetiDeal, intent: Intent) -> Result<Applied, Error> {
        let mut ctx = WriteCtx::new(Source::Wa, "919800000001@s.whatsapp.net");
        ctx.msg_id = Some("m-1".into());
        let react = Reaction {
            kind: OutboxKind::WaReact,
            chat_jid: "g@g.us".into(),
            msg_id: "m-1".into(),
            emoji: "👍",
        };
        deal.apply(intent, ctx, "m-1", 1, react).await
    }

    fn pos(log: &[&'static str], f: impl Fn(&str) -> bool) -> usize {
        log.iter()
            .position(|s| f(s))
            .unwrap_or_else(|| panic!("statement not found in {log:#?}"))
    }

    #[test]
    fn apply_deal_pricing_type_selection() {
        let money = Some(Money::from_paise(1));
        let mut i = booking();
        assert_eq!(pricing_type(&i), PricingType::UnfixedMcxLater);
        i.mcx = money;
        assert_eq!(pricing_type(&i), PricingType::FixedMcx);
        i.gst_incl_price = money;
        assert_eq!(pricing_type(&i), PricingType::Outright);
        i.mcx = None;
        assert_eq!(pricing_type(&i), PricingType::Outright);
    }

    #[test]
    fn apply_deal_trade_create_mapping() {
        let mut i = booking();
        i.mcx = Some(Money::from_paise(15_198_200));
        let b = Booking::from_intent(&i).unwrap();
        let qty = UnitQty::new(Qty::from_e4(300_000), "kg");
        let body = b.trade(PartyId::new(25), CommodityId::new(7), qty.clone());
        let mut want = TradeCreate::new(
            Side::Sell,
            PricingType::FixedMcx,
            "NORMAL",
            PartyId::new(25),
            CommodityId::new(7),
            qty,
        );
        want.qty_packages = Some(1);
        want.premium_paise = Some(Money::from_paise(-40_000));
        want.mcx_paise = Some(Money::from_paise(15_198_200));
        assert_eq!(body, want);
        assert_eq!(b.alias, "usha jwels");
    }

    #[test]
    fn apply_deal_peti_qty_checked() {
        assert_eq!(peti_qty(1, 300_000).unwrap(), Qty::from_e4(300_000));
        assert_eq!(peti_qty(3, 300_000).unwrap(), Qty::from_e4(900_000));
        let err = peti_qty(u32::MAX, i64::MAX / 2).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
    }

    #[tokio::test]
    async fn apply_deal_pure_refusals_run_no_statement() {
        type Edit = fn(&mut Intent);
        let cases: [(&str, Edit); 9] = [
            ("fix", |i| i.kind = Some("fix".into())),
            ("cancel", |i| i.kind = Some("cancel".into())),
            ("no kind", |i| i.kind = None),
            ("no side", |i| i.side = None),
            ("unsure", |i| i.unsure_fields = vec!["premium".into()]),
            ("no peti", |i| i.peti = None),
            ("zero peti", |i| i.peti = Some(0)),
            ("no party", |i| i.party_raw = None),
            ("blank party", |i| i.party_raw = Some(" \t ".into())),
        ];
        for (name, edit) in cases {
            let (deal, db) = deal(1);
            let mut intent = booking();
            edit(&mut intent);
            let err = apply(&deal, intent).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "{name}");
            assert_eq!(*db.txs.lock().unwrap(), 0, "{name}: no txn");
            assert!(db.log.lock().unwrap().is_empty(), "{name}: no statement");
        }
    }

    #[tokio::test]
    async fn apply_deal_alias_count_two_is_validation_no_insert() {
        let (deal, db) = deal(2);
        let err = apply(&deal, booking()).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        let log = db.log.lock().unwrap().clone();
        assert_eq!(log.last(), Some(&ALIAS_COUNT_SQL), "{log:#?}");
        assert!(
            !log.iter().any(|s| s.starts_with("INSERT") || *s == COMMIT),
            "{log:#?}"
        );
    }

    #[tokio::test]
    async fn apply_deal_statement_order() {
        let (deal, db) = deal(1);
        apply(&deal, booking()).await.unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(*db.txs.lock().unwrap(), 1, "one txn");
        assert_eq!(log[0], CLAIM_LOCK_SQL, "msg_claim lock first");
        assert!(log[0].contains("FROM msg_claim") && log[0].ends_with("FOR UPDATE"));
        assert_eq!(
            &log[1..7],
            [
                PETI_COUNT_SQL,
                PETI_ID_SQL,
                PETI_QTY_SQL,
                PETI_UNIT_SQL,
                ALIAS_COUNT_SQL,
                ALIAS_PARTY_SQL
            ]
        );
        let trade = pos(&log, |s| s.starts_with("INSERT INTO trade"));
        let outbox = pos(&log, |s| s == OUTBOX_SQL);
        let head = pos(&log, |s| s == HEAD_SQL);
        assert!(7 < trade && trade < outbox, "trade before outbox: {log:#?}");
        assert!(outbox < head, "outbox before ledger_head: {log:#?}");
        let n = log.len();
        assert_eq!(&log[n - 2..], [CLAIM_DONE_SQL, COMMIT], "claim DONE last");
        assert_eq!(head, n - 3, "ledger_head right before the claim DONE");
    }

    // ------------------------------------------------------------ CR-176 top-up and fix

    /// The parser's `N more` / `Total N`, quoting `quote`.
    fn top_up(mode: &str, peti: u32, quote: Option<&str>) -> Intent {
        let mut i = Intent::default();
        i.kind = Some("top_up".into());
        i.total_mode = Some(mode.into());
        i.peti = Some(peti);
        i.reply_to_msg_id = quote.map(str::to_owned);
        i
    }

    /// The parser's `Mcx price <mcx>` (whole) or part lines, quoting `m-open`.
    fn fix(mcx: Option<i64>, lines: &[(u32, i64)]) -> Intent {
        let mut i = Intent::default();
        i.kind = Some("fix".into());
        i.mcx = mcx.map(Money::from_paise);
        if !lines.is_empty() {
            i.fix_lines = Some(
                lines
                    .iter()
                    .map(|(peti, mcx)| {
                        let mut l = FixLine::default();
                        l.peti = Some(*peti);
                        l.mcx = Some(Money::from_paise(*mcx));
                        l
                    })
                    .collect(),
            );
        }
        i.reply_to_msg_id = Some("m-open".into());
        i
    }

    fn count(log: &[&'static str], f: impl Fn(&str) -> bool) -> usize {
        log.iter().filter(|s| f(s)).count()
    }

    /// Committed: the 👍 enqueue, `ledger_head`, the claim DONE and COMMIT end the log.
    fn ends_applied(log: &[&'static str]) {
        let n = log.len();
        assert_eq!(
            &log[n - 4..],
            [OUTBOX_SQL, HEAD_SQL, CLAIM_DONE_SQL, COMMIT],
            "{log:#?}"
        );
    }

    /// AC6: `10 more` quoting a 6-peti opener inserts one trade of 10 peti at its terms: the claim
    /// lock, the opener read, one insert, the 👍, the ledger, the finish.
    #[tokio::test]
    async fn cr176_more_writes_one_new_trade() {
        let (deal, db, outbox, ledger) = scripted(Script::new(1));
        apply(&deal, top_up("more", 10, Some("m-open")))
            .await
            .unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(*db.txs.lock().unwrap(), 1, "one txn");
        assert_eq!(
            &log[..5],
            [
                CLAIM_LOCK_SQL,
                QUOTED_LOCK_SQL,
                QUOTED_ID_SQL,
                VERSION_SQL,
                TRADE_READ_SQL
            ],
            "{log:#?}"
        );
        assert!(QUOTED_LOCK_SQL.contains("FOR UPDATE"));
        assert_eq!(count(&log, |s| s.starts_with("INSERT INTO trade")), 1);
        assert_eq!(count(&log, |s| s == SET_QTY_SQL || s == FIX_SQL), 0);
        let insert = pos(&log, |s| s.starts_with("INSERT INTO trade"));
        assert!(insert < pos(&log, |s| s == OUTBOX_SQL));
        ends_applied(&log);
        let rows = outbox.rows.lock().unwrap();
        assert_eq!(rows.len(), 2, "the 👍 and the CR-185 reallot row");
        assert_eq!(rows[0].0, OutboxKind::WaReact);
        assert!(rows[0].1.contains("👍"));
        let events = ledger.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "trade.create");
        assert_eq!(events[0].msg_id.as_deref(), Some("m-1"));
    }

    /// AC7: `Total 10` quoting a 6-peti opener updates that trade (no insert), one `trade.total`
    /// event with the before and after rows, and the 👍.
    #[tokio::test]
    async fn cr176_total_adds_only_the_balance() {
        let (deal, db, outbox, ledger) = scripted(Script::new(1));
        apply(&deal, top_up("total", 10, Some("m-open")))
            .await
            .unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(count(&log, |s| s == SET_QTY_SQL), 1, "{log:#?}");
        assert_eq!(
            count(&log, |s| s.starts_with("INSERT INTO trade")),
            0,
            "{log:#?}"
        );
        assert!(pos(&log, |s| s == SET_QTY_SQL) < pos(&log, |s| s == OUTBOX_SQL));
        ends_applied(&log);
        assert_eq!(outbox.rows.lock().unwrap()[0].0, OutboxKind::WaReact);
        let events = ledger.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(
            (e.action.as_str(), e.object_type.as_str()),
            ("trade.total", "trade")
        );
        assert_eq!(e.object_id, "41");
        assert!(e.before.is_some() && e.after.is_some());
        assert_eq!(e.msg_id.as_deref(), Some("m-1"));
    }

    /// AC8: `Total 6` and `Total 5` on 6 booked write no trade, no event and no 👍; one
    /// "Already 6" reply and the claim DONE commit together.
    #[tokio::test]
    async fn cr176_total_at_or_below_booked_replies_already() {
        for peti in [6, 5] {
            let (deal, db, outbox, ledger) = scripted(Script::new(1));
            apply(&deal, top_up("total", peti, Some("m-open")))
                .await
                .unwrap();
            let log = db.log.lock().unwrap().clone();
            assert_eq!(count(&log, |s| s.starts_with("UPDATE trade")), 0, "{peti}");
            assert_eq!(
                count(&log, |s| s.starts_with("INSERT INTO trade")),
                0,
                "{peti}"
            );
            assert_eq!(count(&log, |s| s == HEAD_SQL), 0, "{peti}: no event");
            let n = log.len();
            assert_eq!(
                &log[n - 4..],
                [BOOKED_SQL, OUTBOX_SQL, CLAIM_DONE_SQL, COMMIT],
                "{log:#?}"
            );
            assert!(ledger.events.lock().unwrap().is_empty());
            let rows = outbox.rows.lock().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].0, OutboxKind::WaReply);
            let reply: Value = serde_json::from_str(&rows[0].1).unwrap();
            assert_eq!(
                reply,
                json!({"chat_jid": "g@g.us", "reply_to": "m-1",
                    "text": "Already 6 peti booked. No change made."})
            );
        }
    }

    /// AC9: `Total 10` with no quote is `AMBIGUOUS` with no statement; a quote that names no live
    /// trade is `AMBIGUOUS` with no write and no commit.
    #[tokio::test]
    async fn cr176_total_without_target_is_ambiguous() {
        let (deal, db) = deal(1);
        let err = apply(&deal, top_up("total", 10, None)).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Ambiguous);
        assert_eq!(*db.txs.lock().unwrap(), 0, "no txn");
        assert!(db.log.lock().unwrap().is_empty(), "no statement");

        for quoted in [0, 2] {
            let mut script = Script::new(1);
            script.quoted = quoted;
            let (deal, db, outbox, _) = scripted(script);
            let err = apply(&deal, top_up("total", 10, Some("m-chat")))
                .await
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::Ambiguous, "{quoted}");
            let log = db.log.lock().unwrap().clone();
            assert_eq!(log, [CLAIM_LOCK_SQL, QUOTED_LOCK_SQL], "{quoted}");
            assert!(outbox.rows.lock().unwrap().is_empty());
        }
    }

    /// Top-up refusals before any statement: no peti, a mode that is neither, unsure fields.
    #[tokio::test]
    async fn cr176_top_up_pure_refusals_run_no_statement() {
        type Edit = fn(&mut Intent);
        let cases: [(&str, Edit); 4] = [
            ("no peti", |i| i.peti = None),
            ("zero peti", |i| i.peti = Some(0)),
            ("mode", |i| i.total_mode = Some("half".into())),
            ("unsure", |i| i.unsure_fields = vec!["peti".into()]),
        ];
        for (name, edit) in cases {
            let (deal, db) = deal(1);
            let mut intent = top_up("more", 10, Some("m-open"));
            edit(&mut intent);
            let err = apply(&deal, intent).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "{name}");
            assert!(db.log.lock().unwrap().is_empty(), "{name}: no statement");
        }
    }

    /// AC12 (unit): a redelivered `10 more` whose claim is no longer IN_PROGRESS for this attempt
    /// is `CLAIM_LEASE_LOST` after the claim lock alone: no second trade.
    #[tokio::test]
    async fn cr176_redelivered_more_writes_no_second_trade() {
        let mut script = Script::new(1);
        script.claim = false;
        let (deal, db, outbox, _) = scripted(script);
        let err = apply(&deal, top_up("more", 10, Some("m-open")))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
        assert_eq!(*db.log.lock().unwrap(), [CLAIM_LOCK_SQL]);
        assert!(outbox.rows.lock().unwrap().is_empty());
    }

    /// AC10: a whole fix quoting a 1-peti `UNFIXED_MCX_LATER` trade, the party's one candidate,
    /// sets its MCX and `OPEN_PRICED` with one `trade.fix` event and the 👍.
    #[tokio::test]
    async fn cr176_whole_fix_single_candidate_applies() {
        let mut script = Script::new(1);
        script.trade = opener(1);
        script.candidates = json!([candidate(41, 1, -30_000, 1)]).to_string();
        let (deal, db, _, ledger) = scripted(script);
        apply(&deal, fix(Some(15_932_000), &[])).await.unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(
            &log[..6],
            [
                CLAIM_LOCK_SQL,
                QUOTED_COUNT_SQL,
                QUOTED_PARTY_SQL,
                CANDIDATES_SQL,
                VERSION_SQL,
                TRADE_READ_SQL
            ],
            "{log:#?}"
        );
        assert!(CANDIDATES_SQL.contains("FOR UPDATE"));
        assert_eq!(count(&log, |s| s == FIX_SQL), 1, "{log:#?}");
        ends_applied(&log);
        let events = ledger.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "trade.fix");
        assert_eq!(events[0].object_id, "41");
    }

    /// AC11: two open trades of the party at different premiums are `AMBIGUOUS` with both ids in
    /// `fields` and no write; no candidate at all is `AMBIGUOUS` too.
    #[tokio::test]
    async fn cr176_differing_premiums_are_ambiguous() {
        let lines = [(3, 17_700_800), (1, 17_650_000)];
        for (cands, ids) in [
            (
                json!([candidate(41, 1, -110_000, 2), candidate(42, 2, -100_000, 2)]),
                vec!["41", "42"],
            ),
            (json!([]), vec![]),
        ] {
            let mut script = Script::new(1);
            script.candidates = cands.to_string();
            let (deal, db, outbox, _) = scripted(script);
            let err = apply(&deal, fix(None, &lines)).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Ambiguous, "{cands}");
            let got: Vec<&str> = err.fields.iter().map(|f| f.rule.as_ref()).collect();
            assert_eq!(got, ids);
            let log = db.log.lock().unwrap().clone();
            assert_eq!(log.last(), Some(&CANDIDATES_SQL), "{log:#?}");
            assert!(outbox.rows.lock().unwrap().is_empty());
        }
    }

    /// A fix with no quoted trade and no party is `AMBIGUOUS`; a part fix is
    /// `part_fix_unsupported`; neither writes.
    #[tokio::test]
    async fn cr176_fix_refusals_write_nothing() {
        let mut script = Script::new(1);
        script.quoted = 0;
        let (deal, db, _, _) = scripted(script);
        let err = apply(&deal, fix(Some(15_932_000), &[])).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Ambiguous);
        assert_eq!(*db.log.lock().unwrap(), [CLAIM_LOCK_SQL, QUOTED_COUNT_SQL]);

        let mut script = Script::new(1);
        script.trade = opener(2);
        script.candidates = json!([candidate(41, 1, -30_000, 2)]).to_string();
        let (deal, db, outbox, _) = scripted(script);
        let err = apply(&deal, fix(None, &[(1, 15_932_000)]))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines");
        assert_eq!(err.fields[0].rule, "part_fix_unsupported");
        let log = db.log.lock().unwrap().clone();
        assert_eq!(count(&log, |s| s == FIX_SQL || s == COMMIT), 0, "{log:#?}");
        assert!(outbox.rows.lock().unwrap().is_empty());
    }

    // ------------------------------------------------------------ CR-178 unit-form booking

    /// GC-01i as the AI reads it: buy 3000 g of gold from AMS at 14496.50 with GST, no peti.
    fn grams() -> Intent {
        let mut i = Intent::default();
        i.kind = Some("trade".into());
        i.side = Some(Side::Buy);
        i.party_raw = Some("AMS".into());
        i.commodity = Some("gold".into());
        i.qty = Some(Qty::from_e4(30_000_000));
        i.unit = Some("g".into());
        i.gst_incl_price = Some(Money::from_paise(1_449_650));
        i
    }

    fn factor(to_gram: i64) -> UnitFactor {
        UnitFactor::new(to_gram).unwrap()
    }

    /// (a) The GC-01i Intent maps to an `OUTRIGHT` buy of 3000 g with no package count, and
    /// applies in one committed txn.
    #[tokio::test]
    async fn cr178_gc01i_grams_trade_create() {
        let b = Booking::from_intent(&grams()).unwrap();
        let qty = unit_qty(Qty::from_e4(30_000_000), factor(10_000), factor(10_000)).unwrap();
        let body = b.trade(
            PartyId::new(25),
            CommodityId::new(9),
            UnitQty::new(qty, "g"),
        );
        let mut want = TradeCreate::new(
            Side::Buy,
            PricingType::Outright,
            "NORMAL",
            PartyId::new(25),
            CommodityId::new(9),
            UnitQty::new(Qty::from_e4(30_000_000), "g"),
        );
        want.gst_incl_price_paise = Some(Money::from_paise(1_449_650));
        assert_eq!(body, want);
        assert_eq!(body.qty_packages, None);
        assert_eq!(b.alias, "ams");

        let (deal, db, outbox, ledger) = scripted(Script::new(1));
        apply(&deal, grams()).await.unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(count(&log, |s| s.starts_with("INSERT INTO trade")), 1);
        assert_eq!(count(&log, |s| s.contains("package_qty")), 0, "{log:#?}");
        ends_applied(&log);
        assert_eq!(outbox.rows.lock().unwrap()[0].0, OutboxKind::WaReact);
        assert_eq!(ledger.events.lock().unwrap()[0].action, "trade.create");
    }

    /// (b) `kg` -> `g` is exact (1 kg is 1000 g); a qty that is not a whole 1e-4 of the base unit
    /// is `VALIDATION` with no trade insert.
    #[tokio::test]
    async fn cr178_unit_form_converts_exactly() {
        let one_kg = unit_qty(Qty::from_e4(10_000), factor(10_000_000), factor(10_000));
        assert_eq!(one_kg.unwrap(), Qty::from_e4(10_000_000));
        let err = unit_qty(Qty::from_e4(1), factor(10_000), factor(10_000_000)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);

        let mut script = Script::new(1);
        script.base_unit = "kg";
        let (deal, db, outbox, _) = scripted(script);
        let mut intent = grams();
        intent.qty = Some(Qty::from_e4(1));
        let err = apply(&deal, intent).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        let log = db.log.lock().unwrap().clone();
        assert!(
            !log.iter().any(|s| s.starts_with("INSERT") || *s == COMMIT),
            "{log:#?}"
        );
        assert!(outbox.rows.lock().unwrap().is_empty());

        let mut script = Script::new(1);
        script.base_unit = "kg";
        let (deal, db, _, _) = scripted(script);
        let mut intent = grams();
        intent.qty = Some(Qty::from_e4(10_000_000));
        apply(&deal, intent).await.unwrap();
        assert_eq!(*db.log.lock().unwrap().last().unwrap(), COMMIT);
    }

    /// (c) Both forms, neither, a qty <= 0, or a missing unit or commodity is `VALIDATION` with
    /// no statement.
    #[tokio::test]
    async fn cr178_unit_form_pure_refusals_run_no_statement() {
        type Edit = fn(&mut Intent);
        let cases: [(&str, Edit); 9] = [
            ("both forms", |i| i.peti = Some(1)),
            ("neither", |i| i.qty = None),
            ("zero qty", |i| i.qty = Some(Qty::from_e4(0))),
            ("negative qty", |i| i.qty = Some(Qty::from_e4(-10_000))),
            ("no unit", |i| i.unit = None),
            ("blank unit", |i| i.unit = Some(String::new())),
            ("no commodity", |i| i.commodity = None),
            ("blank commodity", |i| i.commodity = Some(String::new())),
            ("zero peti", |i| i.peti = Some(0)),
        ];
        for (name, edit) in cases {
            let (deal, db) = deal(1);
            let mut intent = grams();
            edit(&mut intent);
            let err = apply(&deal, intent).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "{name}");
            assert_eq!(*db.txs.lock().unwrap(), 0, "{name}: no txn");
            assert!(db.log.lock().unwrap().is_empty(), "{name}: no statement");
        }
    }

    /// (d) A commodity count other than 1, or an unknown unit, is `VALIDATION` with no trade
    /// insert and no commit.
    #[tokio::test]
    async fn cr178_unit_form_commodity_and_unit_refusals() {
        for commodity_count in [0, 2] {
            let mut script = Script::new(1);
            script.commodity_count = commodity_count;
            let (deal, db, outbox, _) = scripted(script);
            let err = apply(&deal, grams()).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "{commodity_count}");
            let log = db.log.lock().unwrap().clone();
            assert_eq!(log, [CLAIM_LOCK_SQL, UNIT_COMMODITY_COUNT_SQL], "{log:#?}");
            assert!(outbox.rows.lock().unwrap().is_empty());
        }

        for unit in ["oz", "tola"] {
            let (deal, db, outbox, _) = scripted(Script::new(1));
            let mut intent = grams();
            intent.unit = Some(unit.into());
            let err = apply(&deal, intent).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "{unit}");
            let log = db.log.lock().unwrap().clone();
            assert_eq!(log.last(), Some(&UNIT_FACTOR_SQL), "{log:#?}");
            assert!(
                !log.iter().any(|s| s.starts_with("INSERT") || *s == COMMIT),
                "{log:#?}"
            );
            assert!(outbox.rows.lock().unwrap().is_empty());
        }
    }

    /// (e) Unit form: the claim, the commodity and unit reads, the alias, the trade insert, then
    /// the 👍, the ledger and the claim DONE.
    #[tokio::test]
    async fn cr178_unit_form_statement_order() {
        let (deal, db) = deal(1);
        apply(&deal, grams()).await.unwrap();
        let log = db.log.lock().unwrap().clone();
        assert_eq!(*db.txs.lock().unwrap(), 1, "one txn");
        assert_eq!(
            &log[..8],
            [
                CLAIM_LOCK_SQL,
                UNIT_COMMODITY_COUNT_SQL,
                UNIT_COMMODITY_ID_SQL,
                UNIT_COMMODITY_UNIT_SQL,
                UNIT_FACTOR_SQL,
                UNIT_FACTOR_SQL,
                ALIAS_COUNT_SQL,
                ALIAS_PARTY_SQL
            ],
            "{log:#?}"
        );
        let trade = pos(&log, |s| s.starts_with("INSERT INTO trade"));
        let outbox = pos(&log, |s| s == OUTBOX_SQL);
        assert!(
            8 <= trade && trade < outbox,
            "trade before outbox: {log:#?}"
        );
        ends_applied(&log);
    }

    // ------------------------------------------------------------ CR-185 reallot row and wake

    /// True when `n` holds a wake (taking it).
    fn woken(n: &Notify) -> bool {
        std::pin::pin!(n.notified()).enable()
    }

    /// [`scripted`] with a fresh wake injected through `with_wake` and checked at COMMIT.
    fn waked(
        mut script: Script,
    ) -> (
        PetiDeal,
        Arc<RecordingDb>,
        Arc<TxOutbox>,
        Arc<HeadLedger>,
        Arc<Notify>,
    ) {
        let wake = Arc::new(Notify::new());
        script.wake = Some(wake.clone());
        let (deal, db, outbox, ledger) = scripted(script);
        (deal.with_wake(wake.clone()), db, outbox, ledger, wake)
    }

    /// The `Reallot` rows enqueued, as JSON.
    fn reallots(outbox: &TxOutbox) -> Vec<Value> {
        outbox
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| *k == OutboxKind::Reallot)
            .map(|(_, p)| serde_json::from_str(p).unwrap())
            .collect()
    }

    /// A booking enqueues one `Reallot` for the created trade and version after the 👍 and
    /// before `ledger_head`, and wakes the worker only after COMMIT.
    #[tokio::test]
    async fn cr185_booking_enqueues_one_reallot_before_head() {
        let (deal, db, outbox, ledger, wake) = waked(Script::new(1));
        apply(&deal, booking()).await.unwrap();
        let log = db.log.lock().unwrap().clone();
        let kinds: Vec<OutboxKind> = outbox.rows.lock().unwrap().iter().map(|r| r.0).collect();
        assert_eq!(kinds, [OutboxKind::WaReact, OutboxKind::Reallot]);
        let e = &ledger.events.lock().unwrap()[0];
        assert_eq!((e.action.as_str(), e.object_id.as_str()), ("trade.create", "41"));
        assert_eq!(
            reallots(&outbox),
            [json!({"trade_id": 41, "version": e.version.get()})]
        );
        let head = pos(&log, |s| s == HEAD_SQL);
        assert_eq!(count(&log[..head], |s| s == OUTBOX_SQL), 2, "{log:#?}");
        assert_eq!(count(&log[head..], |s| s == OUTBOX_SQL), 0, "{log:#?}");
        assert!(!log.contains(&EARLY_WAKE), "{log:#?}");
        assert!(woken(&wake), "woken after COMMIT");
    }

    /// `N more` and `Total N` above booked each enqueue one `Reallot` for the event's trade and
    /// version, and wake after COMMIT.
    #[tokio::test]
    async fn cr185_more_and_total_enqueue_one_reallot() {
        for mode in ["more", "total"] {
            let (deal, db, outbox, ledger, wake) = waked(Script::new(1));
            apply(&deal, top_up(mode, 10, Some("m-open")))
                .await
                .unwrap();
            let e = ledger.events.lock().unwrap()[0].clone();
            let id: i64 = e.object_id.parse().unwrap();
            assert_eq!(
                reallots(&outbox),
                [json!({"trade_id": id, "version": e.version.get()})],
                "{mode}"
            );
            let log = db.log.lock().unwrap().clone();
            let head = pos(&log, |s| s == HEAD_SQL);
            assert_eq!(count(&log[..head], |s| s == OUTBOX_SQL), 2, "{mode}");
            assert!(!log.contains(&EARLY_WAKE), "{mode}: {log:#?}");
            assert!(woken(&wake), "{mode}: woken after COMMIT");
        }
    }

    /// A fix, an "Already N peti" reply and a refusal enqueue no `Reallot` and send no wake.
    #[tokio::test]
    async fn cr185_fix_already_and_refusal_enqueue_none() {
        let mut script = Script::new(1);
        script.trade = opener(1);
        script.candidates = json!([candidate(41, 1, -30_000, 1)]).to_string();
        let (deal, _, outbox, _, wake) = waked(script);
        apply(&deal, fix(Some(15_932_000), &[])).await.unwrap();
        assert!(reallots(&outbox).is_empty(), "fix");
        assert_eq!(outbox.rows.lock().unwrap().len(), 1, "fix: the 👍 only");
        assert!(!woken(&wake), "fix");

        let (deal, _, outbox, _, wake) = waked(Script::new(1));
        apply(&deal, top_up("total", 6, Some("m-open")))
            .await
            .unwrap();
        assert!(reallots(&outbox).is_empty(), "already");
        assert!(!woken(&wake), "already");

        let (deal, _, outbox, _, wake) = waked(Script::new(2));
        apply(&deal, booking()).await.unwrap_err();
        assert!(outbox.rows.lock().unwrap().is_empty(), "refusal");
        assert!(!woken(&wake), "refusal");
    }

    /// A booking whose COMMIT fails sends no wake.
    #[tokio::test]
    async fn cr185_failed_commit_sends_no_wake() {
        let mut script = Script::new(1);
        script.commit_fails = true;
        let (deal, db, outbox, _, wake) = waked(script);
        let err = apply(&deal, booking()).await.unwrap_err();
        assert_eq!(err.detail, "commit failed");
        assert_eq!(reallots(&outbox).len(), 1, "enqueued in the dropped txn");
        assert_eq!(db.log.lock().unwrap().last(), Some(&COMMIT));
        assert!(!woken(&wake), "no wake without a commit");
    }

    // ------------------------------------------------------------ CR-188 awaiting premium

    /// GC-03a as the parser reads it: sell 7 peti to Chintamani at MCX 169536, no premium.
    fn mcx_only() -> Intent {
        let mut i = booking();
        i.party_raw = Some("Chintamani".into());
        i.peti = Some(7);
        i.premium = None;
        i.mcx = Some(Money::from_paise(16_953_600));
        i
    }

    /// A peti booking with MCX and no premium is `AwaitingPremium` with the party's display
    /// name, `7 peti` and the created trade's id and ref; the one party read (no lock) is the only
    /// statement added, right before the 👍.
    #[tokio::test]
    async fn cr188_mcx_only_booking_awaits_premium() {
        let (awaiting, db, outbox, _) = scripted(Script::new(1));
        let applied = apply(&awaiting, mcx_only()).await.unwrap();
        assert_eq!(
            applied,
            Applied::AwaitingPremium(AwaitingPremium {
                trade_id: TradeId::new(41),
                trade_ref: "T-0041".to_owned(),
                party: "Chintamani".to_owned(),
                quantity: "7 peti".to_owned(),
            })
        );
        assert!(!PARTY_NAME_SQL.contains("FOR UPDATE"));
        let log = db.log.lock().unwrap().clone();
        assert_eq!(count(&log, |s| s == PARTY_NAME_SQL), 1, "{log:#?}");
        let party = pos(&log, |s| s == PARTY_NAME_SQL);
        assert!(pos(&log, |s| s.starts_with("INSERT INTO trade")) < party);
        assert_eq!(
            log[party + 1],
            OUTBOX_SQL,
            "party read right before the 👍: {log:#?}"
        );
        ends_applied(&log);

        // Apart from the party read, the statements are those of a priced booking.
        let (deal, priced_db) = deal(1);
        let mut priced = mcx_only();
        priced.premium = Some(Money::from_paise(-15_000));
        assert_eq!(apply(&deal, priced).await.unwrap(), Applied::Done);
        let without: Vec<&str> = log
            .iter()
            .copied()
            .filter(|s| *s != PARTY_NAME_SQL)
            .collect();
        assert_eq!(without, *priced_db.log.lock().unwrap());
        let kinds: Vec<OutboxKind> = outbox.rows.lock().unwrap().iter().map(|r| r.0).collect();
        assert_eq!(kinds, [OutboxKind::WaReact, OutboxKind::Reallot]);
    }

    /// The peti count is the case's: `3 peti` for a 3-peti booking.
    #[tokio::test]
    async fn cr188_awaiting_quantity_is_the_peti_count() {
        let (deal, _) = deal(1);
        let mut intent = mcx_only();
        intent.peti = Some(3);
        let Applied::AwaitingPremium(w) = apply(&deal, intent).await.unwrap() else {
            panic!("not awaiting premium");
        };
        assert_eq!(w.quantity, "3 peti");
    }

    /// A unit-form booking with MCX and no premium names its qty in the base unit as a plain
    /// decimal with no trailing zeros.
    #[tokio::test]
    async fn cr188_unit_form_awaiting_quantity_in_base_unit() {
        for (qty, base, want) in [
            (30_000_000, "g", "3000 g"),
            (30_000_000, "kg", "3 kg"),
            (15_000_000, "kg", "1.5 kg"),
            (10_250, "g", "1.025 g"),
        ] {
            let mut script = Script::new(1);
            script.base_unit = base;
            let (deal, _, _, _) = scripted(script);
            let mut intent = grams();
            intent.qty = Some(Qty::from_e4(qty));
            intent.gst_incl_price = None;
            intent.mcx = Some(Money::from_paise(16_953_600));
            let Applied::AwaitingPremium(w) = apply(&deal, intent).await.unwrap() else {
                panic!("{want}: not awaiting premium");
            };
            assert_eq!(w.quantity, want);
        }
        assert_eq!(plain_qty(Qty::from_e4(-5_000)), "-0.5");
    }

    /// MCX and premium, a premium only and a GST price each are `Done` with no party read.
    #[tokio::test]
    async fn cr188_priced_bookings_are_done() {
        let mut both = mcx_only();
        both.premium = Some(Money::from_paise(-15_000));
        let mut premium_only = mcx_only();
        premium_only.mcx = None;
        premium_only.premium = Some(Money::from_paise(-15_000));
        let mut gst = mcx_only();
        gst.gst_incl_price = Some(Money::from_paise(17_000_000));
        let mut gst_grams = grams();
        gst_grams.mcx = Some(Money::from_paise(16_953_600));
        for (name, intent) in [
            ("mcx and premium", both),
            ("premium only", premium_only),
            ("gst price", gst),
            ("unit form gst", gst_grams),
        ] {
            let (deal, db) = deal(1);
            assert_eq!(apply(&deal, intent).await.unwrap(), Applied::Done, "{name}");
            let log = db.log.lock().unwrap().clone();
            assert_eq!(count(&log, |s| s == PARTY_NAME_SQL), 0, "{name}");
        }
        // A premium only with no MCX is UNFIXED_MCX_LATER (FR-68 is MCX given, premium missing).
        let (deal, _) = deal(1);
        assert_eq!(apply(&deal, booking()).await.unwrap(), Applied::Done);
    }

    /// Top-ups, fixes and the "already booked" reply are `Done`.
    #[tokio::test]
    async fn cr188_top_up_and_fix_are_done() {
        for intent in [
            top_up("more", 10, Some("m-open")),
            top_up("total", 10, Some("m-open")),
            top_up("total", 6, Some("m-open")),
        ] {
            let (deal, _) = deal(1);
            assert_eq!(apply(&deal, intent).await.unwrap(), Applied::Done);
        }
        let mut script = Script::new(1);
        script.trade = opener(1);
        script.candidates = json!([candidate(41, 1, -30_000, 1)]).to_string();
        let (deal, _, _, _) = scripted(script);
        let applied = apply(&deal, fix(Some(15_932_000), &[])).await.unwrap();
        assert_eq!(applied, Applied::Done);
    }

    /// No `party` row is `INTERNAL`: nothing is enqueued after it and the txn is not committed.
    #[tokio::test]
    async fn cr188_missing_party_is_internal() {
        let mut script = Script::new(1);
        script.party = None;
        let (deal, db, outbox, _) = scripted(script);
        let err = apply(&deal, mcx_only()).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        let log = db.log.lock().unwrap().clone();
        assert_eq!(log.last(), Some(&PARTY_NAME_SQL), "{log:#?}");
        assert!(outbox.rows.lock().unwrap().is_empty());
    }
}
