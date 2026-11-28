//! U1.26 M13 `excess` tests: `ExcessLedgerService` over an in-memory `ExcessStore` (AT-FR-86-a, AT-FR-87-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake store and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod excess {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use toolaah_excess::excess::{
        ExcessEntry, ExcessLedgerService, ExcessStore, OldSheetNote, balance,
    };
    use toolaah_ports::{
        Error, ErrorCode, ExcessEntryIn, ExcessLedger, MockExcessLedger, MockTx, Tx,
    };
    use toolaah_types::{AllocationId, CommodityId, ExcessEntryId, LegalEntityId, Qty};

    const A: LegalEntityId = LegalEntityId::new(1);
    const B: LegalEntityId = LegalEntityId::new(2);
    const C: CommodityId = CommodityId::new(7);
    const ALLOC: AllocationId = AllocationId::new(40);

    /// Runs a future that never waits; the fake store's futures are ready on the first poll.
    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    #[derive(Debug, Default)]
    struct State {
        rows: Vec<ExcessEntry>,
        inserts: usize,
        fail_get: Option<Error>,
        fail_insert: Option<Error>,
    }

    /// In-memory `ExcessStore` that keeps every row and counts every `insert`.
    #[derive(Clone, Debug, Default)]
    struct FakeStore(Arc<Mutex<State>>);

    impl FakeStore {
        fn rows(&self) -> Vec<ExcessEntry> {
            self.0.lock().unwrap().rows.clone()
        }

        fn inserts(&self) -> usize {
            self.0.lock().unwrap().inserts
        }

        fn get_row(&self, id: ExcessEntryId) -> Option<ExcessEntry> {
            self.rows().into_iter().find(|r| r.id == id)
        }
    }

    impl ExcessStore for FakeStore {
        async fn insert(
            &self,
            _tx: &mut Box<dyn Tx>,
            entry: ExcessEntryIn,
            reverses_id: Option<ExcessEntryId>,
        ) -> Result<ExcessEntryId, Error> {
            let mut s = self.0.lock().unwrap();
            if let Some(err) = s.fail_insert.clone() {
                return Err(err);
            }
            s.inserts += 1;
            let id = ExcessEntryId::new(i64::try_from(s.rows.len()).unwrap() + 1);
            s.rows.push(ExcessEntry {
                id,
                legal_entity_id: entry.legal_entity_id,
                commodity_id: entry.commodity_id,
                qty_delta: entry.qty_delta,
                alloc_id: entry.alloc_id,
                reverses_id,
            });
            Ok(id)
        }

        async fn get(
            &self,
            _tx: &mut Box<dyn Tx>,
            id: ExcessEntryId,
        ) -> Result<Option<ExcessEntry>, Error> {
            let s = self.0.lock().unwrap();
            if let Some(err) = s.fail_get.clone() {
                return Err(err);
            }
            Ok(s.rows.iter().find(|r| r.id == id).copied())
        }

        async fn is_reversed(
            &self,
            _tx: &mut Box<dyn Tx>,
            id: ExcessEntryId,
        ) -> Result<bool, Error> {
            let s = self.0.lock().unwrap();
            Ok(s.rows.iter().any(|r| r.reverses_id == Some(id)))
        }
    }

    /// A `Tx` that fails the test if `commit` is called.
    fn tx() -> Box<dyn Tx> {
        let mut tx = MockTx::new();
        tx.expect_commit().times(0);
        Box::new(tx)
    }

    fn entry(le: LegalEntityId, e4: i64) -> ExcessEntryIn {
        ExcessEntryIn::new(le, C, Qty::from_e4(e4), ALLOC)
    }

    fn assert_code(res: Result<ExcessEntryId, Error>, code: ErrorCode) -> Error {
        let err = res.expect_err("expected an error");
        assert_eq!(err.code, code, "{err:?}");
        err
    }

    #[test]
    fn at_fr_86_a() {
        let store = FakeStore::default();
        let svc = ExcessLedgerService::new(store.clone());
        let mut tx = tx();

        let first = block_on(svc.post(&mut tx, entry(A, 351))).unwrap();
        assert_eq!(store.get_row(first).unwrap().qty_delta.e4(), 351);
        block_on(svc.post(&mut tx, entry(A, -120))).unwrap();
        block_on(svc.post(&mut tx, entry(B, 10_000))).unwrap();

        assert_eq!(balance(&store.rows(), A, C).unwrap(), Qty::from_e4(231));
        assert_eq!(balance(&store.rows(), B, C).unwrap(), Qty::from_e4(10_000));
        let other = CommodityId::new(8);
        assert_eq!(balance(&store.rows(), A, other).unwrap(), Qty::from_e4(0));

        let before = store.get_row(first).unwrap();
        let rev = block_on(svc.reverse(&mut tx, first)).unwrap();
        let row = store.get_row(rev).unwrap();
        assert_eq!(row.qty_delta, Qty::from_e4(-351));
        assert_eq!(row.legal_entity_id, A);
        assert_eq!(row.commodity_id, C);
        assert_eq!(row.alloc_id, ALLOC);
        assert_eq!(row.reverses_id, Some(first));
        assert_eq!(balance(&store.rows(), A, C).unwrap(), Qty::from_e4(-120));
        assert_eq!(balance(&store.rows(), B, C).unwrap(), Qty::from_e4(10_000));
        assert_eq!(store.get_row(first).unwrap(), before);
        assert_eq!(store.rows().len(), 4);

        let big = ExcessEntry {
            id: ExcessEntryId::new(1),
            legal_entity_id: A,
            commodity_id: C,
            qty_delta: Qty::from_e4(i64::MAX),
            alloc_id: ALLOC,
            reverses_id: None,
        };
        let err = balance(&[big, big], A, C).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }

    #[test]
    fn at_fr_87_a() {
        let store = FakeStore::default();
        let svc = ExcessLedgerService::new(store.clone());
        let mut tx = tx();
        block_on(svc.post(&mut tx, entry(A, 500))).unwrap();
        block_on(svc.post(&mut tx, entry(B, 25))).unwrap();
        let inserts = store.inserts();
        let bal_a = balance(&store.rows(), A, C).unwrap();
        let bal_b = balance(&store.rows(), B, C).unwrap();

        let mut note = OldSheetNote::new(A, C, "old sheet: 1.2345 kg".to_string());
        assert!(!note.cleared());
        assert_eq!(note.legal_entity_id(), A);
        assert_eq!(note.commodity_id(), C);
        assert_eq!(note.text(), "old sheet: 1.2345 kg");
        note.clear();
        assert!(note.cleared());

        assert_eq!(store.inserts(), inserts);
        assert_eq!(balance(&store.rows(), A, C).unwrap(), bal_a);
        assert_eq!(balance(&store.rows(), B, C).unwrap(), bal_b);
    }

    /// A caller written only against the port.
    fn post_then_reverse(
        ledger: &dyn ExcessLedger,
        tx: &mut Box<dyn Tx>,
        e: ExcessEntryIn,
    ) -> (ExcessEntryId, ExcessEntryId) {
        let posted = block_on(ledger.post(tx, e)).unwrap();
        let reversed = block_on(ledger.reverse(tx, posted)).unwrap();
        (posted, reversed)
    }

    #[test]
    fn excess_implements_port_against_mock() {
        let store = FakeStore::default();
        let svc: Arc<dyn ExcessLedger> = Arc::new(ExcessLedgerService::new(store.clone()));
        let mut tx = tx();
        let real = post_then_reverse(svc.as_ref(), &mut tx, entry(A, 351));
        assert_eq!(real, (ExcessEntryId::new(1), ExcessEntryId::new(2)));
        assert_eq!(store.inserts(), 2);

        let mut mock = MockExcessLedger::new();
        mock.expect_post()
            .times(1)
            .returning(|_, _| Ok(ExcessEntryId::new(1)));
        mock.expect_reverse().times(1).returning(|_, id| {
            assert_eq!(id, ExcessEntryId::new(1));
            Ok(ExcessEntryId::new(2))
        });
        let mock: Arc<dyn ExcessLedger> = Arc::new(mock);
        let mut tx = self::tx();
        assert_eq!(
            post_then_reverse(mock.as_ref(), &mut tx, entry(A, 351)),
            real
        );
    }

    #[test]
    fn excess_errors_typed_zero_writes() {
        let store = FakeStore::default();
        let svc = ExcessLedgerService::new(store.clone());
        let mut tx = tx();
        let plain = block_on(svc.post(&mut tx, entry(A, 100))).unwrap();
        let reversal = block_on(svc.reverse(&mut tx, plain)).unwrap();
        let min = block_on(svc.post(&mut tx, entry(A, i64::MIN))).unwrap();
        let n = store.inserts();

        let err = assert_code(
            block_on(svc.post(&mut tx, entry(A, 0))),
            ErrorCode::Validation,
        );
        assert!(err.fields.iter().any(|f| f.path == "qty_delta"), "{err:?}");
        assert_eq!(store.inserts(), n);

        let unknown = ExcessEntryId::new(999);
        assert_code(block_on(svc.reverse(&mut tx, unknown)), ErrorCode::NotFound);
        assert_eq!(store.inserts(), n);

        assert_code(
            block_on(svc.reverse(&mut tx, reversal)),
            ErrorCode::Validation,
        );
        assert_eq!(store.inserts(), n);

        assert_code(block_on(svc.reverse(&mut tx, plain)), ErrorCode::Validation);
        assert_eq!(store.inserts(), n);

        assert_code(block_on(svc.reverse(&mut tx, min)), ErrorCode::Validation);
        assert_eq!(store.inserts(), n);

        let internal = Error::new(ErrorCode::Internal, "store down");
        store.0.lock().unwrap().fail_get = Some(internal.clone());
        let fresh = block_on(svc.post(&mut tx, entry(B, 5))).unwrap();
        let n = store.inserts();
        let err = block_on(svc.reverse(&mut tx, fresh)).unwrap_err();
        assert_eq!(err, internal);
        assert_eq!(store.inserts(), n);

        {
            let mut s = store.0.lock().unwrap();
            s.fail_get = None;
            s.fail_insert = Some(internal.clone());
        }
        let err = block_on(svc.post(&mut tx, entry(B, 5))).unwrap_err();
        assert_eq!(err, internal);
        let err = block_on(svc.reverse(&mut tx, fresh)).unwrap_err();
        assert_eq!(err, internal);
        assert_eq!(store.inserts(), n);
    }
}
