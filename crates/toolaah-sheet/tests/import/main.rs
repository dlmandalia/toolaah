//! U1.68 M27 sheet history import tests: `HistoryImport` against a fake `SheetSource` and a fake
//! `ImportStore` (AT-FR-41-a, AT-FR-87-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fakes return it,
// as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod import {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use toolaah_ports::{Error, ErrorCode, IstDate, Sheet, Source, WriteCtx};
    use toolaah_sheet::import::{
        BATCH_MAX, HistoryImport, ImportRecord, ImportSide, ImportStore, OldExcessNote, SheetRow,
        SheetSource,
    };
    use toolaah_types::{Money, Qty};

    /// Runs a future that never waits; the fakes are ready on the first poll.
    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    /// Returns a fixed row list or a fixed error.
    struct FakeSource(Result<Vec<SheetRow>, Error>);

    impl SheetSource for FakeSource {
        async fn rows(&self) -> Result<Vec<SheetRow>, Error> {
            self.0.clone()
        }
    }

    /// Store operation kinds, for `FakeStore::fail_on`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Op {
        Records,
        Notes,
        Commit,
    }

    /// One store call, with the batch length where there is one.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Call {
        Records(usize),
        Notes(usize),
        Commit,
        Rollback,
    }

    #[derive(Default)]
    struct State {
        calls: Vec<Call>,
        ctxs: Vec<WriteCtx>,
        staged_records: Vec<ImportRecord>,
        staged_notes: Vec<OldExcessNote>,
        committed_records: Vec<ImportRecord>,
        committed_notes: Vec<OldExcessNote>,
        /// Fail the n-th (1-based) call of this kind.
        fail_on: Option<(Op, usize)>,
        seen: [usize; 3],
    }

    impl State {
        /// Logs a call; returns the injected error if this call is the one to fail.
        fn enter(&mut self, op: Op, call: Call, ctx: &WriteCtx) -> Result<(), Error> {
            self.calls.push(call);
            self.ctxs.push(ctx.clone());
            let i = op as usize;
            self.seen[i] += 1;
            if self.fail_on == Some((op, self.seen[i])) {
                return Err(Error::new(ErrorCode::RetryExhausted, "store down"));
            }
            Ok(())
        }
    }

    /// Records every call; the handle is shared so the test can inspect it after `import`.
    #[derive(Clone, Default)]
    struct FakeStore(Arc<Mutex<State>>);

    impl FakeStore {
        fn failing(op: Op, n: usize) -> FakeStore {
            let store = FakeStore::default();
            store.0.lock().unwrap().fail_on = Some((op, n));
            store
        }

        fn calls(&self) -> Vec<Call> {
            self.0.lock().unwrap().calls.clone()
        }

        fn ctxs(&self) -> Vec<WriteCtx> {
            self.0.lock().unwrap().ctxs.clone()
        }

        fn records(&self) -> Vec<ImportRecord> {
            self.0.lock().unwrap().committed_records.clone()
        }

        fn notes(&self) -> Vec<OldExcessNote> {
            self.0.lock().unwrap().committed_notes.clone()
        }

        fn record_batches(&self) -> Vec<usize> {
            self.calls()
                .into_iter()
                .filter_map(|c| match c {
                    Call::Records(n) => Some(n),
                    _ => None,
                })
                .collect()
        }
    }

    impl ImportStore for FakeStore {
        async fn write_records(&self, ctx: &WriteCtx, batch: &[ImportRecord]) -> Result<(), Error> {
            let mut s = self.0.lock().unwrap();
            s.enter(Op::Records, Call::Records(batch.len()), ctx)?;
            s.staged_records.extend_from_slice(batch);
            Ok(())
        }

        async fn write_notes(&self, ctx: &WriteCtx, batch: &[OldExcessNote]) -> Result<(), Error> {
            let mut s = self.0.lock().unwrap();
            s.enter(Op::Notes, Call::Notes(batch.len()), ctx)?;
            s.staged_notes.extend_from_slice(batch);
            Ok(())
        }

        async fn commit(&self, ctx: &WriteCtx) -> Result<(), Error> {
            let mut s = self.0.lock().unwrap();
            s.enter(Op::Commit, Call::Commit, ctx)?;
            let records = std::mem::take(&mut s.staged_records);
            let notes = std::mem::take(&mut s.staged_notes);
            s.committed_records.extend(records);
            s.committed_notes.extend(notes);
            Ok(())
        }

        fn rollback(&self) {
            let mut s = self.0.lock().unwrap();
            s.calls.push(Call::Rollback);
            s.staged_records.clear();
            s.staged_notes.clear();
        }
    }

    fn ctx() -> WriteCtx {
        let mut ctx = WriteCtx::new(Source::System, "importer");
        ctx.msg_id = Some("m1".into());
        ctx
    }

    /// A valid booking row `Trades!<i>` / `B<i>`.
    fn booking(i: usize) -> SheetRow {
        SheetRow {
            row_key: format!("Trades!{i}"),
            booking_ref: format!("B{i}"),
            legal_entity: "LE-A".into(),
            party: "P1".into(),
            commodity: "GOLD".into(),
            side: "buy".into(),
            qty: "1".into(),
            rate: "100".into(),
            date: "2024-01-15".into(),
            old_excess: String::new(),
        }
    }

    /// The record `booking(i)` parses to.
    fn booking_record(i: usize) -> ImportRecord {
        ImportRecord {
            row_key: format!("Trades!{i}"),
            booking_ref: format!("B{i}"),
            legal_entity: "LE-A".into(),
            party: "P1".into(),
            commodity: "GOLD".into(),
            side: ImportSide::Buy,
            qty: Qty::from_e4(10_000),
            rate: Money::from_paise(10_000),
            trade_day: IstDate {
                year: 2024,
                month: 1,
                day: 15,
            },
        }
    }

    fn bookings(n: usize) -> Vec<SheetRow> {
        (0..n).map(booking).collect()
    }

    fn run(rows: Vec<SheetRow>, store: &FakeStore) -> Result<(), Error> {
        let import = HistoryImport::new(FakeSource(Ok(rows)), store.clone());
        block_on(import.import(&ctx()))
    }

    #[test]
    fn at_fr_41_a() {
        // Exact values, trimmed text, case-insensitive side.
        let mut special = booking(1);
        special.party = "  Acme  ".into();
        special.side = "SELL".into();
        special.qty = "1.2345".into();
        special.rate = "72500.50".into();
        special.date = "2024-02-29".into();
        let mut expected_special = booking_record(1);
        expected_special.party = "Acme".into();
        expected_special.side = ImportSide::Sell;
        expected_special.qty = Qty::from_e4(12345);
        expected_special.rate = Money::from_paise(7_250_050);
        expected_special.trade_day = IstDate {
            year: 2024,
            month: 2,
            day: 29,
        };
        let mut third = booking(2);
        third.qty = "10".into();
        let mut expected_third = booking_record(2);
        expected_third.qty = Qty::from_e4(100_000);

        let store = FakeStore::default();
        assert_eq!(run(vec![booking(0), special, third], &store), Ok(()));
        assert_eq!(
            store.records(),
            vec![booking_record(0), expected_special, expected_third]
        );
        assert!(store.notes().is_empty());
        assert_eq!(store.calls(), vec![Call::Records(3), Call::Commit]);

        // All history, batched by BATCH_MAX, in source order, none dropped or duplicated.
        assert_eq!(BATCH_MAX, 500);
        let store = FakeStore::default();
        assert_eq!(run(bookings(1201), &store), Ok(()));
        assert_eq!(store.record_batches(), vec![500, 500, 201]);
        let keys: Vec<String> = store.records().into_iter().map(|r| r.row_key).collect();
        let want: Vec<String> = (0..1201).map(|i| format!("Trades!{i}")).collect();
        assert_eq!(keys, want);
        assert_eq!(
            store.calls().iter().filter(|c| **c == Call::Commit).count(),
            1
        );
        // Every store call got the caller's ctx unchanged.
        assert_eq!(store.ctxs().len(), 4);
        assert!(store.ctxs().iter().all(|c| *c == ctx()));

        // Empty sheet: Ok and no store call at all.
        let store = FakeStore::default();
        assert_eq!(run(Vec::new(), &store), Ok(()));
        assert!(store.calls().is_empty());
    }

    #[test]
    fn at_fr_87_a() {
        let note_only = SheetRow {
            row_key: "Excess!2".into(),
            booking_ref: String::new(),
            legal_entity: "LE-A".into(),
            commodity: "GOLD".into(),
            old_excess: "  old sheet: 1.2345 kg excess ".into(),
            ..SheetRow::default()
        };
        let mut with_excess = booking(7);
        with_excess.old_excess = "0.5 kg".into();

        let store = FakeStore::default();
        assert_eq!(run(vec![note_only, with_excess], &store), Ok(()));

        // The booking row imports exactly as it would with no old excess.
        let plain = FakeStore::default();
        assert_eq!(run(vec![booking(7)], &plain), Ok(()));
        assert_eq!(store.records(), vec![booking_record(7)]);
        assert_eq!(store.records(), plain.records());

        // Both excess cells become notes only: verbatim text, not cleared, no qty or money.
        let want = vec![
            OldExcessNote {
                row_key: "Excess!2".into(),
                legal_entity: "LE-A".into(),
                commodity: "GOLD".into(),
                text: "old sheet: 1.2345 kg excess".into(),
                cleared: false,
            },
            OldExcessNote {
                row_key: "Trades!7".into(),
                legal_entity: "LE-A".into(),
                commodity: "GOLD".into(),
                text: "0.5 kg".into(),
                cleared: false,
            },
        ];
        assert_eq!(store.notes(), want);
        assert!(store.notes().iter().all(|n| !n.cleared));
        assert_eq!(
            store.calls(),
            vec![Call::Records(1), Call::Notes(2), Call::Commit]
        );
    }

    /// `Sheet` built the way the later integrator will: `import` delegates to `HistoryImport`.
    struct TestSheet(HistoryImport<FakeSource, FakeStore>);

    fn internal() -> Error {
        Error::new(ErrorCode::Internal, "not this unit")
    }

    #[async_trait]
    impl Sheet for TestSheet {
        async fn mirror(&self, _payload: String) -> Result<(), Error> {
            Err(internal())
        }
        async fn import(&self, ctx: &WriteCtx) -> Result<(), Error> {
            self.0.import(ctx).await
        }
        async fn shadow_diff(&self) -> Result<u32, Error> {
            Err(internal())
        }
        async fn rollback(&self, _ctx: &WriteCtx) -> Result<(), Error> {
            Err(internal())
        }
    }

    /// A `Sheet` whose `import` returns a fixed result, standing in for `MockSheet` (the `mock`
    /// feature of `toolaah-ports` is not enabled for this crate's dev builds).
    struct FixedSheet(Result<(), Error>);

    #[async_trait]
    impl Sheet for FixedSheet {
        async fn mirror(&self, _payload: String) -> Result<(), Error> {
            Err(internal())
        }
        async fn import(&self, _ctx: &WriteCtx) -> Result<(), Error> {
            self.0.clone()
        }
        async fn shadow_diff(&self) -> Result<u32, Error> {
            Err(internal())
        }
        async fn rollback(&self, _ctx: &WriteCtx) -> Result<(), Error> {
            Err(internal())
        }
    }

    /// A caller written only against the port.
    fn call_import(sheet: &dyn Sheet) -> Result<(), ErrorCode> {
        block_on(sheet.import(&ctx())).map_err(|e| e.code)
    }

    #[test]
    fn import_implements_port_against_mock() {
        let store = FakeStore::default();
        let sheet: Arc<dyn Sheet> = Arc::new(TestSheet(HistoryImport::new(
            FakeSource(Ok(bookings(3))),
            store.clone(),
        )));
        assert_eq!(block_on(sheet.import(&ctx())), Ok(()));
        assert_eq!(
            store.records(),
            vec![booking_record(0), booking_record(1), booking_record(2)]
        );
        assert_eq!(
            call_import(sheet.as_ref()),
            call_import(&FixedSheet(Ok(())))
        );

        let mut bad = booking(1);
        bad.qty = "0".into();
        let failing = TestSheet(HistoryImport::new(
            FakeSource(Ok(vec![booking(0), bad])),
            FakeStore::default(),
        ));
        let fixed = FixedSheet(Err(Error::new(ErrorCode::Validation, "bad row")));
        assert_eq!(call_import(&failing), Err(ErrorCode::Validation));
        assert_eq!(call_import(&failing), call_import(&fixed));
    }

    /// Asserts a VALIDATION error naming `row_key` and the field path, with zero store calls.
    fn assert_rejected(rows: Vec<SheetRow>, row_key: &str, path: &str) {
        let store = FakeStore::default();
        let err = run(rows, &store).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{path}: {err:?}");
        assert!(err.detail.contains(row_key), "{path}: {err:?}");
        assert!(
            err.fields.iter().any(|f| f.path == path),
            "expected field {path} in {err:?}"
        );
        assert!(store.calls().is_empty(), "{path}: {:?}", store.calls());
    }

    /// `booking(0)` followed by `booking(1)` changed by `edit`; it must fail on `rows[1].<field>`.
    fn reject_second(field: &str, edit: impl FnOnce(&mut SheetRow)) {
        let mut bad = booking(1);
        edit(&mut bad);
        let key = bad.row_key.clone();
        assert_rejected(vec![booking(0), bad], &key, &format!("rows[1].{field}"));
    }

    #[test]
    fn import_errors_typed_zero_writes() {
        for qty in [
            "1.23456",
            "0",
            "-1",
            "abc",
            "99999999999999999999",
            "1.",
            "",
        ] {
            reject_second("qty", |r| r.qty = qty.into());
        }
        for rate in ["1.234", "-5", "x"] {
            reject_second("rate", |r| r.rate = rate.into());
        }
        reject_second("side", |r| r.side = "hold".into());
        for date in ["2023-02-29", "29-02-2024", "2024-13-01", "2024-04-31"] {
            reject_second("date", |r| r.date = date.into());
        }
        reject_second("party", |r| r.party = "   ".into());
        reject_second("booking_ref", |r| {
            r.booking_ref = String::new();
            r.old_excess = String::new();
        });
        reject_second("legal_entity", |r| {
            r.booking_ref = String::new();
            r.legal_entity = String::new();
            r.old_excess = "1 kg".into();
        });
        // Duplicates: the second occurrence fails.
        reject_second("row_key", |r| r.row_key = "Trades!0".into());
        reject_second("booking_ref", |r| r.booking_ref = "B0".into());

        // Validation finishes before the first write: one bad row late in 600.
        let mut rows = bookings(600);
        rows[550].qty = "abc".into();
        assert_rejected(rows, "Trades!550", "rows[550].qty");

        // Source failure.
        let store = FakeStore::default();
        let import = HistoryImport::new(
            FakeSource(Err(Error::new(ErrorCode::QuorumLost, "sheet down"))),
            store.clone(),
        );
        let err = block_on(import.import(&ctx())).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(err.detail.contains("source"), "{err:?}");
        assert!(err.detail.contains("QUORUM_LOST"), "{err:?}");
        assert!(store.calls().is_empty());

        // Store failures: rollback once, never commit after a failure, nothing committed.
        let mut with_note = bookings(1201);
        with_note[3].old_excess = "2 kg".into();
        let cases = [
            (
                Op::Records,
                2,
                vec![Call::Records(500), Call::Records(500), Call::Rollback],
            ),
            (
                Op::Notes,
                1,
                vec![
                    Call::Records(500),
                    Call::Records(500),
                    Call::Records(201),
                    Call::Notes(1),
                    Call::Rollback,
                ],
            ),
            (
                Op::Commit,
                1,
                vec![
                    Call::Records(500),
                    Call::Records(500),
                    Call::Records(201),
                    Call::Notes(1),
                    Call::Commit,
                    Call::Rollback,
                ],
            ),
        ];
        for (op, n, want) in cases {
            let store = FakeStore::failing(op, n);
            let err = run(with_note.clone(), &store).unwrap_err();
            assert_eq!(err.code, ErrorCode::Internal, "{op:?}: {err:?}");
            assert!(err.detail.contains("store"), "{op:?}: {err:?}");
            assert!(err.detail.contains("RETRY_EXHAUSTED"), "{op:?}: {err:?}");
            assert_eq!(store.calls(), want, "{op:?}");
            assert!(store.records().is_empty(), "{op:?}");
            assert!(store.notes().is_empty(), "{op:?}");
        }
    }
}
