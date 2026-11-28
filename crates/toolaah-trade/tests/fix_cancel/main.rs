//! U1.15 tests: fix lines (FR-50), cancel of open qty (FR-48), MCX fix routing (FR-101).

// The port `Error` is >= 256 bytes by contract; mock closures return it by value.
#[allow(clippy::result_large_err)]
mod fix_cancel {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use mockall::Sequence;
    use mockall::mock;
    use toolaah_ports::{
        Error, ErrorCode, FixLine, IstDate, PricingType, ReallotState, Side, Trade, TradeCreate,
        UnitQty, WriteCtx,
    };
    use toolaah_trade::fix_cancel::{
        CancelPlan, Dependent, FixCancel, FixCancelStore, FixCancelView, FixCandidate, FixLineRec,
        WriteOutcome, route_fix,
    };
    use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

    mock! {
        pub Store {}
        impl FixCancelStore for Store {
            async fn read(&self, id: TradeId) -> Result<Option<FixCancelView>, Error>;
            async fn write_fix(
                &self,
                id: TradeId,
                expected: Version,
                lines: Vec<FixLineRec>,
                fully_priced: bool,
            ) -> Result<WriteOutcome, Error>;
            async fn write_cancel(
                &self,
                id: TradeId,
                expected: Version,
                plan: CancelPlan,
            ) -> Result<WriteOutcome, Error>;
        }
    }

    /// One peti of 30 kg, at 1e-4 kg.
    const PETI_E4: i64 = 300_000;
    const ID: TradeId = TradeId::new(7);
    const V: Version = Version::new(3);

    fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    fn ctx() -> WriteCtx {
        WriteCtx::new(toolaah_ports::Source::Wa, "919800000000")
    }

    fn trade(pricing: PricingType, peti: i64, version: Version) -> Trade {
        let body = TradeCreate::new(
            Side::Buy,
            pricing,
            "DELIVERY",
            PartyId::new(1),
            CommodityId::new(1),
            UnitQty::new(Qty::from_e4(peti * PETI_E4), "kg"),
        );
        Trade::new(ID, "T-7", version, ReallotState::Done, body)
    }

    fn view(qty_packages: Option<u32>, fixed_peti: u32) -> FixCancelView {
        FixCancelView {
            trade: trade(PricingType::UnfixedMcxLater, 10, V),
            void: false,
            priced: false,
            qty_packages,
            fixed_peti,
            delivered_qty: Qty::from_e4(0),
            cancelled_qty: Qty::from_e4(0),
            dependents: Vec::new(),
        }
    }

    fn written() -> Result<WriteOutcome, Error> {
        Ok(WriteOutcome::Written(trade(
            PricingType::UnfixedMcxLater,
            10,
            Version::new(4),
        )))
    }

    fn line(peti: Option<u32>, mcx: Option<i64>) -> FixLine {
        let mut l = FixLine::default();
        l.peti = peti;
        l.mcx = mcx.map(Money::from_paise);
        l
    }

    fn dep(id: i64, seq: i64) -> Dependent {
        Dependent {
            kind: "allocation".to_string(),
            id,
            created_seq: seq,
        }
    }

    fn reads(store: &mut MockStore, v: FixCancelView) {
        store
            .expect_read()
            .times(1)
            .returning(move |_| Ok(Some(v.clone())));
    }

    fn no_writes(store: &mut MockStore) {
        store.expect_write_fix().never();
        store.expect_write_cancel().never();
    }

    fn cand(id: i64, day: u8, serial: i32, premium: Option<i64>, open_peti: u32) -> FixCandidate {
        FixCandidate {
            id: TradeId::new(id),
            trade_day: IstDate {
                year: 2026,
                month: 11,
                day,
            },
            serial,
            premium_paise: premium.map(Money::from_paise),
            open_peti,
        }
    }

    // ---- FR-50 ------------------------------------------------------------------------------

    #[test]
    fn at_fr_50_a() {
        // Fix 4 of 10: one 4-peti line on the same row, 6 left open.
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 0));
        store
            .expect_write_fix()
            .times(1)
            .withf(|id, expected, lines, fully| {
                *id == ID
                    && *expected == V
                    && *lines
                        == vec![FixLineRec {
                            peti: Some(4),
                            mcx_paise: Money::from_paise(17_700_800),
                        }]
                    && !*fully
            })
            .returning(|_, _, _, _| written());
        store.expect_write_cancel().never();
        let svc = FixCancel::new(store);
        let out = block_on(svc.fix_lines(&ctx(), ID, V, &[line(Some(4), Some(17_700_800))]));
        let t = out.expect("4 of 10 fixes");
        assert_eq!(t.id, ID);

        // 3 + 1 peti with 6 already fixed: one call with both lines, now fully priced.
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 6));
        store
            .expect_write_fix()
            .times(1)
            .withf(|_, _, lines, fully| {
                *lines
                    == vec![
                        FixLineRec {
                            peti: Some(3),
                            mcx_paise: Money::from_paise(17_700_800),
                        },
                        FixLineRec {
                            peti: Some(1),
                            mcx_paise: Money::from_paise(17_650_000),
                        },
                    ]
                    && *fully
            })
            .returning(|_, _, _, _| written());
        store.expect_write_cancel().never();
        let svc = FixCancel::new(store);
        let lines = [
            line(Some(3), Some(17_700_800)),
            line(Some(1), Some(17_650_000)),
        ];
        let t = block_on(svc.fix_lines(&ctx(), ID, V, &lines)).expect("3 + 1 fixes");
        assert_eq!(t.id, ID);
    }

    #[test]
    fn fix_whole_without_packages_writes_one_unsized_line() {
        let mut store = MockStore::new();
        reads(&mut store, view(None, 0));
        store
            .expect_write_fix()
            .times(1)
            .withf(|_, _, lines, fully| {
                *lines
                    == vec![FixLineRec {
                        peti: None,
                        mcx_paise: Money::from_paise(100),
                    }]
                    && *fully
            })
            .returning(|_, _, _, _| written());
        store.expect_write_cancel().never();
        let svc = FixCancel::new(store);
        block_on(svc.fix(&ctx(), ID, V, Money::from_paise(100))).expect("whole fix");
    }

    #[test]
    fn fix_lines_without_packages_is_validation() {
        let mut store = MockStore::new();
        reads(&mut store, view(None, 0));
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        let err = block_on(svc.fix_lines(&ctx(), ID, V, &[line(Some(1), Some(100))]))
            .expect_err("no packages");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines");
    }

    // ---- FR-48 ------------------------------------------------------------------------------

    #[test]
    fn at_fr_48_a() {
        // 10 peti, 4 delivered, three dependents: cancel the 6 open, unwind newest first.
        let mut store = MockStore::new();
        let mut v = view(Some(10), 0);
        v.delivered_qty = Qty::from_e4(4 * PETI_E4);
        v.dependents = vec![dep(11, 2), dep(10, 1), dep(12, 3)];
        reads(&mut store, v);
        store.expect_write_fix().never();
        store
            .expect_write_cancel()
            .times(1)
            .withf(|id, expected, plan| {
                *id == ID
                    && *expected == V
                    && *plan
                        == CancelPlan {
                            cancel_qty: Qty::from_e4(6 * PETI_E4),
                            void: false,
                            unwind: vec![dep(12, 3), dep(11, 2), dep(10, 1)],
                        }
            })
            .returning(|_, _, _| written());
        let svc = FixCancel::new(store);
        let t = block_on(svc.cancel(&ctx(), ID, V)).expect("part cancel");
        assert_eq!(t.id, ID);

        // Nothing delivered: the whole qty is cancelled and the trade is voided.
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 0));
        store.expect_write_fix().never();
        store
            .expect_write_cancel()
            .times(1)
            .withf(|_, _, plan| {
                *plan
                    == CancelPlan {
                        cancel_qty: Qty::from_e4(10 * PETI_E4),
                        void: true,
                        unwind: Vec::new(),
                    }
            })
            .returning(|_, _, _| written());
        let svc = FixCancel::new(store);
        block_on(svc.cancel(&ctx(), ID, V)).expect("full cancel");
    }

    #[test]
    fn cancel_unwind_ties_break_on_id_desc() {
        let mut store = MockStore::new();
        let mut v = view(Some(10), 0);
        v.dependents = vec![dep(1, 5), dep(3, 5), dep(2, 5)];
        reads(&mut store, v);
        store.expect_write_fix().never();
        store
            .expect_write_cancel()
            .times(1)
            .withf(|_, _, plan| plan.unwind == vec![dep(3, 5), dep(2, 5), dep(1, 5)])
            .returning(|_, _, _| written());
        let svc = FixCancel::new(store);
        block_on(svc.cancel(&ctx(), ID, V)).expect("cancel");
    }

    #[test]
    fn cancel_after_part_cancel_is_not_void() {
        let mut store = MockStore::new();
        let mut v = view(Some(10), 0);
        v.cancelled_qty = Qty::from_e4(2 * PETI_E4);
        reads(&mut store, v);
        store.expect_write_fix().never();
        store
            .expect_write_cancel()
            .times(1)
            .withf(|_, _, plan| plan.cancel_qty == Qty::from_e4(8 * PETI_E4) && !plan.void)
            .returning(|_, _, _| written());
        let svc = FixCancel::new(store);
        block_on(svc.cancel(&ctx(), ID, V)).expect("cancel");
    }

    // ---- FR-101 -----------------------------------------------------------------------------

    #[test]
    fn at_fr_101_a() {
        // Equal premium, different day: the older trade.
        let c = [cand(2, 20, 1, Some(500), 5), cand(1, 19, 9, Some(500), 5)];
        assert_eq!(route_fix(&c, Some(3)), Ok(TradeId::new(1)));

        // Same day: the lower serial.
        let c = [cand(2, 19, 4, Some(500), 5), cand(1, 19, 2, Some(500), 5)];
        assert_eq!(route_fix(&c, None), Ok(TradeId::new(1)));

        // One candidate.
        assert_eq!(
            route_fix(&[cand(9, 1, 1, None, 1)], None),
            Ok(TradeId::new(9))
        );

        // Different premiums: ask, listing both, oldest first.
        let c = [cand(2, 20, 1, Some(600), 5), cand(1, 19, 1, Some(500), 5)];
        let err = route_fix(&c, Some(1)).expect_err("premiums differ");
        assert_eq!(err.code, ErrorCode::Ambiguous);
        assert_eq!(err.ask_id, None);
        assert_eq!(err.fields.len(), 2);
        assert_eq!(err.fields[0].rule, "1");
        assert_eq!(err.fields[1].rule, "2");
        assert_eq!(err.fields[0].path, "candidates[1]");
        assert_eq!(err.fields[1].path, "candidates[0]");

        // No candidates.
        let err = route_fix(&[], None).expect_err("empty");
        assert_eq!(err.code, ErrorCode::NotFound);

        // More peti than the oldest has open: never split.
        let c = [cand(2, 20, 1, Some(500), 9), cand(1, 19, 1, Some(500), 2)];
        let err = route_fix(&c, Some(3)).expect_err("too many peti");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "peti");
    }

    #[test]
    fn route_all_none_premiums_count_as_equal() {
        let c = [cand(2, 20, 1, None, 5), cand(1, 19, 1, None, 5)];
        assert_eq!(route_fix(&c, None), Ok(TradeId::new(1)));
        let c = [cand(2, 20, 1, None, 5), cand(1, 19, 1, Some(1), 5)];
        assert_eq!(
            route_fix(&c, None).map_err(|e| e.code),
            Err(ErrorCode::Ambiguous)
        );
    }

    // ---- port parity ------------------------------------------------------------------------

    #[test]
    fn fix_cancel_implements_port_against_mock() {
        let next = V.next().expect("next version");
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 2));
        store
            .expect_write_fix()
            .times(1)
            .withf(|_, _, lines, fully| {
                *lines
                    == vec![FixLineRec {
                        peti: Some(8),
                        mcx_paise: Money::from_paise(17_700_800),
                    }]
                    && *fully
            })
            .returning(move |_, _, _, _| {
                Ok(WriteOutcome::Written(trade(
                    PricingType::UnfixedMcxLater,
                    10,
                    next,
                )))
            });
        store.expect_write_cancel().never();
        let svc = FixCancel::new(store);
        let ctx: &WriteCtx = &ctx();
        let out: Result<Trade, Error> =
            block_on(svc.fix(ctx, ID, V, Money::from_paise(17_700_800)));
        assert_eq!(out.expect("fix").version, next);

        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 0));
        store.expect_write_fix().never();
        store
            .expect_write_cancel()
            .times(1)
            .returning(move |_, _, _| {
                Ok(WriteOutcome::Written(trade(
                    PricingType::UnfixedMcxLater,
                    10,
                    next,
                )))
            });
        let svc = FixCancel::new(store);
        let out: Result<Trade, Error> = block_on(svc.cancel(ctx, ID, V));
        assert_eq!(out.expect("cancel").version, next);
    }

    // ---- typed errors, zero writes ----------------------------------------------------------

    fn fix_lines_err(v: Option<FixCancelView>, expected: Version, lines: &[FixLine]) -> Error {
        let mut store = MockStore::new();
        match v {
            Some(v) => reads(&mut store, v),
            None => {
                store.expect_read().returning(|_| Ok(None));
            }
        }
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        block_on(svc.fix_lines(&ctx(), ID, expected, lines)).expect_err("fix_lines must fail")
    }

    fn fix_err(v: FixCancelView, mcx: i64) -> Error {
        let mut store = MockStore::new();
        reads(&mut store, v);
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        block_on(svc.fix(&ctx(), ID, V, Money::from_paise(mcx))).expect_err("fix must fail")
    }

    fn cancel_err(v: Option<FixCancelView>, expected: Version) -> Error {
        let mut store = MockStore::new();
        store.expect_read().returning(move |_| Ok(v.clone()));
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        block_on(svc.cancel(&ctx(), ID, expected)).expect_err("cancel must fail")
    }

    fn untouched_store() -> MockStore {
        let mut store = MockStore::new();
        store.expect_read().never();
        no_writes(&mut store);
        store
    }

    #[test]
    fn fix_cancel_errors_typed_zero_writes() {
        let ok = line(Some(1), Some(100));

        // Input shape: rejected before any store call.
        let svc = FixCancel::new(untouched_store());
        let err = block_on(svc.fix_lines(&ctx(), ID, V, &[])).expect_err("empty");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines");
        let err = block_on(svc.fix_lines(&ctx(), ID, V, &[ok, line(Some(0), Some(100))]))
            .expect_err("peti 0");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines[1].peti");
        let err =
            block_on(svc.fix_lines(&ctx(), ID, V, &[line(None, Some(100))])).expect_err("no peti");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines[0].peti");
        let err =
            block_on(svc.fix_lines(&ctx(), ID, V, &[line(Some(1), Some(0))])).expect_err("mcx 0");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines[0].mcx");
        let err =
            block_on(svc.fix_lines(&ctx(), ID, V, &[line(Some(1), None)])).expect_err("no mcx");
        assert_eq!(err.fields[0].path, "lines[0].mcx");
        let err = block_on(svc.fix_lines(
            &ctx(),
            ID,
            V,
            &[line(Some(u32::MAX), Some(1)), line(Some(1), Some(1))],
        ))
        .expect_err("peti overflow");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines");
        let err = block_on(svc.fix(&ctx(), ID, V, Money::from_paise(-5))).expect_err("mcx < 0");
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "mcx_paise");

        // Unknown trade, stale version.
        let err = fix_lines_err(None, V, &[ok]);
        assert_eq!(err.code, ErrorCode::NotFound);
        let err = fix_lines_err(Some(view(Some(10), 0)), Version::new(2), &[ok]);
        assert_eq!(err.code, ErrorCode::VersionStale);

        // Void trade, wrong pricing type.
        let mut v = view(Some(10), 0);
        v.void = true;
        let err = fix_lines_err(Some(v), V, &[ok]);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");
        let mut v = view(Some(10), 0);
        v.trade = trade(PricingType::FixedMcx, 10, V);
        let err = fix_lines_err(Some(v), V, &[ok]);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");

        // More peti than open.
        let err = fix_lines_err(Some(view(Some(10), 8)), V, &[line(Some(3), Some(100))]);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "lines");

        // `fix` on a priced trade, or with nothing open.
        let mut v = view(None, 0);
        v.priced = true;
        let err = fix_err(v, 100);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");
        let err = fix_err(view(Some(10), 10), 100);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");

        // Store error on read: returned unchanged, nothing else called.
        let boom = Error::new(ErrorCode::RetryExhausted, "read failed");
        let mut store = MockStore::new();
        let b = boom.clone();
        store
            .expect_read()
            .times(1)
            .returning(move |_| Err(b.clone()));
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        let err = block_on(svc.fix_lines(&ctx(), ID, V, &[ok])).expect_err("read fails");
        assert_eq!(err, boom);

        // Cancel: unknown, stale, void, nothing open, read error.
        assert_eq!(cancel_err(None, V).code, ErrorCode::NotFound);
        let err = cancel_err(Some(view(Some(10), 0)), Version::new(9));
        assert_eq!(err.code, ErrorCode::VersionStale);
        let mut v = view(Some(10), 0);
        v.void = true;
        let err = cancel_err(Some(v), V);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");
        let mut v = view(Some(10), 0);
        v.delivered_qty = Qty::from_e4(7 * PETI_E4);
        v.cancelled_qty = Qty::from_e4(3 * PETI_E4);
        let err = cancel_err(Some(v), V);
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "id");
        let mut store = MockStore::new();
        let b = boom.clone();
        store
            .expect_read()
            .times(1)
            .returning(move |_| Err(b.clone()));
        no_writes(&mut store);
        let svc = FixCancel::new(store);
        assert_eq!(block_on(svc.cancel(&ctx(), ID, V)), Err(boom.clone()));

        // A failed unwind inside write_cancel: one call, error unchanged.
        let unwind = Error::new(ErrorCode::Internal, "unwind step failed");
        let mut store = MockStore::new();
        let mut seq = Sequence::new();
        let mut v = view(Some(10), 0);
        v.dependents = vec![dep(1, 1)];
        store
            .expect_read()
            .times(1)
            .in_sequence(&mut seq)
            .returning(move |_| Ok(Some(v.clone())));
        let u = unwind.clone();
        store
            .expect_write_cancel()
            .times(1)
            .in_sequence(&mut seq)
            .returning(move |_, _, _| Err(u.clone()));
        store.expect_write_fix().never();
        let svc = FixCancel::new(store);
        assert_eq!(block_on(svc.cancel(&ctx(), ID, V)), Err(unwind));

        // Stale from the store maps to VERSION_STALE, for cancel and fix.
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 0));
        store
            .expect_write_cancel()
            .times(1)
            .returning(|_, _, _| Ok(WriteOutcome::Stale));
        store.expect_write_fix().never();
        let svc = FixCancel::new(store);
        let err = block_on(svc.cancel(&ctx(), ID, V)).expect_err("stale");
        assert_eq!(err.code, ErrorCode::VersionStale);
        let mut store = MockStore::new();
        reads(&mut store, view(Some(10), 0));
        store
            .expect_write_fix()
            .times(1)
            .returning(|_, _, _, _| Ok(WriteOutcome::Stale));
        store.expect_write_cancel().never();
        let svc = FixCancel::new(store);
        let err = block_on(svc.fix(&ctx(), ID, V, Money::from_paise(1))).expect_err("stale");
        assert_eq!(err.code, ErrorCode::VersionStale);
    }
}
