//! CR-158 (D-638; ADR-049 rulings 4 and 5): [`PetiDeal`], the `ApplyDeal` behind the wired
//! `WaFlow` (`wire/wa_flow.rs`). It turns one parsed `peti` booking into one trade and writes the
//! trade, the 👍 `wa_react` outbox row, the `trade.create` event and the claim DONE in one
//! `Db::tx()` (04-lld/00-walkthrough §1 step 5). No `wire` fn; the U0.9 seed covers this file.
//!
//! # Refusals
//! Before any statement, `apply` is `VALIDATION` when `kind` is not `trade` (so `fix` and `cancel`),
//! `side` is unset, `unsure_fields` is not empty, `peti` is unset or 0, or `party_raw` is unset or
//! normalizes to empty. Inside the txn, an alias count other than 1 is `VALIDATION`, a peti
//! commodity count other than 1 or a `peti × package_qty` overflow is `INTERNAL`. Every `Err` drops
//! the txn uncommitted; `InboundFlow` then sends the code's group note and closes the claim.
//!
//! # Mapping (v1)
//! - commodity: the one `active` row with `package_qty` set (silver);
//! - `qty`: `peti × package_qty` at 1e-4 of that commodity's `base_unit`;
//! - `qty_packages`: the peti count (stored in `trade.qty_packages`, CR-159);
//! - counterparty: the one `party_alias` row whose `alias_norm` is `normalize_alias(party_raw)`;
//! - `side` from the Intent, `trade_type` `NORMAL` (the creator's `resolve` sets INCOMPLETE);
//! - `pricing_type`: `OUTRIGHT` with `gst_incl_price`, else `FIXED_MCX` with `mcx`, else
//!   `UNFIXED_MCX_LATER`;
//! - `premium_paise`, `mcx_paise`, `gst_incl_price_paise` copied from the Intent; every other
//!   optional field, `promised_date` included, is `None`;
//! - the `WriteCtx` from `InboundFlow` is used as it is.
//!
//! # Statement order
//! 1. the claim row, `FOR UPDATE` on `key`, IN_PROGRESS and `attempt_id`; no row is
//!    `CLAIM_LEASE_LOST`;
//! 2. the peti commodity: count, then `id`, `package_qty` and `base_unit`;
//! 3. the alias: count, then `party_id`;
//! 4. `create_in_tx` (CR-157); its `Err`, `DUPLICATE_HELD` included, is returned as it is;
//! 5. `Outbox::enqueue` of the 👍 reaction;
//! 6. `Ledger::append` of the `trade.create` event;
//! 7. `Idem::finish` with `http_status` 200 and no result body;
//! 8. COMMIT.
//!
//! So `msg_claim` is locked first and `ledger_head` last (`contracts/sql/lock_order.txt`); the
//! final claim DONE re-touches the row locked in step 1.
//!
//! # v1 limits
//! Only `peti` bookings with a known alias; the peti count is stored as `qty_packages` (CR-159).
//! `fix`, `cancel`, the FR-5 party ask, FR-7 party-less trades, `delivery_hint` and non-peti
//! quantities are follow-ups.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use toolaah_clock::Clock;
use toolaah_party::numbers_alias::normalize_alias;
use toolaah_ports::{
    Db, Error, ErrorCode, Idem, Intent, Ledger, Outbox, Param, PricingType, Side, StoredResult,
    TradeCreate, UnitQty, WriteCtx,
};
use toolaah_trade::create::create_in_tx;
use toolaah_types::{CommodityId, Money, PartyId, Qty};
use toolaah_wa_flow::inbound_flow::{ApplyDeal, ApplyFuture, Reaction};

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

const ALIAS_COUNT_SQL: &str = "SELECT count(*) FROM party_alias WHERE alias_norm = $1";
const ALIAS_PARTY_SQL: &str = "SELECT party_id FROM party_alias WHERE alias_norm = $1";

/// `trade_type` of every booking; the creator's `resolve` may make it INCOMPLETE.
const TRADE_TYPE: &str = "NORMAL";

/// The `ApplyDeal` for v1 `peti` bookings; built from ports only, no I/O.
pub struct PetiDeal {
    db: Arc<dyn Db>,
    idem: Arc<dyn Idem>,
    outbox: Arc<dyn Outbox>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

impl PetiDeal {
    /// A deal writer on these ports; `idem` must be the one `InboundFlow` claims with.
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
        }
    }

    /// The one write txn of the module doc; any `Err` drops it uncommitted.
    async fn write(
        &self,
        intent: Intent,
        ctx: WriteCtx,
        key: &str,
        attempt_id: i32,
        react: Reaction,
    ) -> Result<(), Error> {
        let booking = Booking::from_intent(&intent)?;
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

        let alias = [Param::Text(booking.alias.clone().into())];
        if tx.fetch_i64(ALIAS_COUNT_SQL, &alias).await? != Some(1) {
            return Err(validation("party is not exactly one alias"));
        }
        let party = tx
            .fetch_i64(ALIAS_PARTY_SQL, &alias)
            .await?
            .ok_or_else(|| validation("party alias not found"))?;

        let qty = UnitQty::new(peti_qty(booking.peti, package_qty)?, base_unit);
        let body = booking.trade(PartyId::new(party), CommodityId::new(commodity), qty);
        let created = create_in_tx(
            &mut *tx,
            &ctx,
            body,
            self.idem.as_ref(),
            self.clock.as_ref(),
        )
        .await?;
        self.outbox
            .enqueue(&mut tx, react.kind, react.payload())
            .await?;
        self.ledger.append(&mut tx, created.event).await?;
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

/// The Intent fields a v1 booking needs, checked with no statement.
#[derive(Debug)]
struct Booking {
    side: Side,
    peti: u32,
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
        if intent.kind.as_deref() != Some("trade") {
            return Err(validation("only a trade booking is applied"));
        }
        let side = intent
            .side
            .ok_or_else(|| validation("booking has no side"))?;
        if !intent.unsure_fields.is_empty() {
            return Err(validation("booking has unsure fields"));
        }
        let peti = intent
            .peti
            .filter(|n| *n > 0)
            .ok_or_else(|| validation("booking has no peti count"))?;
        let alias = intent
            .party_raw
            .as_deref()
            .map(normalize_alias)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| validation("booking has no party"))?;
        Ok(Booking {
            side,
            peti,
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
        body.qty_packages = Some(self.peti);
        body.premium_paise = self.premium;
        body.mcx_paise = self.mcx;
        body.gst_incl_price_paise = self.gst_incl_price;
        body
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

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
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
    use toolaah_types::{EventSeq, OutboxId};

    use super::*;

    type Log = Arc<Mutex<Vec<&'static str>>>;

    const CLAIM_DONE_SQL: &str = "UPDATE msg_claim SET state = 'DONE' WHERE key = $1";
    const OUTBOX_SQL: &str = "INSERT INTO outbox (kind, payload) VALUES ($1, $2)";
    const HEAD_SQL: &str =
        "UPDATE ledger_head SET last_seq = last_seq + 1 WHERE id = 1 RETURNING last_seq";
    const COMMIT: &str = "COMMIT";

    /// A `Tx` that records every SQL text and returns canned values; `alias_count` is the
    /// `party_alias` count it answers.
    struct RecordingTx {
        log: Log,
        alias_count: i64,
    }

    #[async_trait]
    impl Tx for RecordingTx {
        async fn commit(self: Box<Self>) -> Result<(), Error> {
            self.log.lock().unwrap().push(COMMIT);
            Ok(())
        }

        async fn execute(&mut self, sql: &'static str, _params: &[Param]) -> Result<u64, Error> {
            self.log.lock().unwrap().push(sql);
            Ok(1)
        }

        async fn fetch_i64(
            &mut self,
            sql: &'static str,
            _params: &[Param],
        ) -> Result<Option<i64>, Error> {
            self.log.lock().unwrap().push(sql);
            let v = match sql {
                ALIAS_COUNT_SQL => self.alias_count,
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
            _params: &[Param],
        ) -> Result<Option<String>, Error> {
            self.log.lock().unwrap().push(sql);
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
        alias_count: i64,
        txs: Mutex<u32>,
    }

    #[async_trait]
    impl Db for RecordingDb {
        async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
            *self.txs.lock().unwrap() += 1;
            Ok(Box::new(RecordingTx {
                log: Arc::clone(&self.log),
                alias_count: self.alias_count,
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

    /// `enqueue` is one outbox INSERT on the given `Tx`.
    struct TxOutbox;

    #[async_trait]
    impl Outbox for TxOutbox {
        async fn enqueue(
            &self,
            tx: &mut Box<dyn Tx>,
            _kind: OutboxKind,
            _payload: String,
        ) -> Result<OutboxId, Error> {
            tx.execute(OUTBOX_SQL, &[]).await?;
            Ok(OutboxId::new(1))
        }
    }

    /// `append` bumps `ledger_head` on the given `Tx`.
    struct HeadLedger;

    #[async_trait]
    impl Ledger for HeadLedger {
        async fn append(&self, tx: &mut Box<dyn Tx>, _event: NewEvent) -> Result<EventSeq, Error> {
            let seq = tx.fetch_i64(HEAD_SQL, &[]).await?.unwrap_or(0);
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
        let db = Arc::new(RecordingDb {
            log: Arc::default(),
            alias_count,
            txs: Mutex::new(0),
        });
        let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
            1_800_000_000_000_000,
        )));
        let deal = PetiDeal::new(
            db.clone(),
            Arc::new(TxIdem),
            Arc::new(TxOutbox),
            Arc::new(HeadLedger),
            clock,
        );
        (deal, db)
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

    async fn apply(deal: &PetiDeal, intent: Intent) -> Result<(), Error> {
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
}
