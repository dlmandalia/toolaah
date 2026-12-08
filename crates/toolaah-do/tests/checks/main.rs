//! U1.34 M16 `checks` tests: DO order, block cases and mixed-issuer reject (AT-FR-89-a, AT-FR-90-a,
//! AT-FR-91-a) against an in-memory `DoFactsLookup` fake; CR-086 rule 9 from the request's
//! authority letter and presented collector.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the port signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

use toolaah_do::checks::{
    AadhaarLast4, Allotment, DoChecks, DoFacts, DoFactsLookup, LinkedInvoice, LogisticsFirmId,
    Totals, TradeFacts,
};
use toolaah_ports::{AuthorityLetter, Collector, DoCreate, DoWarning, Error, ErrorCode};
use toolaah_types::{BarId, IssuerId, Money, PartyId, Qty, TradeId, VaultId};

/// Runs a future that never waits; the fake's futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const T1: TradeId = TradeId::new(101);
pub const T2: TradeId = TradeId::new(102);
pub const T3: TradeId = TradeId::new(103);
pub const VAULT: VaultId = VaultId::new(7);
pub const ISS1: IssuerId = IssuerId::new(1);
pub const ISS2: IssuerId = IssuerId::new(2);
pub const P1: PartyId = PartyId::new(11);
pub const P2: PartyId = PartyId::new(12);
pub const LF1: LogisticsFirmId = LogisticsFirmId::new(21);
pub const LF2: LogisticsFirmId = LogisticsFirmId::new(22);
/// Collector last-4 values used in fixtures; no error string may contain any of these digits.
pub const LAST4_A: &str = "5678";
pub const LAST4_B: &str = "8765";
/// Collector name on the fixtures' authority letter.
pub const NAME: &str = "Ramesh Kumar";

/// Read-only fake: returns a configured result, counts calls and records what it was asked for.
/// It has no write operation at all.
pub struct FakeLookup {
    result: Result<DoFacts, Error>,
    calls: AtomicUsize,
    asked: Mutex<Option<(Vec<TradeId>, VaultId)>>,
}

impl FakeLookup {
    pub fn new(result: Result<DoFacts, Error>) -> FakeLookup {
        FakeLookup {
            result,
            calls: AtomicUsize::new(0),
            asked: Mutex::new(None),
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn asked(&self) -> Option<(Vec<TradeId>, VaultId)> {
        self.asked.lock().unwrap().clone()
    }
}

impl DoFactsLookup for FakeLookup {
    fn facts(
        &self,
        trade_ids: &[TradeId],
        vault_id: VaultId,
    ) -> impl Future<Output = Result<DoFacts, Error>> + Send {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.asked.lock().unwrap() = Some((trade_ids.to_vec(), vault_id));
        let out = self.result.clone();
        async move { out }
    }
}

impl DoFactsLookup for &FakeLookup {
    fn facts(
        &self,
        trade_ids: &[TradeId],
        vault_id: VaultId,
    ) -> impl Future<Output = Result<DoFacts, Error>> + Send {
        (**self).facts(trade_ids, vault_id)
    }
}

pub fn last4(s: &str) -> AadhaarLast4 {
    AadhaarLast4::parse(s).unwrap()
}

/// An authority letter for `name` with last 4 `l4`.
pub fn letter_for(name: &str, l4: &str) -> AuthorityLetter {
    AuthorityLetter::new(name.to_owned(), last4(l4), "AL-1".to_owned())
}

/// A presented collector `name` with last 4 `l4`.
pub fn presented_for(name: &str, l4: &str) -> Collector {
    Collector::new(name.to_owned(), last4(l4))
}

pub fn bars() -> Vec<BarId> {
    vec![BarId::new(1001), BarId::new(1002), BarId::new(1003)]
}

pub fn totals() -> Totals {
    Totals::new(Qty::from_e4(30_000_000), Money::from_paise(2_100_000_000))
}

/// The allotment for [`bars`]: the [`totals`] weight, allotted amount equal to the invoice net.
pub fn allotment() -> Allotment {
    Allotment::new(bars(), totals().qty, Some(Money::from_paise(2_100_000_000)))
}

/// A trade with a fixed price, issuer `ISS1`, counterparty `P1` and logistics firm `LF1`.
pub fn trade(id: TradeId) -> TradeFacts {
    TradeFacts::new(id, true, ISS1, P1, LF1)
}

/// Facts that pass every check for `ids`.
pub fn valid_facts(ids: &[TradeId]) -> DoFacts {
    DoFacts::new(
        ids.iter().copied().map(trade).collect(),
        Some(allotment()),
        Some(LinkedInvoice::new(
            "INV/25-26/0042".to_owned(),
            bars(),
            totals(),
        )),
        Some(letter_for(NAME, LAST4_A)),
        Some(presented_for(NAME, LAST4_A)),
    )
}

/// A request for `ids` with a matching authority letter and presented collector.
pub fn body(ids: &[TradeId]) -> DoCreate {
    DoCreate::new(ids.to_vec(), VAULT).with_collector(
        Some(presented_for(NAME, LAST4_A)),
        Some(letter_for(NAME, LAST4_A)),
    )
}

/// Runs `DoChecks::checks` for `ids` against a fake returning `facts`; returns the result and call
/// count. The request carries the facts' collector and letter, since `checks` takes them from the
/// request (CR-086).
pub fn run(
    ids: &[TradeId],
    facts: Result<DoFacts, Error>,
) -> (Result<Option<DoWarning>, Error>, usize) {
    let req = match &facts {
        Ok(f) => DoCreate::new(ids.to_vec(), VAULT)
            .with_collector(f.presented_collector.clone(), f.expected_collector.clone()),
        Err(_) => body(ids),
    };
    run_body(&req, facts)
}

/// Runs `DoChecks::checks` for `req` against a fake returning `facts`.
pub fn run_body(
    req: &DoCreate,
    facts: Result<DoFacts, Error>,
) -> (Result<Option<DoWarning>, Error>, usize) {
    let fake = FakeLookup::new(facts);
    let out = block_on(DoChecks::new(&fake).checks(req));
    (out, fake.calls())
}

/// Asserts `res` is `BLOCKED_DO` (2006) with exactly one field `{path, rule}`.
pub fn assert_blocked(res: &Result<Option<DoWarning>, Error>, path: &str, rule: &str) {
    let err = res.as_ref().expect_err("expected BLOCKED_DO");
    assert_eq!(err.code, ErrorCode::BlockedDo, "{err:?}");
    assert_eq!(err.code.num(), 2006);
    assert_eq!(err.fields.len(), 1, "{err:?}");
    assert_eq!(err.fields[0].path, path, "{err:?}");
    assert_eq!(err.fields[0].rule, rule, "{err:?}");
}

/// Asserts `err` is `code` with exactly one field `{path, rule}`.
pub fn assert_code(err: &Error, code: ErrorCode, path: &str, rule: &str) {
    assert_eq!(err.code, code, "{err:?}");
    assert_eq!(err.fields.len(), 1, "{err:?}");
    assert_eq!(err.fields[0].path, path, "{err:?}");
    assert_eq!(err.fields[0].rule, rule, "{err:?}");
}

/// Every collector-bearing string of an error: detail, field paths and rules, and Debug. (Display
/// adds only the code name and number, e.g. `(2006)`.)
pub fn error_text(err: &Error) -> String {
    let mut s = format!("{err:?} {}", err.detail);
    for f in &err.fields {
        s.push_str(&f.path);
        s.push_str(&f.rule);
    }
    s
}

mod checks {
    use std::sync::Arc;

    use async_trait::async_trait;
    use toolaah_do::checks::{
        AadhaarLast4, COLLECTOR_MISMATCH, DoChecks, INVOICE_AMOUNT_MISMATCH,
        INVOICE_AMOUNT_WARN_PAISE, INVOICE_BARS_MISMATCH, INVOICE_TOTALS_MISMATCH,
        INVOICE_UNLINKED, LinkedInvoice, LogisticsFirmId, MIXED_COUNTERPARTY, MIXED_ISSUER,
        MIXED_LOGISTICS, NO_ALLOTMENT, PRICE_UNFIXED, RATE_MISSING, Totals, evaluate,
    };
    use toolaah_ports::{DoCreate, DoService, DoWarning, DocRef, Error, ErrorCode, WriteCtx};
    use toolaah_types::{BarId, DocId, Money, Qty};

    use super::*;

    #[test]
    fn at_fr_89_a() {
        // Fully valid DO passes, single and multi trade.
        assert_eq!(run(&[T1], Ok(valid_facts(&[T1]))), (Ok(None), 1));
        assert_eq!(run(&[T1, T2], Ok(valid_facts(&[T1, T2]))), (Ok(None), 1));

        // No linked invoice number: refused.
        let mut f = valid_facts(&[T1]);
        f.invoice = None;
        assert_blocked(&run(&[T1], Ok(f)).0, "invoice_no", INVOICE_UNLINKED);
        for no in ["", "  ", "\t"] {
            let mut f = valid_facts(&[T1]);
            f.invoice.as_mut().unwrap().invoice_no = no.to_owned();
            assert_blocked(&run(&[T1], Ok(f)).0, "invoice_no", INVOICE_UNLINKED);
        }

        // Allotment comes first: none, or no bars, is refused.
        let mut f = valid_facts(&[T1]);
        f.allotment = None;
        assert_blocked(&run(&[T1], Ok(f)).0, "trade_ids", NO_ALLOTMENT);
        let mut f = valid_facts(&[T1]);
        f.allotment.as_mut().unwrap().bars.clear();
        assert_blocked(&run(&[T1], Ok(f)).0, "trade_ids", NO_ALLOTMENT);

        // Invoice bars must equal the allotted bars: one extra, one missing, one swapped id.
        let mut extra = bars();
        extra.push(BarId::new(1004));
        let mut missing = bars();
        missing.pop();
        let mut swapped = bars();
        swapped[1] = BarId::new(1009);
        let mut twice = bars();
        twice[2] = BarId::new(1001);
        for inv_bars in [extra, missing, swapped, twice] {
            let mut f = valid_facts(&[T1]);
            f.invoice.as_mut().unwrap().bars = inv_bars;
            assert_blocked(&run(&[T1], Ok(f)).0, "invoice.bars", INVOICE_BARS_MISMATCH);
        }

        // Same bars in a different order pass.
        let mut f = valid_facts(&[T1]);
        f.invoice.as_mut().unwrap().bars.reverse();
        assert_eq!(run(&[T1], Ok(f)), (Ok(None), 1));
    }

    #[test]
    fn at_fr_90_a() {
        let base = || valid_facts(&[T1, T2]);
        let cases: Vec<(DoFacts, &str, &str)> = vec![
            {
                let mut f = base();
                f.trades[1].price_fixed = false;
                (f, "trade_ids[1]", PRICE_UNFIXED)
            },
            {
                let mut f = base();
                f.invoice = None;
                (f, "invoice_no", INVOICE_UNLINKED)
            },
            {
                let mut f = base();
                f.invoice.as_mut().unwrap().bars.push(BarId::new(1004));
                (f, "invoice.bars", INVOICE_BARS_MISMATCH)
            },
            {
                let mut f = base();
                f.invoice.as_mut().unwrap().totals.qty = Qty::from_e4(29_999_999);
                (f, "invoice.totals", INVOICE_TOTALS_MISMATCH)
            },
            {
                let mut f = base();
                f.presented_collector = Some(presented_for(NAME, LAST4_B));
                (f, "collector", COLLECTOR_MISMATCH)
            },
            {
                let mut f = base();
                f.expected_collector = None;
                (f, "collector", COLLECTOR_MISMATCH)
            },
            {
                let mut f = base();
                f.presented_collector = None;
                (f, "collector", COLLECTOR_MISMATCH)
            },
            {
                let mut f = base();
                f.expected_collector = None;
                f.presented_collector = None;
                (f, "collector", COLLECTOR_MISMATCH)
            },
        ];
        for (facts, path, rule) in cases {
            let (res, calls) = run(&[T1, T2], Ok(facts.clone()));
            assert_eq!(calls, 1);
            assert_blocked(&res, path, rule);
            // The pure entry point gives the same answer.
            assert_eq!(evaluate(&body(&[T1, T2]), &facts), res);
            let text = error_text(res.as_ref().unwrap_err());
            for d in LAST4_A.chars().chain(LAST4_B.chars()) {
                assert!(!text.contains(d), "collector digit {d} leaked: {text}");
            }
            if rule == COLLECTOR_MISMATCH {
                assert!(
                    !text.chars().any(|c| c.is_ascii_digit()),
                    "collector error has digits: {text}"
                );
            }
        }
        assert_eq!(run(&[T1, T2], Ok(base())), (Ok(None), 1));
    }

    #[test]
    fn at_fr_91_a() {
        let mut f = valid_facts(&[T1, T2]);
        f.trades[1].issuer_id = ISS2;
        assert_blocked(&run(&[T1, T2], Ok(f)).0, "trade_ids[1]", MIXED_ISSUER);

        let mut f = valid_facts(&[T1, T2]);
        f.trades[1].counterparty_id = P2;
        assert_blocked(&run(&[T1, T2], Ok(f)).0, "trade_ids[1]", MIXED_COUNTERPARTY);

        let mut f = valid_facts(&[T1, T2]);
        f.trades[1].logistics_firm = LF2;
        assert_blocked(&run(&[T1, T2], Ok(f)).0, "trade_ids[1]", MIXED_LOGISTICS);

        // The index is into the request, not the lookup's order: T3 is third in the request.
        let mut f = valid_facts(&[T1, T2, T3]);
        f.trades.reverse();
        f.trades[0].issuer_id = ISS2;
        assert_blocked(&run(&[T1, T2, T3], Ok(f)).0, "trade_ids[2]", MIXED_ISSUER);

        // Same issuer, counterparty and firm at two different rates: rates are not in the facts,
        // both trades have a fixed price, and the DO passes (multi-rate is ok).
        let f = valid_facts(&[T1, T2]);
        assert!(f.trades.iter().all(|t| t.price_fixed));
        assert_eq!(run(&[T1, T2], Ok(f)), (Ok(None), 1));
    }

    #[test]
    fn checks_order_is_fixed() {
        let ids = [T1, T2];
        let mut f = valid_facts(&ids);
        // Break every check.
        f.trades[1] = super::TradeFacts::new(T2, false, ISS2, P2, LF2);
        f.trades[0].price_fixed = false;
        f.allotment = None;
        f.invoice = Some(LinkedInvoice::new(
            " ".to_owned(),
            vec![BarId::new(9)],
            Totals::new(Qty::from_e4(1), Money::from_paise(1)),
        ));
        f.expected_collector = None;

        let mut seen = Vec::new();
        let mut step = |f: &DoFacts| {
            let res = evaluate(&body(&ids), f);
            let rule = res.as_ref().map_err(|e| e.fields[0].rule.to_string());
            seen.push(rule.err().unwrap_or_default());
            assert_eq!(run(&ids, Ok(f.clone())).0, res);
        };
        step(&f);
        f.trades[1].issuer_id = ISS1;
        step(&f);
        f.trades[1].counterparty_id = P1;
        step(&f);
        f.trades[1].logistics_firm = LF1;
        step(&f);
        f.trades[0].price_fixed = true;
        f.trades[1].price_fixed = true;
        step(&f);
        f.allotment = Some(allotment());
        step(&f);
        f.invoice.as_mut().unwrap().invoice_no = "INV-7".to_owned();
        step(&f);
        f.invoice.as_mut().unwrap().bars = bars();
        step(&f);
        f.invoice.as_mut().unwrap().totals = totals();
        step(&f);
        f.expected_collector = Some(letter_for(NAME, LAST4_A));
        step(&f);

        assert_eq!(
            seen,
            [
                MIXED_ISSUER,
                MIXED_COUNTERPARTY,
                MIXED_LOGISTICS,
                PRICE_UNFIXED,
                NO_ALLOTMENT,
                INVOICE_UNLINKED,
                INVOICE_BARS_MISMATCH,
                INVOICE_TOTALS_MISMATCH,
                COLLECTOR_MISMATCH,
                "",
            ]
        );
    }

    /// Facts that pass every check, with the invoice net and allotted amount set.
    fn amounts(invoice_net: i64, allotted: Option<i64>) -> DoFacts {
        let mut f = valid_facts(&[T1, T2]);
        f.invoice.as_mut().unwrap().totals.amount = Money::from_paise(invoice_net);
        f.allotment.as_mut().unwrap().amount = allotted.map(Money::from_paise);
        f
    }

    /// `DoChecks::checks` and the pure `evaluate` agree; returns the result.
    fn check_both(f: DoFacts) -> Result<Option<DoWarning>, Error> {
        let ids = [T1, T2];
        let pure = evaluate(&body(&ids), &f);
        assert_eq!(run(&ids, Ok(f)), (pure.clone(), 1));
        pure
    }

    #[test]
    fn cr087_weight_mismatch_blocks_at_rule_8() {
        for qty in [29_999_999, 30_000_001, 0] {
            let mut f = valid_facts(&[T1, T2]);
            f.invoice.as_mut().unwrap().totals.qty = Qty::from_e4(qty);
            let res = check_both(f);
            assert_blocked(&res, "invoice.totals", INVOICE_TOTALS_MISMATCH);
            let mut f = valid_facts(&[T1, T2]);
            f.allotment.as_mut().unwrap().qty = Qty::from_e4(qty);
            assert_blocked(&check_both(f), "invoice.totals", INVOICE_TOTALS_MISMATCH);
        }
        // A weight mismatch blocks whatever the amounts, with or without a rate.
        let mut f = amounts(2_100_000_000, None);
        f.invoice.as_mut().unwrap().totals.qty = Qty::from_e4(1);
        assert_blocked(&check_both(f), "invoice.totals", INVOICE_TOTALS_MISMATCH);
    }

    #[test]
    fn cr087_amount_never_blocks() {
        let cases = [
            (2_100_000_001, Some(2_100_000_000)),
            (0, Some(2_100_000_000)),
            (2_100_000_000, Some(0)),
            (5, Some(270_045_000)),
            (i64::MAX, Some(i64::MIN)),
            (i64::MIN, Some(i64::MAX)),
            (0, None),
            (2_100_000_000, None),
        ];
        for (net, allotted) in cases {
            let res = check_both(amounts(net, allotted));
            assert!(res.is_ok(), "{net} vs {allotted:?}: {res:?}");
        }
        // A warning never hides a block: the first failing check still wins.
        let mut f = amounts(0, Some(2_100_000_000));
        f.presented_collector = Some(presented_for(NAME, LAST4_B));
        assert_blocked(&check_both(f), "collector", COLLECTOR_MISMATCH);
    }

    #[test]
    fn cr087_warns_only_over_100_paise() {
        assert_eq!(INVOICE_AMOUNT_MISMATCH, "invoice_amount_mismatch");
        assert_eq!(INVOICE_AMOUNT_WARN_PAISE, 100);
        let allotted = 270_045_000;
        for diff in [0, 1, 99, 100, -1, -99, -100] {
            let net = allotted + diff;
            assert_eq!(check_both(amounts(net, Some(allotted))), Ok(None), "{diff}");
        }
        for diff in [101, -101, 2_100_000_000, -270_045_000] {
            let net = allotted + diff;
            assert_eq!(
                check_both(amounts(net, Some(allotted))),
                Ok(Some(DoWarning::new(
                    INVOICE_AMOUNT_MISMATCH,
                    Money::from_paise(net),
                    Money::from_paise(allotted),
                ))),
                "{diff}"
            );
        }
        // Extremes do not overflow.
        let w = check_both(amounts(i64::MAX, Some(i64::MIN)))
            .unwrap()
            .unwrap();
        assert_eq!(
            (w.name, w.invoice_net.paise(), w.allotted.map(Money::paise)),
            (INVOICE_AMOUNT_MISMATCH, i64::MAX, Some(i64::MIN))
        );
    }

    #[test]
    fn cr107_missing_rate_warns() {
        assert_eq!(RATE_MISSING, "rate_missing");
        for net in [0, 101, 270_045_101, -5] {
            let res = check_both(amounts(net, None));
            assert_eq!(
                res,
                Ok(Some(DoWarning::without_allotted(
                    RATE_MISSING,
                    Money::from_paise(net)
                ))),
                "{net}"
            );
            let w = res.unwrap().unwrap();
            assert_eq!((w.name, w.allotted), (RATE_MISSING, None), "{net}");
        }
    }

    /// Test-only adapter: the production `impl DoService` belongs to the wave integrator.
    struct PortImpl(DoChecks<FakeLookup>);

    #[async_trait]
    impl DoService for PortImpl {
        async fn checks(&self, body: &DoCreate) -> Result<Option<DoWarning>, Error> {
            self.0.checks(body).await
        }
        async fn pack(&self, _ctx: &WriteCtx, _body: DoCreate) -> Result<DocRef, Error> {
            Err(Error::new(ErrorCode::Internal, "not U1.34"))
        }
        async fn approve(&self, _ctx: &WriteCtx, _id: DocId) -> Result<DocRef, Error> {
            Err(Error::new(ErrorCode::Internal, "not U1.34"))
        }
    }

    /// A caller written only against the port.
    async fn gate(svc: &dyn DoService, body: &DoCreate) -> Result<Option<DoWarning>, Error> {
        svc.checks(body).await
    }

    #[test]
    fn checks_implements_port_against_mock() {
        let ok: Arc<dyn DoService> = Arc::new(PortImpl(DoChecks::new(FakeLookup::new(Ok(
            valid_facts(&[T1, T2]),
        )))));
        assert_eq!(block_on(gate(ok.as_ref(), &body(&[T1, T2]))), Ok(None));

        let mut f = valid_facts(&[T1, T2]);
        f.trades[1].issuer_id = ISS2;
        let blocked: Arc<dyn DoService> = Arc::new(PortImpl(DoChecks::new(FakeLookup::new(Ok(f)))));
        assert_blocked(
            &block_on(gate(blocked.as_ref(), &body(&[T1, T2]))),
            "trade_ids[1]",
            MIXED_ISSUER,
        );

        // The lookup is asked once, for exactly the requested ids and vault.
        let fake = FakeLookup::new(Ok(valid_facts(&[T2, T1])));
        assert_eq!(
            block_on(DoChecks::new(&fake).checks(&body(&[T2, T1]))),
            Ok(None)
        );
        assert_eq!(fake.calls(), 1);
        assert_eq!(fake.asked(), Some((vec![T2, T1], VAULT)));
        // `MockDoService` needs toolaah-ports feature `mock`, which crates/toolaah-do/Cargo.toml
        // does not enable (U0.0/CR-002); that part is skipped and noted in evidence/U1.34.
    }

    #[test]
    fn checks_errors_typed_zero_writes() {
        // Bad input: VALIDATION (1001), no lookup call.
        let (res, calls) = run(&[], Ok(valid_facts(&[])));
        let err = res.unwrap_err();
        assert_code(&err, ErrorCode::Validation, "trade_ids", "min_items");
        assert_eq!(err.code.num(), 1001);
        assert_eq!(calls, 0);
        let (res, calls) = run(&[T1, T2, T1], Ok(valid_facts(&[T1, T2])));
        assert_code(
            &res.unwrap_err(),
            ErrorCode::Validation,
            "trade_ids[2]",
            "duplicate",
        );
        assert_eq!(calls, 0);
        // The pure entry point validates the same way.
        assert_code(
            &evaluate(&body(&[]), &valid_facts(&[])).unwrap_err(),
            ErrorCode::Validation,
            "trade_ids",
            "min_items",
        );

        // Unknown trade: NOT_FOUND (1003).
        let (res, calls) = run(&[T1, T2], Ok(valid_facts(&[T1])));
        let err = res.unwrap_err();
        assert_code(&err, ErrorCode::NotFound, "trade_ids[1]", "not_found");
        assert_eq!(err.code.num(), 1003);
        assert_eq!(calls, 1);

        // Malformed lookup result: INTERNAL (9001).
        let mut extra = valid_facts(&[T1]);
        extra.trades.push(trade(T3));
        let mut dup = valid_facts(&[T1]);
        dup.trades.push(trade(T1));
        for facts in [extra, dup] {
            let (res, calls) = run(&[T1], Ok(facts));
            let err = res.unwrap_err();
            assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
            assert_eq!(err.code.num(), 9001);
            assert_eq!(calls, 1);
        }

        // Lookup errors pass through unchanged.
        for code in [ErrorCode::Busy, ErrorCode::Deadline, ErrorCode::QuorumLost] {
            let mut sent = Error::new(code, "store said no");
            sent.fields.push(toolaah_ports::FieldErr::new("x", "y"));
            let (res, calls) = run(&[T1], Err(sent.clone()));
            assert_eq!(res, Err(sent));
            assert_eq!(calls, 1);
        }

        // Aadhaar last-4: exactly 4 ASCII digits; errors never echo the input.
        assert_eq!(format!("{:?}", last4("0912")), "AadhaarLast4(\"0912\")");
        for bad in [
            "",
            "123",
            "12a4",
            "123456789012",
            "12345",
            "１２３４",
            " 1234",
        ] {
            let err = AadhaarLast4::parse(bad).unwrap_err();
            assert_code(
                &err,
                ErrorCode::Validation,
                "collector",
                "aadhaar_last4_format",
            );
            // The only digit allowed is the `4` in the fixed rule name.
            let text = error_text(&err).replace("aadhaar_last4_format", "");
            assert!(
                !text.chars().any(|c| c.is_ascii_digit()),
                "input echoed: {text}"
            );
            assert!(
                bad.is_empty() || !text.contains(bad),
                "input echoed: {text}"
            );
        }
        assert_eq!(std::mem::size_of::<AadhaarLast4>(), 4);
        assert_eq!(LogisticsFirmId::new(5).get(), 5);
        // Every failing path above made at most one lookup call; `FakeLookup` has no write method.
    }

    /// No collector digit, and no digit at all, in a rule 9 error.
    fn assert_collector_blocked(res: &Result<Option<DoWarning>, Error>) {
        assert_blocked(res, "collector", COLLECTOR_MISMATCH);
        let text = error_text(res.as_ref().unwrap_err());
        assert!(
            !text.chars().any(|c| c.is_ascii_digit()),
            "collector error has digits: {text}"
        );
    }

    /// Facts and request with this letter and presented collector.
    fn with(letter: Option<AuthorityLetter>, presented: Option<Collector>) -> (DoCreate, DoFacts) {
        let mut f = valid_facts(&[T1]);
        f.expected_collector = letter.clone();
        f.presented_collector = presented.clone();
        let req = DoCreate::new(vec![T1], VAULT).with_collector(presented, letter);
        (req, f)
    }

    #[test]
    fn cr086_ac2_no_letter_blocks() {
        let (req, f) = with(None, Some(presented_for(NAME, "0912")));
        assert_collector_blocked(&evaluate(&req, &f));
        assert_collector_blocked(&run_body(&req, Ok(f)).0);
    }

    #[test]
    fn cr086_ac3_id_alone_is_not_authority() {
        // A presented collector with a valid last 4 and no letter.
        let req =
            DoCreate::new(vec![T1], VAULT).with_collector(Some(presented_for(NAME, "0912")), None);
        assert_collector_blocked(&run_body(&req, Ok(valid_facts(&[T1]))).0);
        // A letter with no presented collector.
        let req =
            DoCreate::new(vec![T1], VAULT).with_collector(None, Some(letter_for(NAME, "0912")));
        assert_collector_blocked(&run_body(&req, Ok(valid_facts(&[T1]))).0);
        // Neither.
        let req = DoCreate::new(vec![T1], VAULT);
        assert_collector_blocked(&run_body(&req, Ok(valid_facts(&[T1]))).0);
    }

    #[test]
    fn cr086_ac4_mismatches_block() {
        let blocked = [
            ("Ramesh Kumar", "0912", "Ramesh Kumari", "0912"),
            ("R. Kumar", "0912", "R Kumar", "0912"),
            ("RameshKumar", "0912", "Ramesh Kumar", "0912"),
            ("Ramesh Kumar", "0912", "Ramesh Kumar", "0913"),
        ];
        for (letter, l4, name, p4) in blocked {
            let (req, f) = with(Some(letter_for(letter, l4)), Some(presented_for(name, p4)));
            assert_collector_blocked(&evaluate(&req, &f));
            assert_collector_blocked(&run_body(&req, Ok(f)).0);
        }
        let pass = [
            ("Ramesh  Kumar", " ramesh kumar "),
            ("RAMESH KUMAR", "ramesh\tkumar"),
            ("Ramesh\u{2003}Kumar", "ramesh \n kumar"),
        ];
        for (letter, name) in pass {
            let (req, f) = with(
                Some(letter_for(letter, "0912")),
                Some(presented_for(name, "0912")),
            );
            assert_eq!(evaluate(&req, &f), Ok(None), "{letter:?} vs {name:?}");
            assert_eq!(run_body(&req, Ok(f)), (Ok(None), 1));
        }
    }

    #[test]
    fn cr086_ac5_lookup_collectors_are_overwritten() {
        // The lookup returns a matching letter and collector; the request has neither.
        let req = DoCreate::new(vec![T1], VAULT);
        let (res, calls) = run_body(&req, Ok(valid_facts(&[T1])));
        assert_eq!(calls, 1);
        assert_collector_blocked(&res);
        // The lookup's matching pair never replaces a mismatching request.
        let req = DoCreate::new(vec![T1], VAULT).with_collector(
            Some(presented_for(NAME, LAST4_B)),
            Some(letter_for(NAME, LAST4_A)),
        );
        assert_collector_blocked(&run_body(&req, Ok(valid_facts(&[T1]))).0);
        // A matching request passes even when the lookup has no collectors.
        let mut f = valid_facts(&[T1]);
        f.expected_collector = None;
        f.presented_collector = None;
        assert_eq!(run_body(&body(&[T1]), Ok(f)), (Ok(None), 1));
    }

    #[test]
    fn cr086_last4_masked() {
        assert_eq!(last4("0912").masked(), "****0912");
        assert_eq!(last4("0912").digits(), "0912");
        assert_eq!(
            format!("{:?}", presented_for(NAME, "0912")),
            "Collector { name: \"Ramesh Kumar\", aadhaar_last4: AadhaarLast4(\"0912\") }"
        );
    }
}
