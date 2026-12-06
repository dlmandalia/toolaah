// U1.19 visible tests (FR-102, AT-FR-102-a). Full names are `dup_bar::<name>` so the issue's
// `cargo nextest run -p toolaah-stock -E 'test(/dup_bar/)'` selects them.

mod dup_bar {
    // `returning` closures and the fake store yield `Result<_, Error>`; the Error shape is fixed
    // (04-lld/00-error-codes §1).
    #![allow(clippy::result_large_err)]

    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use toolaah_ports::{
        BarIn, Clock, Error, ErrorCode, IstDate, MockDb, MockLedger, MockTx, Mono, NewEvent,
        Source, StockService, Tx, UnitQty, UtcTime, WriteCtx,
    };
    use toolaah_stock::dup_bar::{DupBarRow, DupBarService, DupBarStore, is_flagged};
    use toolaah_types::{BarId, CommodityId, EventSeq, PartyId, Qty, ReceiptId, TradeId, Version};

    /// Std-only block-on for the ready futures the mocks and fakes return; tokio is not a dependency.
    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let mut fut = std::pin::pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
            std::thread::yield_now();
        }
    }

    const NOW: i64 = 1_764_288_000_000_000;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now_utc(&self) -> UtcTime {
            UtcTime::from_unix_micros(NOW)
        }
        fn today_ist(&self) -> IstDate {
            IstDate::from_utc(self.now_utc())
        }
        fn monotonic(&self) -> Mono {
            Mono::from_duration(std::time::Duration::ZERO)
        }
        // `toolaah_clock::Sleep`; toolaah-clock is not a direct dependency of this crate.
        fn sleep_until(
            &self,
            _deadline: Mono,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
            Box::pin(std::future::ready(()))
        }
    }

    /// A bar fixture; `brand_norm` is precomputed as the 0007 column does: `lower(btrim(brand))`.
    fn bar(id: i64, supplier: i64, brand: &str, bar_no: Option<&str>) -> DupBarRow {
        DupBarRow {
            id: BarId::new(id),
            commodity_id: CommodityId::new(1),
            supplier_party_id: PartyId::new(supplier),
            brand: brand.to_string(),
            brand_norm: brand.trim().to_lowercase(),
            bar_no: bar_no.map(str::to_string),
            distinct_of: None,
            version: Version::INITIAL,
        }
    }

    fn line(bar_no: &str) -> BarIn {
        BarIn::new(bar_no, UnitQty::new(Qty::from_e4(10_000_000), "g"))
    }

    fn ctx() -> WriteCtx {
        let mut ctx = WriteCtx::new(Source::Ui, "ui");
        ctx.msg_id = Some("wamid.1".to_string());
        ctx
    }

    /// Which fake store call fails, and how.
    #[derive(Clone)]
    enum Fail {
        Load(Error),
        List(Error),
        Stale,
    }

    #[derive(Default)]
    struct State {
        bars: Vec<DupBarRow>,
        sets: Vec<(BarId, BarId, Version, Version, UtcTime)>,
        fail: Option<Fail>,
    }

    /// In-memory store: the version-checked set updates the row the way the SQL update would.
    #[derive(Clone, Default)]
    struct FakeStore(Arc<Mutex<State>>);

    impl FakeStore {
        fn with(bars: Vec<DupBarRow>) -> FakeStore {
            let store = FakeStore::default();
            store.0.lock().unwrap().bars = bars;
            store
        }
        fn fail(self, fail: Fail) -> FakeStore {
            self.0.lock().unwrap().fail = Some(fail);
            self
        }
        fn get(&self, id: i64) -> DupBarRow {
            let state = self.0.lock().unwrap();
            state
                .bars
                .iter()
                .find(|b| b.id == BarId::new(id))
                .cloned()
                .unwrap()
        }
        fn all(&self) -> Vec<DupBarRow> {
            self.0.lock().unwrap().bars.clone()
        }
        fn sets(&self) -> Vec<(BarId, BarId, Version, Version, UtcTime)> {
            self.0.lock().unwrap().sets.clone()
        }
    }

    impl DupBarStore for FakeStore {
        async fn load_for_update(
            &self,
            _tx: &mut Box<dyn Tx>,
            id: BarId,
        ) -> Result<Option<DupBarRow>, Error> {
            let state = self.0.lock().unwrap();
            if let Some(Fail::Load(e)) = &state.fail {
                return Err(e.clone());
            }
            Ok(state.bars.iter().find(|b| b.id == id).cloned())
        }

        async fn list_matches(
            &self,
            _tx: &mut Box<dyn Tx>,
            bar: &DupBarRow,
        ) -> Result<Vec<DupBarRow>, Error> {
            let state = self.0.lock().unwrap();
            if let Some(Fail::List(e)) = &state.fail {
                return Err(e.clone());
            }
            let mut out: Vec<DupBarRow> = state
                .bars
                .iter()
                .filter(|o| {
                    o.id != bar.id
                        && o.supplier_party_id == bar.supplier_party_id
                        && o.brand_norm == bar.brand_norm
                        && o.bar_no.is_some()
                        && o.bar_no == bar.bar_no
                })
                .cloned()
                .collect();
            out.sort_by_key(|b| b.id);
            Ok(out)
        }

        async fn set_distinct_of(
            &self,
            _tx: &mut Box<dyn Tx>,
            id: BarId,
            distinct_of: BarId,
            expected: Version,
            next: Version,
            at: UtcTime,
        ) -> Result<bool, Error> {
            let mut state = self.0.lock().unwrap();
            state.sets.push((id, distinct_of, expected, next, at));
            if let Some(Fail::Stale) = state.fail {
                return Ok(false);
            }
            match state
                .bars
                .iter_mut()
                .find(|b| b.id == id && b.version == expected)
            {
                Some(b) => {
                    b.distinct_of = Some(distinct_of);
                    b.version = next;
                    Ok(true)
                }
                None => Ok(false),
            }
        }
    }

    /// Mocks for one call: `commits` is how many times `Tx::commit` must run, `appends` collects
    /// each event `Ledger::append` receives (`append_err` makes it fail).
    struct Wiring {
        db: MockDb,
        ledger: MockLedger,
        appends: Arc<Mutex<Vec<NewEvent>>>,
    }

    fn wiring(commits: usize, append_err: Option<Error>) -> Wiring {
        let mut tx = MockTx::new();
        tx.expect_commit().times(commits).returning(|| Ok(()));
        let mut db = MockDb::new();
        db.expect_tx()
            .times(1)
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        let appends = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&appends);
        let mut ledger = MockLedger::new();
        ledger.expect_append().returning(move |_, ev| {
            seen.lock().unwrap().push(ev);
            match &append_err {
                Some(e) => Err(e.clone()),
                None => Ok(EventSeq::new(1)),
            }
        });
        Wiring {
            db,
            ledger,
            appends,
        }
    }

    fn service(
        w: Wiring,
        store: FakeStore,
    ) -> (DupBarService<FakeStore>, Arc<Mutex<Vec<NewEvent>>>) {
        let svc = DupBarService::new(
            Arc::new(w.db),
            Arc::new(w.ledger),
            Arc::new(FixedClock),
            store,
        );
        (svc, w.appends)
    }

    fn paths(e: &Error) -> Vec<String> {
        e.fields.iter().map(|f| f.path.to_string()).collect()
    }

    /// Test-local M10 port impl: only `dup_bar` is U1.19's; the others belong to U1.18.
    struct Stock {
        dup: DupBarService<FakeStore>,
    }

    #[async_trait]
    impl StockService for Stock {
        async fn receipt(
            &self,
            _ctx: &WriteCtx,
            _trade_id: TradeId,
            _bars: Vec<BarIn>,
        ) -> Result<ReceiptId, Error> {
            Err(Error::new(ErrorCode::Internal, "receipt is U1.18"))
        }
        fn tolerance(&self, _commodity_id: CommodityId, _weight: &UnitQty) -> Result<(), Error> {
            Err(Error::new(ErrorCode::Internal, "tolerance is U1.18"))
        }
        async fn dup_bar(&self, ctx: &WriteCtx, id: BarId, bars: Vec<BarIn>) -> Result<(), Error> {
            self.dup.dup_bar(ctx, id, bars).await
        }
    }

    #[test]
    fn at_fr_102_a() {
        // (a) same supplier, "PAMP" vs " pamp " (brand_norm "pamp"), bar_no "007": both flagged.
        let a = bar(2, 10, "PAMP", Some("007"));
        let b = bar(1, 10, " pamp ", Some("007"));
        assert_eq!(a.brand_norm, "pamp");
        assert_eq!(b.brand_norm, "pamp");
        let all = vec![a.clone(), b.clone()];
        assert!(is_flagged(&a, &all));
        assert!(is_flagged(&b, &all));

        // (b) "007" vs "7": leading zeros kept, not flagged.
        let seven = bar(3, 10, "PAMP", Some("7"));
        assert!(!is_flagged(&seven, &[a.clone(), seven.clone()]));
        assert!(!is_flagged(&a, &[a.clone(), seven.clone()]));

        // (c) different supplier, or different brand_norm, same bar_no: not flagged.
        let other_supplier = bar(4, 11, "PAMP", Some("007"));
        let mmtc = bar(5, 10, "MMTC", Some("007"));
        assert_eq!(mmtc.brand_norm, "mmtc");
        let set = [a.clone(), other_supplier.clone(), mmtc.clone()];
        assert!(!is_flagged(&a, &set));
        assert!(!is_flagged(&other_supplier, &set));
        assert!(!is_flagged(&mmtc, &set));

        // (d) same commodity_id, different brand: not flagged.
        let valcambi = bar(6, 10, "Valcambi", Some("007"));
        assert_eq!(valcambi.commodity_id, a.commodity_id);
        assert!(!is_flagged(&valcambi, &[a.clone(), valcambi.clone()]));

        // (e) bar_no None on both: not flagged.
        let n1 = bar(7, 10, "PAMP", None);
        let n2 = bar(8, 10, "PAMP", None);
        assert!(!is_flagged(&n1, &[n1.clone(), n2.clone()]));

        // (f) after marking A distinct, A shows distinct_of = Some(B) and is no longer flagged.
        let store = FakeStore::with(vec![a.clone(), b.clone()]);
        let (svc, _) = service(wiring(1, None), store.clone());
        assert_eq!(
            block_on(svc.dup_bar(&ctx(), a.id, vec![line("007")])),
            Ok(())
        );
        let a2 = store.get(2);
        assert_eq!(a2.distinct_of, Some(b.id));
        assert!(!is_flagged(&a2, &store.all()));
    }

    #[test]
    fn dup_bar_implements_port_against_mock() {
        // Bar 7 matches 9 and 5; distinct_of is the lowest matched id.
        let store = FakeStore::with(vec![
            bar(9, 10, "PAMP", Some("0042")),
            bar(7, 10, "pamp", Some("0042")),
            bar(5, 10, "Pamp ", Some("0042")),
            bar(3, 10, "PAMP", Some("42")),
        ]);
        let (svc, appends) = service(wiring(1, None), store.clone());
        let port: &dyn StockService = &Stock { dup: svc };
        assert_eq!(
            block_on(port.dup_bar(&ctx(), BarId::new(7), vec![line("0042")])),
            Ok(())
        );

        let sets = store.sets();
        assert_eq!(sets.len(), 1);
        assert_eq!(
            sets[0],
            (
                BarId::new(7),
                BarId::new(5),
                Version::INITIAL,
                Version::new(2),
                UtcTime::from_unix_micros(NOW)
            )
        );
        assert_eq!(store.get(7).distinct_of, Some(BarId::new(5)));
        assert_eq!(store.get(7).version, Version::new(2));

        let appends = appends.lock().unwrap();
        assert_eq!(appends.len(), 1);
        let ev = &appends[0];
        assert_eq!(ev.object_type, "bar");
        assert_eq!(ev.object_id, "7");
        assert_eq!(ev.action, "bar.distinct");
        assert_eq!(ev.actor, "ui");
        assert_eq!(ev.source, Source::Ui);
        assert_eq!(ev.msg_id.as_deref(), Some("wamid.1"));
        assert_eq!(ev.at, UtcTime::from_unix_micros(NOW));
        assert_eq!(ev.version, Version::new(2));
        assert_eq!(ev.before.as_deref(), Some(r#"{"distinct_of":null}"#));
        assert_eq!(ev.after.as_deref(), Some(r#"{"distinct_of":5}"#));
        // The MockTx `times(1)` on commit is checked when the committed Tx drops.
    }

    #[test]
    fn dup_bar_errors_typed_zero_writes() {
        let pair = || {
            vec![
                bar(2, 10, "PAMP", Some("007")),
                bar(1, 10, "PAMP", Some("007")),
            ]
        };

        // Runs one failing call: no commit; returns the error, the store and the events appended.
        let run = |store: FakeStore, id: i64, bars: Vec<BarIn>, append_err: Option<Error>| {
            let (svc, appends) = service(wiring(0, append_err), store.clone());
            let err = block_on(svc.dup_bar(&ctx(), BarId::new(id), bars)).unwrap_err();
            let n = appends.lock().unwrap().len();
            (err, store, n)
        };

        // Empty bars.
        let (e, s, n) = run(FakeStore::with(pair()), 2, vec![], None);
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["bars"]);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // Unknown id.
        let (e, s, n) = run(FakeStore::with(pair()), 99, vec![line("007")], None);
        assert_eq!(e.code, ErrorCode::NotFound);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // Bar id has no bar_no.
        let none = vec![bar(2, 10, "PAMP", None), bar(1, 10, "PAMP", None)];
        let (e, s, n) = run(FakeStore::with(none), 2, vec![line("007")], None);
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["bar_no"]);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // Mismatched bars[i].bar_no: one FieldErr per bad entry, never trimmed or zero-stripped.
        let bars = vec![line("007"), line("7"), line(" 007"), line("007")];
        let (e, s, n) = run(FakeStore::with(pair()), 2, bars, None);
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["bars[1].bar_no", "bars[2].bar_no"]);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // No matching bar: nothing to mark distinct from.
        let lone = vec![
            bar(2, 10, "PAMP", Some("007")),
            bar(1, 10, "MMTC", Some("007")),
        ];
        let (e, s, n) = run(FakeStore::with(lone), 2, vec![line("007")], None);
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(paths(&e), ["bars"]);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // Db::tx error passes through unchanged; no Tx exists.
        let retry = Error::new(ErrorCode::RetryExhausted, "deadlock after 1 retry");
        let mut db = MockDb::new();
        let r = retry.clone();
        db.expect_tx().times(1).return_once(move || Err(r));
        let mut ledger = MockLedger::new();
        ledger.expect_append().never();
        let store = FakeStore::with(pair());
        let svc = DupBarService::new(
            Arc::new(db),
            Arc::new(ledger),
            Arc::new(FixedClock),
            store.clone(),
        );
        let e = block_on(svc.dup_bar(&ctx(), BarId::new(2), vec![line("007")])).unwrap_err();
        assert_eq!(e, retry);
        assert!(store.sets().is_empty());

        // Store load and list errors pass through unchanged.
        let quorum = Error::new(ErrorCode::QuorumLost, "no sync standby");
        let store = FakeStore::with(pair()).fail(Fail::Load(quorum.clone()));
        let (e, s, n) = run(store, 2, vec![line("007")], None);
        assert_eq!(e, quorum);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        let internal = Error::new(ErrorCode::Internal, "list failed");
        let store = FakeStore::with(pair()).fail(Fail::List(internal.clone()));
        let (e, s, n) = run(store, 2, vec![line("007")], None);
        assert_eq!(e, internal);
        assert!(s.sets().is_empty());
        assert_eq!(n, 0);

        // Ledger::append error passes through unchanged. The set already ran inside the txn
        // (it must precede append, see the stale case), but Tx::commit never runs, so it rolls back.
        let ledger_err = Error::new(ErrorCode::Internal, "chain write failed");
        let (e, s, n) = run(
            FakeStore::with(pair()),
            2,
            vec![line("007")],
            Some(ledger_err.clone()),
        );
        assert_eq!(e, ledger_err);
        assert_eq!(s.sets().len(), 1);
        assert_eq!(n, 1);

        // Stale version: the set is the call that fails; no append, no commit.
        let store = FakeStore::with(pair()).fail(Fail::Stale);
        let (e, s, n) = run(store, 2, vec![line("007")], None);
        assert_eq!(e.code, ErrorCode::VersionStale);
        assert_eq!(s.sets().len(), 1);
        assert_eq!(n, 0);
        // Every MockTx above had `times(0)` on commit, checked when each Tx dropped.
    }
}
