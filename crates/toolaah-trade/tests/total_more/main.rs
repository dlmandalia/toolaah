//! U1.16 tests: `TotalMore::total` (FR-70) and `TotalMore::more` (FR-71) against a mocked store.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); the mock closures return it.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::{mock, predicate};
use toolaah_ports::{
    Error, ErrorCode, IstDate, PricingType, ReallotState, Side, Source, Trade, TradeCreate,
    UnitQty, UtcTime, WriteCtx,
};
use toolaah_trade::total_more::{SetQty, StoredTrade, TotalMore, TotalMoreStore};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

mock! {
    pub Store {}
    #[async_trait]
    impl TotalMoreStore for Store {
        async fn read(&self, id: TradeId) -> Result<Option<StoredTrade>, Error>;
        async fn set_qty(
            &self,
            id: TradeId,
            expected: Version,
            qty: Qty,
            peti: u32,
        ) -> Result<SetQty, Error>;
        async fn insert(&self, body: TradeCreate) -> Result<Trade, Error>;
    }
}

/// Runs a future that never waits on I/O (the mock resolves at once).
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Silver peti: 30 kg at 1e-4 kg (sql/0001 `commodity`).
const PETI: i64 = 300_000;
const ID: TradeId = TradeId::new(42);

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Wa, "919800000001")
}

/// A silver trade of `peti` peti with every optional term set.
fn trade(peti: i64, version: Version) -> Trade {
    let mut body = TradeCreate::new(
        Side::Sell,
        PricingType::FixedMcx,
        "physical",
        PartyId::new(7),
        CommodityId::new(2),
        UnitQty::new(Qty::from_e4(peti * PETI), "kg"),
    );
    body.premium_paise = Some(Money::from_paise(15_000));
    body.mcx_paise = Some(Money::from_paise(9_100_000));
    body.gst_incl_price_paise = Some(Money::from_paise(9_400_000));
    body.duty_inr_per_unit_paise = Some(Money::from_paise(12_00));
    body.spot_usd_oz_e4 = Some(305_000);
    body.spot_prem_usd_oz_e4 = Some(1_500);
    body.fx_usd_inr_e4 = Some(845_000);
    body.promised_date = Some(IstDate::from_utc(UtcTime::from_unix_micros(
        1_764_000_000_000_000,
    )));
    Trade::new(ID, "T-0042", version, ReallotState::Done, body)
}

fn stored(trade: Trade, void: bool, package_qty: Option<Qty>) -> StoredTrade {
    StoredTrade {
        trade,
        void,
        package_qty,
    }
}

/// Six live silver peti at version 1.
fn six_peti() -> StoredTrade {
    stored(trade(6, Version::INITIAL), false, Some(Qty::from_e4(PETI)))
}

/// A store that returns `row` on read and expects no write.
fn read_only(row: Option<StoredTrade>) -> MockStore {
    let mut store = MockStore::new();
    store
        .expect_read()
        .with(predicate::eq(ID))
        .times(1)
        .return_once(move |_| Ok(row));
    store.expect_set_qty().never();
    store.expect_insert().never();
    store
}

/// (case, row, expected, peti, code, field) for one `total` rejection.
type TotalCase = (
    &'static str,
    Option<StoredTrade>,
    Version,
    u32,
    ErrorCode,
    Option<&'static str>,
);
/// (case, row, peti, code, field) for one `more` rejection.
type MoreCase = (
    &'static str,
    Option<StoredTrade>,
    u32,
    ErrorCode,
    Option<&'static str>,
);

fn has_field(err: &Error, path: &str) -> bool {
    err.fields.iter().any(|f| f.path == path)
}

#[test]
fn total_more_at_fr_70_a() {
    // Total 10, 6 booked: +4 peti, written once.
    let mut store = MockStore::new();
    store
        .expect_read()
        .times(1)
        .return_once(|_| Ok(Some(six_peti())));
    store
        .expect_set_qty()
        .with(
            predicate::eq(ID),
            predicate::eq(Version::INITIAL),
            predicate::eq(Qty::from_e4(3_000_000)),
            predicate::eq(10u32),
        )
        .times(1)
        .returning(|_, _, qty, _| {
            let mut t = trade(6, Version::new(2));
            t.qty = UnitQty::new(qty, "kg");
            Ok(SetQty::Updated(Box::new(t)))
        });
    store.expect_insert().never();
    let out =
        block_on(TotalMore::new(store).total(&ctx(), ID, Version::INITIAL, 10)).expect("total 10");
    assert_eq!(out.qty.value, Qty::from_e4(3_000_000));
    assert_eq!(out.qty.value.e4() - 6 * PETI, 4 * PETI);
    assert_eq!(out.version, Version::INITIAL.next().expect("next"));
    let mut rest = out.clone();
    rest.qty = trade(6, Version::new(2)).qty;
    assert_eq!(rest, trade(6, Version::new(2)));

    // Total 6, 6 booked: nothing missing, no write, trade unchanged.
    let store = read_only(Some(six_peti()));
    let out =
        block_on(TotalMore::new(store).total(&ctx(), ID, Version::INITIAL, 6)).expect("total 6");
    assert_eq!(out, trade(6, Version::INITIAL));
}

#[test]
fn total_more_at_fr_71_a() {
    // 10 more on a 6-peti trade: one new trade of 10, the source is never written.
    let src = trade(6, Version::INITIAL);
    let mut store = MockStore::new();
    store
        .expect_read()
        .times(1)
        .return_once(|_| Ok(Some(six_peti())));
    store.expect_set_qty().never();
    let seen = src.clone();
    store
        .expect_insert()
        .times(1)
        .withf(move |b| {
            b.qty == UnitQty::new(Qty::from_e4(3_000_000), "kg")
                && b.side == seen.side
                && b.pricing_type == seen.pricing_type
                && b.trade_type == seen.trade_type
                && b.counterparty_id == seen.counterparty_id
                && b.commodity_id == seen.commodity_id
                && b.premium_paise == seen.premium_paise
                && b.mcx_paise == seen.mcx_paise
                && b.gst_incl_price_paise == seen.gst_incl_price_paise
                && b.duty_inr_per_unit_paise == seen.duty_inr_per_unit_paise
                && b.spot_usd_oz_e4 == seen.spot_usd_oz_e4
                && b.spot_prem_usd_oz_e4 == seen.spot_prem_usd_oz_e4
                && b.fx_usd_inr_e4 == seen.fx_usd_inr_e4
                && b.promised_date == seen.promised_date
        })
        .returning(|b| {
            Ok(Trade::new(
                TradeId::new(43),
                "T-0043",
                Version::INITIAL,
                ReallotState::Pending,
                b,
            ))
        });
    let out = block_on(TotalMore::new(store).more(&ctx(), ID, 10)).expect("10 more");
    assert_eq!(out.id, TradeId::new(43));
    assert_eq!(out.qty, UnitQty::new(Qty::from_e4(3_000_000), "kg"));
    assert!(src.promised_date.is_some() && src.mcx_paise.is_some());
}

#[test]
fn total_more_implements_port_against_mock() {
    let mut store = MockStore::new();
    store
        .expect_read()
        .times(2)
        .returning(|_| Ok(Some(six_peti())));
    store.expect_set_qty().times(1).returning(|_, v, qty, _| {
        let mut t = trade(6, v.next().expect("next"));
        t.qty = UnitQty::new(qty, "kg");
        Ok(SetQty::Updated(Box::new(t)))
    });
    store.expect_insert().times(1).returning(|b| {
        Ok(Trade::new(
            TradeId::new(43),
            "T-0043",
            Version::INITIAL,
            ReallotState::Pending,
            b,
        ))
    });
    let svc = TotalMore::new(store);

    let total: Result<Trade, Error> = block_on(svc.total(&ctx(), ID, Version::INITIAL, 8));
    let total = total.expect("total 8");
    assert_eq!(total.version, Version::new(2));
    assert_eq!(total.qty.value, Qty::from_e4(8 * PETI));

    let more: Result<Trade, Error> = block_on(svc.more(&ctx(), ID, 2));
    let more = more.expect("2 more");
    assert_eq!(more.version, Version::INITIAL);
    assert_eq!(more.qty.value, Qty::from_e4(2 * PETI));
}

#[test]
fn total_more_errors_typed_zero_writes() {
    let ok_row = || Some(six_peti());
    let no_size = || Some(stored(trade(6, Version::INITIAL), false, None));
    let void = || {
        Some(stored(
            trade(6, Version::INITIAL),
            true,
            Some(Qty::from_e4(PETI)),
        ))
    };
    let huge = || {
        Some(stored(
            trade(6, Version::INITIAL),
            false,
            Some(Qty::from_e4(i64::MAX / 2)),
        ))
    };
    let at_max = || {
        Some(stored(
            trade(6, Version::new(i32::MAX)),
            false,
            Some(Qty::from_e4(PETI)),
        ))
    };

    let total_cases: Vec<TotalCase> = vec![
        (
            "unknown id",
            None,
            Version::INITIAL,
            10,
            ErrorCode::NotFound,
            None,
        ),
        (
            "stale version",
            ok_row(),
            Version::new(9),
            10,
            ErrorCode::VersionStale,
            None,
        ),
        (
            "void trade",
            void(),
            Version::INITIAL,
            10,
            ErrorCode::Validation,
            Some("id"),
        ),
        (
            "no package size",
            no_size(),
            Version::INITIAL,
            10,
            ErrorCode::Validation,
            Some("peti"),
        ),
        (
            "overflow",
            huge(),
            Version::INITIAL,
            10,
            ErrorCode::Validation,
            Some("peti"),
        ),
        (
            "below booked",
            ok_row(),
            Version::INITIAL,
            4,
            ErrorCode::Validation,
            Some("peti"),
        ),
        (
            "version overflow",
            at_max(),
            Version::new(i32::MAX),
            10,
            ErrorCode::Internal,
            None,
        ),
    ];
    for (case, row, expected, peti, code, field) in total_cases {
        let err = block_on(TotalMore::new(read_only(row)).total(&ctx(), ID, expected, peti))
            .expect_err(case);
        assert_eq!(err.code, code, "total: {case}");
        if let Some(f) = field {
            assert!(has_field(&err, f), "total: {case} names {f}");
        }
    }

    let more_cases: Vec<MoreCase> = vec![
        ("unknown id", None, 10, ErrorCode::NotFound, None),
        ("void trade", void(), 10, ErrorCode::Validation, Some("id")),
        (
            "no package size",
            no_size(),
            10,
            ErrorCode::Validation,
            Some("peti"),
        ),
        ("overflow", huge(), 10, ErrorCode::Validation, Some("peti")),
    ];
    for (case, row, peti, code, field) in more_cases {
        let err = block_on(TotalMore::new(read_only(row)).more(&ctx(), ID, peti)).expect_err(case);
        assert_eq!(err.code, code, "more: {case}");
        if let Some(f) = field {
            assert!(has_field(&err, f), "more: {case} names {f}");
        }
    }

    // peti 0 is refused before the store is touched.
    let mut store = MockStore::new();
    store.expect_read().never();
    store.expect_set_qty().never();
    store.expect_insert().never();
    let svc = TotalMore::new(store);
    let err = block_on(svc.total(&ctx(), ID, Version::INITIAL, 0)).expect_err("total 0");
    assert_eq!(err.code, ErrorCode::Validation);
    assert!(has_field(&err, "peti"));
    let err = block_on(svc.more(&ctx(), ID, 0)).expect_err("0 more");
    assert_eq!(err.code, ErrorCode::Validation);
    assert!(has_field(&err, "peti"));

    // A store error on read comes back unchanged, with no write.
    for op in ["total", "more"] {
        let mut store = MockStore::new();
        store
            .expect_read()
            .times(1)
            .returning(|_| Err(Error::new(ErrorCode::Busy, "permit full")));
        store.expect_set_qty().never();
        store.expect_insert().never();
        let svc = TotalMore::new(store);
        let err = match op {
            "total" => block_on(svc.total(&ctx(), ID, Version::INITIAL, 10)),
            _ => block_on(svc.more(&ctx(), ID, 10)),
        }
        .expect_err(op);
        assert_eq!(err.code, ErrorCode::Busy, "{op}: store error on read");
    }

    // A stale report from the conditional write is VERSION_STALE; insert is never called.
    let mut store = MockStore::new();
    store
        .expect_read()
        .times(1)
        .return_once(|_| Ok(Some(six_peti())));
    store
        .expect_set_qty()
        .times(1)
        .returning(|_, _, _, _| Ok(SetQty::Stale));
    store.expect_insert().never();
    let err = block_on(TotalMore::new(store).total(&ctx(), ID, Version::INITIAL, 10))
        .expect_err("stale write");
    assert_eq!(err.code, ErrorCode::VersionStale);

    // DUPLICATE_HELD from the insert is returned unchanged; the source is never written.
    let mut store = MockStore::new();
    store
        .expect_read()
        .times(1)
        .return_once(|_| Ok(Some(six_peti())));
    store.expect_set_qty().never();
    store
        .expect_insert()
        .times(1)
        .returning(|_| Err(Error::new(ErrorCode::DuplicateHeld, "trade_dup_key_uq")));
    let err = block_on(TotalMore::new(store).more(&ctx(), ID, 10)).expect_err("dup held");
    assert_eq!(err.code, ErrorCode::DuplicateHeld);
}
