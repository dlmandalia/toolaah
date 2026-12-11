// U1.8 visible tests. Full names are `numbers_alias::<name>` so the issue's
// `cargo nextest run -p toolaah-party -E 'test(/numbers_alias/)'` selects them.

// `returning` closures yield `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#[allow(clippy::result_large_err)]
mod numbers_alias {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    use mockall::predicate::eq;
    use toolaah_party::numbers_alias::{
        ExactAliasMatcher, NumberStore, add_number, normalize_alias, normalize_number,
    };
    use toolaah_ports::{AliasMatcher, Error, ErrorCode, Party, PartyCreate, Source, WriteCtx};
    use toolaah_types::{LegalEntityId, PartyId, Version};

    mockall::mock! {
        Store {}
        impl NumberStore for Store {
            async fn get_party(&self, id: PartyId) -> Result<Option<Party>, Error>;
            async fn number_owner(&self, wa_number: &str) -> Result<Option<PartyId>, Error>;
            async fn insert_number(
                &self,
                id: PartyId,
                expected: Version,
                wa_number: &str,
            ) -> Result<Party, Error>;
        }
    }

    /// Drives a future to completion; mock futures are ready on first poll.
    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    fn ctx() -> WriteCtx {
        WriteCtx::new(Source::Ui, "ui")
    }

    fn party(id: i64, version: i32) -> Party {
        Party::new(
            PartyId::new(id),
            Version::new(version),
            PartyCreate::new(
                format!("P{id}"),
                format!("Party {id}"),
                LegalEntityId::new(1),
            ),
        )
    }

    fn has_field(err: &Error, path: &str) -> bool {
        err.fields.iter().any(|f| f.path == path)
    }

    /// AT-FR-74-a: a party holds numbers 1..n; adding a second keeps the first.
    #[test]
    fn at_fr_74_a() {
        let id = PartyId::new(7);
        // (party_id, wa_number) rows the store holds, plus the party's version.
        let rows: Arc<Mutex<Vec<(PartyId, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let version = Arc::new(Mutex::new(5));

        let mut store = MockStore::new();
        let v = version.clone();
        store
            .expect_get_party()
            .with(eq(id))
            .returning(move |_| Ok(Some(party(7, *v.lock().unwrap()))));
        let r = rows.clone();
        store.expect_number_owner().returning(move |n| {
            Ok(r.lock()
                .unwrap()
                .iter()
                .find(|(_, num)| num == n)
                .map(|(p, _)| *p))
        });
        let (r, v) = (rows.clone(), version.clone());
        store
            .expect_insert_number()
            .times(2)
            .returning(move |pid, expected, n| {
                let mut cur = v.lock().unwrap();
                assert_eq!(expected.get(), *cur);
                r.lock().unwrap().push((pid, n.to_string()));
                *cur += 1;
                Ok(party(pid.get(), *cur))
            });

        let first = block_on(add_number(
            &store,
            &ctx(),
            id,
            Version::new(5),
            "+91 98765 43210".into(),
        ))
        .unwrap();
        assert_eq!(first.version, Version::new(6));
        let second = block_on(add_number(
            &store,
            &ctx(),
            id,
            first.version,
            "(022) 2345-6789".into(),
        ))
        .unwrap();
        assert_eq!(second.version, Version::new(7));

        let held = rows.lock().unwrap().clone();
        assert_eq!(
            held,
            vec![
                (id, "919876543210".to_string()),
                (id, "02223456789".to_string())
            ]
        );
    }

    #[test]
    fn numbers_alias_implements_port_against_mock() {
        // Same argument and result types as `PartyService::add_number`.
        let _shape: fn(&'static MockStore, &'static WriteCtx, PartyId, Version, String) -> _ =
            add_number::<MockStore>;

        let id = PartyId::new(1);
        let mut store = MockStore::new();
        store
            .expect_get_party()
            .returning(|_| Ok(Some(party(1, 3))));
        store.expect_number_owner().returning(|_| Ok(None));
        store
            .expect_insert_number()
            .with(eq(id), eq(Version::new(3)), eq("919876543210"))
            .times(1)
            .returning(|_, _, _| Ok(party(1, 4)));
        let out: Result<Party, Error> = block_on(add_number(
            &store,
            &ctx(),
            id,
            Version::new(3),
            "+91 98765-43210".into(),
        ));
        assert_eq!(out.unwrap().version, Version::new(4));

        // Re-adding a number the party already holds: Ok, same version, no write.
        let mut store = MockStore::new();
        store
            .expect_get_party()
            .returning(|_| Ok(Some(party(1, 4))));
        store
            .expect_number_owner()
            .with(eq("919876543210"))
            .returning(move |_| Ok(Some(id)));
        store.expect_insert_number().times(0);
        let again = block_on(add_number(
            &store,
            &ctx(),
            id,
            Version::new(4),
            "919876543210".into(),
        ))
        .unwrap();
        assert_eq!(again.version, Version::new(4));
    }

    #[test]
    fn numbers_alias_matcher_implements_port() {
        let m = ExactAliasMatcher::new([("Ramesh Gold", PartyId::new(1))]);
        let port: Arc<dyn AliasMatcher> = Arc::new(m);
        let dyn_ref: &dyn AliasMatcher = port.as_ref();
        assert_eq!(
            dyn_ref.match_alias("ramesh gold"),
            Ok(Some(PartyId::new(1)))
        );
    }

    #[test]
    fn numbers_alias_errors_typed_zero_writes() {
        let id = PartyId::new(1);
        let other = PartyId::new(2);
        let run = |store: &MockStore, expected: i32, number: &str| {
            block_on(add_number(
                store,
                &ctx(),
                id,
                Version::new(expected),
                number.to_string(),
            ))
        };
        let no_write = |known: bool, owner: Option<PartyId>| {
            let mut s = MockStore::new();
            s.expect_get_party()
                .returning(move |_| Ok(known.then(|| party(1, 3))));
            s.expect_number_owner().returning(move |_| Ok(owner));
            s.expect_insert_number().times(0);
            s
        };

        let err = run(&no_write(false, None), 3, "9876543210").unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);

        let err = run(&no_write(true, None), 2, "9876543210").unwrap_err();
        assert_eq!(err.code, ErrorCode::VersionStale);

        for bad in ["", "abc", "1234567", "1234567890123456"] {
            let err = run(&no_write(true, None), 3, bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::Validation, "input {bad:?}");
            assert!(has_field(&err, "wa_number"), "input {bad:?}");
        }

        let err = run(&no_write(true, Some(other)), 3, "9876543210").unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert!(has_field(&err, "wa_number"));

        // A store write error comes back unchanged; the one write is tried once.
        let boom = Error::new(ErrorCode::RetryExhausted, "store failed");
        let mut s = MockStore::new();
        s.expect_get_party().returning(|_| Ok(Some(party(1, 3))));
        s.expect_number_owner().returning(|_| Ok(None));
        let b = boom.clone();
        s.expect_insert_number()
            .times(1)
            .returning(move |_, _, _| Err(b.clone()));
        assert_eq!(run(&s, 3, "9876543210"), Err(boom));
    }

    #[test]
    fn numbers_alias_normalise_number_rules() {
        assert_eq!(
            normalize_number("+91 98765-43210").as_deref(),
            Some("919876543210")
        );
        assert_eq!(normalize_number("12345678").as_deref(), Some("12345678"));
        assert_eq!(
            normalize_number("123456789012345").as_deref(),
            Some("123456789012345")
        );
        assert_eq!(normalize_number("++919876543210"), None);
        assert_eq!(normalize_number("98765\u{0663}43210"), None);
        assert_eq!(normalize_number("1234567"), None);
    }

    #[test]
    fn numbers_alias_matcher_normalises_input() {
        let a = PartyId::new(1);
        let m = ExactAliasMatcher::new([("Ramesh Gold", a)]);
        assert_eq!(m.match_alias("Ramesh Gold"), Ok(Some(a)));
        assert_eq!(m.match_alias("  ramesh   GOLD "), Ok(Some(a)));
        assert_eq!(normalize_alias("  Ramesh\t\u{00A0}GOLD "), "ramesh gold");
    }

    #[test]
    fn numbers_alias_matcher_unknown_and_empty_none() {
        let m = ExactAliasMatcher::new([("Ramesh Gold", PartyId::new(1))]);
        assert_eq!(m.match_alias("Suresh"), Ok(None));
        assert_eq!(m.match_alias(""), Ok(None));
        assert_eq!(m.match_alias("   "), Ok(None));
    }

    #[test]
    fn numbers_alias_matcher_duplicate_same_party_one_hit() {
        let a = PartyId::new(1);
        let m = ExactAliasMatcher::new([("Ramesh", a), ("Ramesh", a), (" RAMESH ", a)]);
        assert_eq!(m.match_alias("ramesh"), Ok(Some(a)));
    }

    #[test]
    fn numbers_alias_matcher_two_parties_ambiguous() {
        let m = ExactAliasMatcher::new(vec![
            ("Shah".to_string(), PartyId::new(1)),
            ("shah".to_string(), PartyId::new(2)),
        ]);
        let err = m.match_alias("SHAH").unwrap_err();
        assert_eq!(err.code, ErrorCode::Ambiguous);
        assert_eq!(err.ask_id, None);
    }
}
