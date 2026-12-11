// U1.18 visible tests. Full names are `receipt::<name>` so the issue's
// `cargo nextest run -p toolaah-stock -E 'test(/receipt/)'` selects them.

mod fake;
mod fixture;

mod receipt {
    // Results carry the fixed port `Error` (04-lld/00-error-codes §1).
    #![allow(clippy::result_large_err)]

    use std::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use toolaah_ports::{BarIn, Error, ErrorCode, Source, StockService, UnitQty, WriteCtx};
    use toolaah_stock::receipt::{ReceiptContext, ReceiptService};
    use toolaah_types::{BarId, CommodityId, Qty, ReceiptId, TradeId};

    use super::fake::{AG, AU, FakeStore};
    use super::fixture;

    type TestResult = Result<(), String>;

    /// Std-only block-on; tokio is not a dependency.
    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = std::pin::pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
            std::thread::yield_now();
        }
    }

    fn assert_send<T: Send>(_: &T) {}

    fn ctx() -> WriteCtx {
        WriteCtx::new(Source::Ui, "ui")
    }

    /// The trade every receipt names; the fake context answers for any id.
    const TRADE: TradeId = TradeId::new(9);

    /// A bar of brand `ACME` with no declared weight; [`sent`] adds it.
    fn bar(bar_no: &str, value: i64, unit: &str) -> BarIn {
        let mut bar = BarIn::new(bar_no, UnitQty::new(Qty::from_e4(value), unit));
        bar.brand = Some("ACME".to_owned());
        bar
    }

    /// `bars` with each missing `declared_weight` taken from the store's declared list by position;
    /// a bar past the end of that list is sent without one.
    fn sent(store: &FakeStore, mut bars: Vec<BarIn>) -> Vec<BarIn> {
        for (bar, declared) in bars.iter_mut().zip(store.declared()) {
            if bar.declared_weight.is_none() {
                bar.declared_weight = Some(declared);
            }
        }
        bars
    }

    fn service(store: &FakeStore) -> ReceiptService<FakeStore> {
        ReceiptService::new(store.clone())
    }

    /// The error of `r`, or a test failure naming `what`.
    fn err_of<T: std::fmt::Debug>(r: Result<T, Error>, what: &str) -> Result<Error, String> {
        match r {
            Err(e) => Ok(e),
            Ok(v) => Err(format!("{what}: expected an error, got Ok({v:?})")),
        }
    }

    fn paths(e: &Error) -> Vec<String> {
        e.fields.iter().map(|f| f.path.to_string()).collect()
    }

    #[test]
    fn at_fr_15_a() -> TestResult {
        let cases = fixture::fr_15_cases()?;
        assert_eq!(cases.len(), 3, "fr-15-tolerance.json has 3 cases");
        for case in &cases {
            let id = match case.commodity.as_str() {
                "silver" => AG,
                "gold" => AU,
                other => return Err(format!("unknown commodity {other}")),
            };
            assert_eq!(case.tolerance.1, case.expected_qty.1, "{}", case.name);
            let store = FakeStore::new();
            store.add_commodity(id, &case.tolerance.1, case.tolerance.0);
            store.set_context(id, &case.expected_qty.1, &[case.expected_qty.0]);
            let svc = service(&store);

            let off = UnitQty::new(Qty::from_e4(case.off.0), case.off.1.as_str());
            let got = block_on(svc.receipt(
                &ctx(),
                TRADE,
                sent(
                    &store,
                    vec![bar(&case.bar_no, case.weight.0, &case.weight.1)],
                ),
            ));
            match case.expected.as_str() {
                "blocked" => {
                    let e = err_of(got, &case.name)?;
                    assert_eq!(e.code, ErrorCode::WeightTolerance, "{}", case.name);
                    assert_eq!(e.code.num(), 2004, "{}", case.name);
                    assert_eq!(paths(&e), ["bars[0].weight"], "{}", case.name);
                    assert_eq!(store.save_calls(), 0, "{}", case.name);
                    let e = err_of(svc.tolerance(id, &off), &case.name)?;
                    assert_eq!(e.code, ErrorCode::WeightTolerance, "{}", case.name);
                }
                "accepted" => {
                    assert!(got.is_ok(), "{}: {got:?}", case.name);
                    assert_eq!(store.save_calls(), 1, "{}", case.name);
                    assert_eq!(svc.tolerance(id, &off), Ok(()), "{}", case.name);
                }
                other => return Err(format!("unknown expectation {other}")),
            }
        }

        // Ag 300000 declared, 300011 received (kg, tolerance 10) blocks.
        let store = FakeStore::new();
        store.set_context(AG, "kg", &[300_000]);
        let svc = service(&store);
        let e = err_of(
            block_on(svc.receipt(
                &ctx(),
                TRADE,
                sent(&store, vec![bar("AG-1", 300_011, "kg")]),
            )),
            "ag 11 off",
        )?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);

        // Exactly at the limit passes, both by the port call and through a receipt.
        let store = FakeStore::new();
        let svc = service(&store);
        let g = |v: i64| UnitQty::new(Qty::from_e4(v), "g");
        assert_eq!(svc.tolerance(AU, &g(10_000)), Ok(()));
        assert_eq!(svc.tolerance(AU, &g(-10_000)), Ok(()));
        assert_eq!(svc.tolerance(AU, &g(-9_000)), Ok(()));
        assert_eq!(svc.tolerance(AU, &g(0)), Ok(()));
        let e = err_of(svc.tolerance(AU, &g(10_001)), "10001 off")?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);
        let e = err_of(svc.tolerance(AU, &g(-10_001)), "-10001 off")?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);
        let e = err_of(svc.tolerance(AU, &g(i64::MIN)), "i64::MIN off")?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);
        store.set_context(AU, "g", &[10_000_000]);
        let got = block_on(svc.receipt(
            &ctx(),
            TRADE,
            sent(&store, vec![bar("AU-L", 10_010_000, "g")]),
        ));
        assert!(got.is_ok(), "exactly at limit: {got:?}");

        // A g weight for a kg commodity is a unit mismatch.
        let e = err_of(svc.tolerance(AG, &g(5)), "unit mismatch")?;
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["weight"]);

        // Unknown commodity.
        let e = err_of(svc.tolerance(CommodityId::new(99), &g(0)), "unknown")?;
        assert_eq!(e.code, ErrorCode::NotFound);
        Ok(())
    }

    #[test]
    fn at_fr_51_a() -> TestResult {
        let store = FakeStore::new();
        store.set_context(AU, "g", &[10_000_000, 50_000_000, 10_000_000]);
        let svc = service(&store);
        let mut odd = bar(" ab-7 ", 10_000_000, "g");
        odd.brand = Some(" Acme ".to_owned());
        let id = block_on(svc.receipt(
            &ctx(),
            TRADE,
            sent(
                &store,
                vec![
                    bar("007", 10_000_000, "g"),
                    bar("BOX-12", 50_000_000, "g"),
                    odd,
                ],
            ),
        ))
        .map_err(|e| format!("receipt: {e}"))?;
        assert_eq!(id, ReceiptId::new(1));
        let saved = store.saved();
        assert_eq!(saved.len(), 1);
        let r = saved.first().ok_or("no receipt saved")?;
        assert_eq!(r.trade_id, TradeId::new(7));
        assert_eq!(store.context_calls(), [TRADE]);
        let got: Vec<(&str, i32, &str, i64)> = r
            .bars
            .iter()
            .map(|b| (b.bar_no.as_str(), b.seq, b.brand.as_str(), b.weight.e4()))
            .collect();
        assert_eq!(
            got,
            [
                ("007", 1, "ACME", 10_000_000),
                ("BOX-12", 2, "ACME", 50_000_000),
                (" ab-7 ", 3, " Acme ", 10_000_000),
            ]
        );
        assert!(r.bars.iter().all(|b| b.commodity_id == AU));

        for (bars, path) in [
            (vec![bar("", 10_000_000, "g")], "bars[0].bar_no"),
            (
                vec![bar("AU-1", 10_000_000, "g"), bar("  ", 10_000_000, "g")],
                "bars[1].bar_no",
            ),
        ] {
            let store = FakeStore::new();
            store.set_context(AU, "g", &[10_000_000, 10_000_000]);
            let e = err_of(
                block_on(service(&store).receipt(&ctx(), TRADE, sent(&store, bars))),
                path,
            )?;
            assert_eq!(e.code, ErrorCode::Validation, "{path}");
            assert_eq!(paths(&e), [path]);
            assert_eq!(store.save_calls(), 0, "{path}");
        }
        Ok(())
    }

    #[test]
    fn at_fr_103_a() -> TestResult {
        let store = FakeStore::new();
        store.add_do_only(AU, "DO-1");
        let svc = service(&store);
        assert_eq!(store.do_only_len(), 1);
        assert_eq!(block_on(svc.is_stock(AU, "DO-1")), Ok(false));

        store.set_context(AU, "g", &[10_000_000]);
        block_on(svc.receipt(
            &ctx(),
            TRADE,
            sent(&store, vec![bar("AU-9", 10_000_000, "g")]),
        ))
        .map_err(|e| format!("receipt: {e}"))?;
        assert_eq!(block_on(svc.is_stock(AU, "AU-9")), Ok(true));
        assert_eq!(block_on(svc.is_stock(AG, "AU-9")), Ok(false));
        assert_eq!(block_on(svc.is_stock(AU, "DO-1")), Ok(false));

        store.set_context(AU, "g", &[10_000_000, 10_000_000]);
        let e = err_of(
            block_on(svc.receipt(
                &ctx(),
                TRADE,
                sent(
                    &store,
                    vec![bar("AU-10", 10_000_000, "g"), bar("AU-11", 10_020_000, "g")],
                ),
            )),
            "rejected receipt",
        )?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);
        assert_eq!(block_on(svc.is_stock(AU, "AU-10")), Ok(false));
        assert_eq!(block_on(svc.is_stock(AU, "AU-11")), Ok(false));
        assert_eq!(store.saved().len(), 1);
        Ok(())
    }

    /// Test-only adapter: the real `impl StockService` is composed at W2 wiring (U2.05).
    struct Port(ReceiptService<FakeStore>);

    #[async_trait]
    impl StockService for Port {
        async fn receipt(
            &self,
            ctx: &WriteCtx,
            trade_id: TradeId,
            bars: Vec<BarIn>,
        ) -> Result<ReceiptId, Error> {
            self.0.receipt(ctx, trade_id, bars).await
        }

        fn tolerance(&self, commodity_id: CommodityId, weight: &UnitQty) -> Result<(), Error> {
            self.0.tolerance(commodity_id, weight)
        }

        async fn dup_bar(
            &self,
            _ctx: &WriteCtx,
            _id: BarId,
            _bars: Vec<BarIn>,
        ) -> Result<(), Error> {
            Err(Error::new(ErrorCode::Internal, "dup_bar is U1.19"))
        }
    }

    #[test]
    fn receipt_implements_port_against_mock() -> TestResult {
        let store = FakeStore::new();
        store.set_context(AG, "kg", &[300_000]);
        let svc = service(&store);
        let c = ctx();
        let fut = svc.receipt(&c, TRADE, Vec::new());
        assert_send(&fut);
        drop(fut);
        let fut = svc.is_stock(AG, "AG-1");
        assert_send(&fut);
        drop(fut);

        let port: Arc<dyn StockService> = Arc::new(Port(svc));
        let id = block_on(port.receipt(&c, TRADE, sent(&store, vec![bar("AG-1", 300_005, "kg")])))
            .map_err(|e| format!("receipt: {e}"))?;
        assert_eq!(id, ReceiptId::new(1));
        assert_eq!(store.save_calls(), 1);
        let kg = |v: i64| UnitQty::new(Qty::from_e4(v), "kg");
        assert_eq!(port.tolerance(AG, &kg(10)), Ok(()));
        let e = err_of(port.tolerance(AG, &kg(11)), "port tolerance")?;
        assert_eq!(e.code, ErrorCode::WeightTolerance);
        Ok(())
    }

    /// Puts the fake store in the state one error case needs.
    type Setup = Box<dyn Fn(&FakeStore)>;
    /// Name, bars, setup, expected code, expected field paths.
    type ErrCase = (
        &'static str,
        Vec<BarIn>,
        Setup,
        ErrorCode,
        Vec<&'static str>,
    );

    #[test]
    fn receipt_errors_typed_zero_writes() -> TestResult {
        let ok = |v: i64| bar("AU-OK", v, "g");
        let trade_gone = Error::new(ErrorCode::NotFound, "buy trade 9 unknown");
        let cases: Vec<ErrCase> = vec![
            (
                "empty bars",
                Vec::new(),
                Box::new(|s| s.set_context(AU, "g", &[])),
                ErrorCode::Validation,
                vec![],
            ),
            (
                "blank bar no",
                vec![ok(10_000_000), bar(" ", 10_000_000, "g")],
                Box::new(|s| s.set_context(AU, "g", &[10_000_000, 10_000_000])),
                ErrorCode::Validation,
                vec!["bars[1].bar_no"],
            ),
            (
                "declared_weight missing on one bar",
                vec![ok(10_000_000), ok(10_000_000)],
                Box::new(|s| s.set_context(AU, "g", &[10_000_000])),
                ErrorCode::Validation,
                vec!["bars[1].declared_weight"],
            ),
            (
                "bar unit mismatch",
                vec![ok(10_000_000), bar("AU-KG", 10, "kg")],
                Box::new(|s| s.set_context(AU, "g", &[10_000_000, 10_000_000])),
                ErrorCode::Validation,
                vec!["bars[1].weight"],
            ),
            (
                "declared unit mismatch",
                vec![ok(10_000_000)],
                Box::new(|s| s.set_context(AU, "kg", &[1_000])),
                ErrorCode::Validation,
                vec!["bars[0].weight"],
            ),
            (
                "unknown commodity",
                vec![ok(10_000_000)],
                Box::new(|s| s.set_context(CommodityId::new(99), "g", &[10_000_000])),
                ErrorCode::NotFound,
                vec![],
            ),
            (
                "checked_sub overflow",
                vec![ok(1)],
                Box::new(|s| s.set_context(AU, "g", &[i64::MIN])),
                ErrorCode::Validation,
                vec!["bars[0].weight"],
            ),
            (
                "out-of-tolerance bar among good bars",
                vec![
                    ok(10_000_000),
                    bar("AU-BAD", 10_011_000, "g"),
                    ok(10_000_000),
                ],
                Box::new(|s| s.set_context(AU, "g", &[10_000_000, 10_000_000, 10_000_000])),
                ErrorCode::WeightTolerance,
                vec!["bars[1].weight"],
            ),
            (
                "two bars out of tolerance",
                vec![
                    bar("AU-1", 9_980_000, "g"),
                    ok(10_000_000),
                    bar("AU-3", 10_020_000, "g"),
                ],
                Box::new(|s| s.set_context(AU, "g", &[10_000_000, 10_000_000, 10_000_000])),
                ErrorCode::WeightTolerance,
                vec!["bars[0].weight", "bars[2].weight"],
            ),
        ];
        for (name, bars, setup, code, want_paths) in cases {
            let store = FakeStore::new();
            setup(&store);
            let e = err_of(
                block_on(service(&store).receipt(&ctx(), TRADE, sent(&store, bars))),
                name,
            )?;
            assert_eq!(e.code, code, "{name}: {e}");
            assert_eq!(paths(&e), want_paths, "{name}");
            assert_eq!(store.save_calls(), 0, "{name}");
            assert!(store.saved().is_empty(), "{name}");
        }

        // A context error is returned unchanged.
        let store = FakeStore::new();
        store.set_context(AU, "g", &[10_000_000]);
        store.set_context_result(Err(trade_gone.clone()));
        let e = err_of(
            block_on(service(&store).receipt(&ctx(), TRADE, sent(&store, vec![ok(10_000_000)]))),
            "context error",
        )?;
        assert_eq!(e, trade_gone);
        assert_eq!(store.save_calls(), 0);

        // A save error is returned unchanged and nothing is stored.
        let store = FakeStore::new();
        store.set_context(AU, "g", &[10_000_000]);
        let lost = Error::new(ErrorCode::Internal, "insert failed");
        store.fail_save(lost.clone());
        let svc = service(&store);
        let e = err_of(
            block_on(svc.receipt(&ctx(), TRADE, sent(&store, vec![ok(10_000_000)]))),
            "save error",
        )?;
        assert_eq!(e, lost);
        assert_eq!(store.save_calls(), 1);
        assert_eq!(block_on(svc.is_stock(AU, "AU-OK")), Ok(false));

        // A seq past i32::MAX is rejected before save.
        let store = FakeStore::new();
        store.set_context(AU, "g", &[10_000_000, 10_000_000]);
        store.set_context_result(Ok(ReceiptContext {
            trade_id: TradeId::new(7),
            commodity_id: AU,
            first_seq: i32::MAX,
        }));
        let e = err_of(
            block_on(service(&store).receipt(
                &ctx(),
                TRADE,
                sent(&store, vec![ok(10_000_000), bar("AU-2", 10_000_000, "g")]),
            )),
            "seq overflow",
        )?;
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(store.save_calls(), 0);
        Ok(())
    }

    /// CR-067: `brand` (missing, empty or blank) and `declared_weight` (missing) are checked before
    /// any store call, each with its own field path.
    #[test]
    fn receipt_brand_and_declared_weight_required() -> TestResult {
        let g = |v: i64| UnitQty::new(Qty::from_e4(v), "g");
        let with = |brand: Option<&str>, declared: Option<i64>| {
            let mut b = BarIn::new("AU-1", g(10_000_000));
            b.brand = brand.map(str::to_owned);
            b.declared_weight = declared.map(g);
            b
        };
        let good = || with(Some("ACME"), Some(10_000_000));
        let cases: Vec<(&str, Vec<BarIn>, Vec<&str>)> = vec![
            (
                "brand missing",
                vec![with(None, Some(10_000_000))],
                vec!["bars[0].brand"],
            ),
            (
                "brand empty",
                vec![good(), with(Some(""), Some(10_000_000))],
                vec!["bars[1].brand"],
            ),
            (
                "brand blank",
                vec![with(Some(" \t "), Some(10_000_000)), good()],
                vec!["bars[0].brand"],
            ),
            (
                "declared_weight missing",
                vec![good(), with(Some("ACME"), None)],
                vec!["bars[1].declared_weight"],
            ),
            (
                "brand checked before declared_weight",
                vec![with(Some(""), Some(10_000_000)), with(Some("ACME"), None)],
                vec!["bars[0].brand"],
            ),
        ];
        for (name, bars, want) in cases {
            let store = FakeStore::new();
            store.set_context(AU, "g", &[]);
            let e = err_of(block_on(service(&store).receipt(&ctx(), TRADE, bars)), name)?;
            assert_eq!(e.code, ErrorCode::Validation, "{name}: {e}");
            assert_eq!(paths(&e), want, "{name}");
            assert!(e.fields.iter().all(|f| f.rule == "required"), "{name}");
            assert!(store.context_calls().is_empty(), "{name}");
            assert_eq!(store.save_calls(), 0, "{name}");
        }

        // A blank bar_no is reported first, before brand.
        let store = FakeStore::new();
        let mut blank = with(None, None);
        blank.bar_no = " ".to_owned();
        let e = err_of(
            block_on(service(&store).receipt(&ctx(), TRADE, vec![blank])),
            "blank bar_no first",
        )?;
        assert_eq!(paths(&e), ["bars[0].bar_no"]);
        assert!(store.context_calls().is_empty());

        // A declared_weight in another unit fails the base-unit check after the context.
        let store = FakeStore::new();
        store.set_context(AU, "g", &[]);
        let mut kg = good();
        kg.declared_weight = Some(UnitQty::new(Qty::from_e4(10_000), "kg"));
        let e = err_of(
            block_on(service(&store).receipt(&ctx(), TRADE, vec![kg])),
            "declared unit",
        )?;
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["bars[0].weight"]);
        assert_eq!(store.context_calls(), [TRADE]);
        assert_eq!(store.save_calls(), 0);
        Ok(())
    }
}
