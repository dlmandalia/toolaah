//! Every failure point gives a typed code and leaves the committed state unchanged (04-lld/00-error-codes §3).

use std::sync::Arc;

use toolaah_delivery::extra_short::{ExtraRates, ExtraShort, TradeRow};
use toolaah_ports::{Error, ErrorCode, Side, Tx, UnitQty};
use toolaah_types::{Money, Qty, TradeId};

use crate::{
    Fake, Faults, MockDb, MockStore, MockTx, R2, T1, assert_err, block_on, ctx, err, kg, rates,
    trade,
};

/// Runs one call on a fake holding `row`, asserts the code and that nothing committed changed.
#[allow(clippy::too_many_arguments)]
fn fake_case(
    name: &str,
    row: TradeRow,
    extra: ExtraRates,
    faults: impl FnOnce(&mut Faults),
    id: TradeId,
    delivered: UnitQty,
    is_final: bool,
    code: ErrorCode,
    field: Option<&str>,
) -> Error {
    let fake = Fake::with_trade(row, extra);
    fake.faults(faults);
    let before = fake.committed();
    let res = block_on(fake.core().extra_short(&ctx(), id, delivered, is_final));
    let e = res.expect_err(name);
    assert_err(&e, code, field);
    assert_eq!(fake.committed(), before, "{name}: committed state changed");
    e
}

fn no_faults(_: &mut Faults) {}

#[test]
fn extra_short_errors_typed_zero_writes() {
    let buy = || trade(Side::Buy);

    // delivered 0 and negative: VALIDATION before any port call.
    for v in [0, -1] {
        fake_case(
            "delivered<=0",
            buy(),
            rates(Some(R2)),
            no_faults,
            T1,
            kg(v),
            true,
            ErrorCode::Validation,
            Some("delivered"),
        );
        let mut db = MockDb::new();
        db.expect_tx().never();
        let mut store = MockStore::new();
        store.expect_lock_trade().never();
        store.expect_extra_rates().never();
        store.expect_save().never();
        let core = ExtraShort::new(store, Arc::new(db));
        let e = block_on(core.extra_short(&ctx(), T1, kg(v), true)).unwrap_err();
        assert_err(&e, ErrorCode::Validation, Some("delivered"));
    }

    // db.tx() fails: returned unchanged.
    let e = fake_case(
        "tx",
        buy(),
        rates(Some(R2)),
        |f| f.tx = Some(err(ErrorCode::QuorumLost)),
        T1,
        kg(72_000),
        true,
        ErrorCode::QuorumLost,
        None,
    );
    assert_eq!(e, err(ErrorCode::QuorumLost));

    // lock_trade fails: returned unchanged.
    let e = fake_case(
        "lock",
        buy(),
        rates(Some(R2)),
        |f| f.lock = Some(err(ErrorCode::RetryExhausted)),
        T1,
        kg(72_000),
        true,
        ErrorCode::RetryExhausted,
        None,
    );
    assert_eq!(e, err(ErrorCode::RetryExhausted));

    // Unknown trade.
    fake_case(
        "unknown",
        buy(),
        rates(Some(R2)),
        no_faults,
        TradeId::new(99),
        kg(72_000),
        true,
        ErrorCode::NotFound,
        None,
    );

    // Void trade.
    let mut void = buy();
    void.void = true;
    fake_case(
        "void",
        void,
        rates(Some(R2)),
        no_faults,
        T1,
        kg(72_000),
        true,
        ErrorCode::Validation,
        None,
    );

    // Already settled after an earlier extra, then after an earlier short: no second save.
    for (first, is_final) in [(72_000, false), (68_000, true)] {
        let fake = Fake::with_trade(buy(), rates(Some(R2)));
        block_on(fake.core().extra_short(&ctx(), T1, kg(first), is_final)).unwrap();
        assert_eq!(fake.saved().len(), 1);
        let before = fake.committed();
        for (again, again_final) in [(72_000, true), (68_000, true)] {
            let e =
                block_on(fake.core().extra_short(&ctx(), T1, kg(again), again_final)).unwrap_err();
            assert_err(&e, ErrorCode::Validation, Some("trade_id"));
            assert!(
                e.fields.iter().any(|f| f.rule == "already_settled"),
                "{e:?}"
            );
            assert_eq!(fake.committed(), before);
        }
    }
    let mut settled = buy();
    settled.settled = true;
    fake_case(
        "settled",
        settled,
        rates(Some(R2)),
        no_faults,
        T1,
        kg(72_000),
        true,
        ErrorCode::Validation,
        Some("trade_id"),
    );

    // Unit mismatch: grams against a kg trade.
    fake_case(
        "unit",
        buy(),
        rates(Some(R2)),
        no_faults,
        T1,
        UnitQty::new(Qty::from_e4(72_000), "g"),
        true,
        ErrorCode::Validation,
        Some("delivered.unit_code"),
    );

    // rate_basis 0 is a broken store contract.
    let mut no_basis = buy();
    no_basis.rate_basis = Qty::from_e4(0);
    fake_case(
        "basis",
        no_basis,
        rates(Some(R2)),
        no_faults,
        T1,
        kg(72_000),
        true,
        ErrorCode::Internal,
        None,
    );

    // Extra with neither an invoice extra rate nor a delivery-day rate.
    let none = ExtraRates {
        invoice_extra: None,
        delivery_day: None,
    };
    fake_case(
        "no rates",
        buy(),
        none,
        no_faults,
        T1,
        kg(72_000),
        false,
        ErrorCode::Validation,
        Some("rate"),
    );

    // Short-final on an unpriced trade.
    let mut unpriced = buy();
    unpriced.rate = None;
    fake_case(
        "unpriced",
        unpriced,
        rates(Some(R2)),
        no_faults,
        T1,
        kg(68_000),
        true,
        ErrorCode::Validation,
        Some("rate"),
    );

    // Overflow: huge extra at a huge rate, and a huge short at a huge rate.
    let huge = ExtraRates {
        invoice_extra: Some(Money::from_paise(i64::MAX)),
        delivery_day: None,
    };
    let e = fake_case(
        "overflow extra",
        buy(),
        huge,
        no_faults,
        T1,
        kg(i64::MAX),
        true,
        ErrorCode::Validation,
        Some("delivered"),
    );
    assert!(e.fields.iter().any(|f| f.rule == "overflow"), "{e:?}");
    let mut big = buy();
    big.qty = UnitQty::new(Qty::from_e4(i64::MAX), "kg");
    big.rate = Some(Money::from_paise(i64::MAX));
    fake_case(
        "overflow short",
        big,
        rates(Some(R2)),
        no_faults,
        T1,
        kg(1),
        true,
        ErrorCode::Validation,
        Some("delivered"),
    );

    // extra_rates fails: returned unchanged, no save.
    let e = fake_case(
        "rates",
        buy(),
        rates(Some(R2)),
        |f| f.rates = Some(err(ErrorCode::Deadline)),
        T1,
        kg(72_000),
        true,
        ErrorCode::Deadline,
        None,
    );
    assert_eq!(e, err(ErrorCode::Deadline));

    // save fails with VERSION_STALE or INTERNAL: returned unchanged, no commit.
    for code in [ErrorCode::VersionStale, ErrorCode::Internal] {
        let e = fake_case(
            "save",
            buy(),
            rates(Some(R2)),
            |f| f.save = Some(err(code)),
            T1,
            kg(72_000),
            true,
            code,
            None,
        );
        assert_eq!(e, err(code));
    }

    // commit fails: returned unchanged.
    let e = fake_case(
        "commit",
        buy(),
        rates(Some(R2)),
        |f| f.commit = Some(err(ErrorCode::Held)),
        T1,
        kg(68_000),
        true,
        ErrorCode::Held,
        None,
    );
    assert_eq!(e, err(ErrorCode::Held));

    // Mocks: each failure stops the flow; later calls never run.
    let mock_case = |delivered: i64,
                     is_final: bool,
                     setup: &dyn Fn(&mut MockDb, &mut MockStore, &mut MockTx),
                     want: Error| {
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        setup(&mut db, &mut store, &mut tx);
        db.expect_tx()
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        let core = ExtraShort::new(store, Arc::new(db));
        let e = block_on(core.extra_short(&ctx(), T1, kg(delivered), is_final)).unwrap_err();
        assert_eq!(e, want);
    };
    // lock_trade error: no rates, no save, no commit.
    mock_case(
        72_000,
        true,
        &|_, s, t| {
            s.expect_lock_trade()
                .times(1)
                .returning(|_, _| Err(err(ErrorCode::RetryExhausted)));
            s.expect_extra_rates().never();
            s.expect_save().never();
            t.expect_commit().never();
        },
        err(ErrorCode::RetryExhausted),
    );
    // extra_rates error: no save, no commit.
    mock_case(
        72_000,
        true,
        &|_, s, t| {
            s.expect_lock_trade()
                .returning(|_, _| Ok(Some(trade(Side::Buy))));
            s.expect_extra_rates()
                .times(1)
                .returning(|_, _| Err(err(ErrorCode::Deadline)));
            s.expect_save().never();
            t.expect_commit().never();
        },
        err(ErrorCode::Deadline),
    );
    // save VERSION_STALE: no commit.
    mock_case(
        68_000,
        true,
        &|_, s, t| {
            s.expect_lock_trade()
                .returning(|_, _| Ok(Some(trade(Side::Buy))));
            s.expect_extra_rates().never();
            t.expect_execute().times(1).returning(|_, _| Ok(1));
            s.expect_save()
                .times(1)
                .returning(|_, _, _| Err(err(ErrorCode::VersionStale)));
            t.expect_commit().never();
        },
        err(ErrorCode::VersionStale),
    );
    // Unknown, void, settled, unit, basis, unpriced: no save, no commit.
    for row in [
        None,
        Some(TradeRow {
            void: true,
            ..trade(Side::Buy)
        }),
        Some(TradeRow {
            settled: true,
            ..trade(Side::Buy)
        }),
        Some(TradeRow {
            rate_basis: Qty::from_e4(0),
            ..trade(Side::Buy)
        }),
        Some(TradeRow {
            rate: None,
            ..trade(Side::Buy)
        }),
    ] {
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        tx.expect_commit().never();
        db.expect_tx()
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        store.expect_lock_trade().return_once(move |_, _| Ok(row));
        store.expect_extra_rates().never();
        store.expect_save().never();
        let core = ExtraShort::new(store, Arc::new(db));
        assert!(block_on(core.extra_short(&ctx(), T1, kg(68_000), true)).is_err());
    }
    // commit error is returned unchanged.
    mock_case(
        68_000,
        true,
        &|_, s, t| {
            s.expect_lock_trade()
                .returning(|_, _| Ok(Some(trade(Side::Buy))));
            t.expect_execute().times(1).returning(|_, _| Ok(1));
            s.expect_save().times(1).returning(|_, _, _| Ok(()));
            t.expect_commit()
                .times(1)
                .returning(|| Err(err(ErrorCode::Held)));
        },
        err(ErrorCode::Held),
    );
}
