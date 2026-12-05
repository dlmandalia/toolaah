#![cfg(feature = "postgres")]
#![allow(clippy::result_large_err)]
// U2.00e DB-backed tests for `PgExcessStore` and `ExcessLedgerService<PgExcessStore>`
// (compose.test.yml `db` profile; run with `--features postgres`). Each test skips when
// `TOOLAAH_TEST_DB_URL` is unset. Full names are `pg::<name>`.

mod support;

mod pg {
    use std::sync::Arc;

    use tokio::sync::Barrier;
    use toolaah_excess::excess::{ExcessEntry, ExcessLedgerService, ExcessStore};
    use toolaah_excess::pg::PgExcessStore;
    use toolaah_ports::{ErrorCode, ExcessEntryIn, ExcessLedger};
    use toolaah_types::{AllocationId, ExcessEntryId, Qty};

    use crate::support::{Seed, TestDb, test_db, wait_for_lock_waiter};

    const STORE: PgExcessStore = PgExcessStore::new();
    const WAIT: &str = "5s";

    async fn world(name: &str) -> Option<(TestDb, Seed)> {
        let db = test_db(name).await?;
        let seed = db.seed().await;
        Some((db, seed))
    }

    fn entry_in(s: Seed, e4: i64) -> ExcessEntryIn {
        ExcessEntryIn::new(
            s.legal_entity_id,
            s.commodity_id,
            Qty::from_e4(e4),
            s.alloc_id,
        )
    }

    fn expected(id: i64, s: Seed, e4: i64, reverses_id: Option<i64>) -> ExcessEntry {
        ExcessEntry {
            id: ExcessEntryId::new(id),
            legal_entity_id: s.legal_entity_id,
            commodity_id: s.commodity_id,
            qty_delta: Qty::from_e4(e4),
            alloc_id: s.alloc_id,
            reverses_id: reverses_id.map(ExcessEntryId::new),
        }
    }

    #[tokio::test]
    async fn insert_plain_writes_row() {
        let Some((db, s)) = world("insert_plain").await else {
            return;
        };
        let mut tx = db.tx(WAIT).await;
        let id = STORE.insert(&mut tx, entry_in(s, 351), None).await.unwrap();
        tx.commit().await.unwrap();

        let row = db.row(id.get()).await;
        assert_eq!(
            row,
            (
                s.legal_entity_id.get(),
                s.commodity_id.get(),
                351,
                s.alloc_id.get(),
                None
            )
        );
        assert_eq!(db.count("select count(*) from excess_entry").await, 1);
    }

    #[tokio::test]
    async fn insert_reversal_sets_reverses_id() {
        let Some((db, s)) = world("insert_reversal").await else {
            return;
        };
        let original = db.entry(s, 351, None).await;
        let mut tx = db.tx(WAIT).await;
        let id = STORE
            .insert(
                &mut tx,
                entry_in(s, -351),
                Some(ExcessEntryId::new(original)),
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let row = db.row(id.get()).await;
        assert_eq!(row.2, -351);
        assert_eq!(row.4, Some(original));
    }

    #[tokio::test]
    async fn insert_unknown_alloc_is_internal_and_rolls_back() {
        let Some((db, s)) = world("insert_unknown_alloc").await else {
            return;
        };
        let mut tx = db.tx(WAIT).await;
        let mut bad = entry_in(s, 351);
        bad.alloc_id = AllocationId::new(s.alloc_id.get() + 1000);
        let err = STORE.insert(&mut tx, bad, None).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
        drop(tx);

        assert_eq!(db.count("select count(*) from excess_entry").await, 0);
    }

    #[tokio::test]
    async fn get_plain_entry() {
        let Some((db, s)) = world("get_plain").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        let mut tx = db.tx(WAIT).await;
        let got = STORE.get(&mut tx, ExcessEntryId::new(id)).await.unwrap();
        assert_eq!(got, Some(expected(id, s, 351, None)));
    }

    #[tokio::test]
    async fn get_reversal_entry() {
        let Some((db, s)) = world("get_reversal").await else {
            return;
        };
        let original = db.entry(s, 351, None).await;
        let id = db.entry(s, -351, Some(original)).await;
        let mut tx = db.tx(WAIT).await;
        let got = STORE.get(&mut tx, ExcessEntryId::new(id)).await.unwrap();
        assert_eq!(got, Some(expected(id, s, -351, Some(original))));
    }

    #[tokio::test]
    async fn get_unknown_is_none() {
        let Some((db, s)) = world("get_unknown").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        let mut tx = db.tx(WAIT).await;
        let got = STORE
            .get(&mut tx, ExcessEntryId::new(id + 1000))
            .await
            .unwrap();
        assert_eq!(got, None);
        // The txn is still usable after the empty read.
        assert!(
            STORE
                .get(&mut tx, ExcessEntryId::new(id))
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn get_lock_conflict_is_busy() {
        let Some((db, s)) = world("get_lock_conflict").await else {
            return;
        };
        let id = ExcessEntryId::new(db.entry(s, 351, None).await);
        let mut a = db.tx(WAIT).await;
        assert!(STORE.get(&mut a, id).await.unwrap().is_some());

        let mut b = db.tx("100ms").await;
        let err = STORE.get(&mut b, id).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy, "{err:?}");
        drop(b);

        drop(a);
        let mut c = db.tx(WAIT).await;
        assert_eq!(
            STORE.get(&mut c, id).await.unwrap(),
            Some(expected(id.get(), s, 351, None))
        );
    }

    #[tokio::test]
    async fn is_reversed_false_without_reversal() {
        let Some((db, s)) = world("is_reversed_false").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        let mut tx = db.tx(WAIT).await;
        assert!(
            !STORE
                .is_reversed(&mut tx, ExcessEntryId::new(id))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn is_reversed_true_after_reversal() {
        let Some((db, s)) = world("is_reversed_true").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        db.entry(s, -351, Some(id)).await;
        let mut tx = db.tx(WAIT).await;
        assert!(
            STORE
                .is_reversed(&mut tx, ExcessEntryId::new(id))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn is_reversed_unknown_is_false() {
        let Some((db, s)) = world("is_reversed_unknown").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        let mut tx = db.tx(WAIT).await;
        assert!(
            !STORE
                .is_reversed(&mut tx, ExcessEntryId::new(id + 1000))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn service_post_reverse_commit() {
        let Some((db, s)) = world("service_post_reverse").await else {
            return;
        };
        let svc = ExcessLedgerService::new(STORE);
        let mut tx = db.tx(WAIT).await;
        let original = svc.post(&mut tx, entry_in(s, 351)).await.unwrap();
        let reversal = svc.reverse(&mut tx, original).await.unwrap();
        tx.commit().await.unwrap();

        assert_eq!(
            db.row(reversal.get()).await,
            (
                s.legal_entity_id.get(),
                s.commodity_id.get(),
                -351,
                s.alloc_id.get(),
                Some(original.get())
            )
        );
        assert_eq!(db.reversals(original.get()).await, 1);
    }

    #[tokio::test]
    async fn service_second_reverse_and_reverse_of_reversal_are_validation() {
        let Some((db, s)) = world("service_second_reverse").await else {
            return;
        };
        let svc = ExcessLedgerService::new(STORE);
        let mut tx = db.tx(WAIT).await;
        let original = svc.post(&mut tx, entry_in(s, 351)).await.unwrap();
        let reversal = svc.reverse(&mut tx, original).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = db.tx(WAIT).await;
        let again = svc.reverse(&mut tx, original).await.unwrap_err();
        println!(
            "second reverse: {} {}",
            again.code.num(),
            again.code.as_str()
        );
        assert_eq!(again.code, ErrorCode::Validation, "{again:?}");
        let of_reversal = svc.reverse(&mut tx, reversal).await.unwrap_err();
        println!(
            "reverse of reversal: {} {}",
            of_reversal.code.num(),
            of_reversal.code.as_str()
        );
        assert_eq!(of_reversal.code, ErrorCode::Validation, "{of_reversal:?}");
        tx.commit().await.unwrap();

        assert_eq!(db.count("select count(*) from excess_entry").await, 2);
    }

    #[tokio::test]
    async fn service_reverse_unknown_is_not_found() {
        let Some((db, s)) = world("service_reverse_unknown").await else {
            return;
        };
        let id = db.entry(s, 351, None).await;
        let svc = ExcessLedgerService::new(STORE);
        let mut tx = db.tx(WAIT).await;
        let err = svc
            .reverse(&mut tx, ExcessEntryId::new(id + 1000))
            .await
            .unwrap_err();
        println!("reverse unknown: {} {}", err.code.num(), err.code.as_str());
        assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");
        drop(tx);
        assert_eq!(db.count("select count(*) from excess_entry").await, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_double_reversal_one_wins() {
        let Some((db, s)) = world("concurrent_double_reversal").await else {
            return;
        };
        let id = ExcessEntryId::new(db.entry(s, 351, None).await);
        let svc = Arc::new(ExcessLedgerService::new(STORE));
        let start = Arc::new(Barrier::new(2));
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let mut tx = db.tx(WAIT).await;
            let svc = Arc::clone(&svc);
            let start = Arc::clone(&start);
            let pool = db.pool.clone();
            tasks.push(tokio::spawn(async move {
                start.wait().await;
                let res = svc.reverse(&mut tx, id).await;
                if res.is_ok() {
                    // Hold the row lock until the other reverse is blocked on it, then commit.
                    wait_for_lock_waiter(&pool).await;
                    tx.commit().await.unwrap();
                }
                res
            }));
        }
        let mut oks = 0;
        let mut validations = 0;
        for t in tasks {
            match t.await.unwrap() {
                Ok(_) => oks += 1,
                Err(e) if e.code == ErrorCode::Validation => validations += 1,
                Err(e) => panic!("unexpected {e:?}"),
            }
        }
        let rows = db.reversals(id.get()).await;
        println!("concurrent reverse: ok={oks} validation={validations} reversal_rows={rows}");
        assert_eq!((oks, validations, rows), (1, 1, 1));
    }
}
