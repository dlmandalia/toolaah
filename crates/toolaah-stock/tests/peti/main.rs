// U2.31 visible tests (FR-125, AT-FR-125-a..e, GC-17). Full names are `peti::<name>`.

mod peti {
    // `peti_count` returns `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
    #![allow(clippy::result_large_err)]

    use toolaah_ports::{Commodity, Error, ErrorCode};
    use toolaah_stock::peti::peti_count;
    use toolaah_types::{CommodityId, Qty, Version};

    /// 1 kg at 1e-4 kg.
    const KG: i64 = 10_000;

    /// Silver as seeded by `contracts/sql/0001_unit_commodity.sql`: peti of 30 kg (300000).
    fn silver() -> Commodity {
        with_package(Some(Qty::from_e4(300_000)))
    }

    /// Gold as seeded by `contracts/sql/0001_unit_commodity.sql`: `package_qty` null.
    fn gold() -> Commodity {
        with_package(None)
    }

    fn with_package(package_qty: Option<Qty>) -> Commodity {
        let mut c = Commodity::new(
            CommodityId::new(1),
            "silver",
            "Silver",
            "kg",
            Qty::from_e4(0),
            true,
            Version::new(1),
        );
        c.package_qty = package_qty;
        c
    }

    fn kg(n: i64) -> Qty {
        Qty::from_e4(n * KG)
    }

    #[track_caller]
    fn assert_validation(res: Result<Option<u32>, Error>, field: &str) {
        let err = match res {
            Ok(v) => panic!("expected VALIDATION on {field}, got Ok({v:?})"),
            Err(e) => e,
        };
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.code.num(), 1001);
        assert_eq!(err.fields.len(), 1, "{err:?}");
        assert_eq!(err.fields[0].path, field);
    }

    #[test]
    fn at_fr_125_a() {
        let s = silver();
        assert_eq!(
            peti_count(&s, Qty::from_e4(300_000), None).ok(),
            Some(Some(1))
        );
        assert_eq!(
            peti_count(&s, Qty::from_e4(300_010), None).ok(),
            Some(Some(2))
        );
        assert_eq!(peti_count(&s, kg(955), None).ok(), Some(Some(32)));
    }

    #[test]
    fn at_fr_125_b() {
        let s = silver();
        assert_eq!(peti_count(&s, kg(955), Some(31)).ok(), Some(Some(31)));
        assert_eq!(peti_count(&s, kg(955), None).ok(), Some(Some(32)));
    }

    #[test]
    fn at_fr_125_c() {
        let g = gold();
        let g100 = Qty::from_e4(1_000); // 100 g at 1e-4 kg
        assert_eq!(peti_count(&g, g100, None).ok(), Some(None));
        assert_eq!(peti_count(&g, g100, Some(5)).ok(), Some(None));
    }

    /// Exact ceiling reference in i128.
    fn reference(q: i64, p: i64) -> i128 {
        let (q, p) = (i128::from(q), i128::from(p));
        (q + p - 1) / p
    }

    #[test]
    fn at_fr_125_d() {
        // Deterministic sweep in place of a proptest (evidence/U2.31/defects.md D1).
        let s = silver();
        let p = 300_000_i64;
        let check = |q: i64| {
            let want = reference(q, p);
            let got = peti_count(&s, Qty::from_e4(q), None);
            if want > i128::from(u32::MAX) {
                assert_validation(got, "qty");
            } else {
                let n = match got {
                    Ok(Some(n)) => n,
                    other => panic!("q={q}: {other:?}"),
                };
                assert!(n >= 1, "q={q}");
                assert_eq!(i128::from(n), want, "q={q}");
            }
        };
        for q in 1..=3_000_000_i64 {
            check(q);
        }
        // u32 overflow boundary: u32::MAX petis exactly, one e4 more, and i64 extremes.
        let max_ok = i64::from(u32::MAX) * p;
        for q in [
            max_ok - p,
            max_ok - 1,
            max_ok,
            max_ok + 1,
            max_ok + p,
            i64::MAX / 2,
            i64::MAX - p,
            i64::MAX - 1,
            i64::MAX,
        ] {
            check(q);
        }
        for k in 0..64 {
            let base = 1_i64 << (k % 63);
            check(base);
            check(base.saturating_mul(7).saturating_add(13));
        }
        assert_validation(peti_count(&s, Qty::from_e4(max_ok + 1), None), "qty");
        assert_eq!(
            peti_count(&s, Qty::from_e4(max_ok), None).ok(),
            Some(Some(u32::MAX))
        );
        // Entered n is returned unchanged for any qty.
        for n in (1..=1_000_u32).chain([u32::MAX / 2, u32::MAX - 1, u32::MAX]) {
            for q in [1, 299_999, 300_000, 9_550_000, i64::MAX] {
                assert_eq!(peti_count(&s, Qty::from_e4(q), Some(n)).ok(), Some(Some(n)));
            }
        }
    }

    #[test]
    fn at_fr_125_e() {
        for c in [silver(), gold()] {
            for q in [0, -1, -300_000, i64::MIN] {
                assert_validation(peti_count(&c, Qty::from_e4(q), None), "qty");
                assert_validation(peti_count(&c, Qty::from_e4(q), Some(3)), "qty");
            }
        }
    }

    #[test]
    fn gc17_peti_955_960_961() {
        let s = silver();
        assert_eq!(peti_count(&s, kg(955), None).ok(), Some(Some(32)));
        assert_eq!(peti_count(&s, kg(960), None).ok(), Some(Some(32)));
        assert_eq!(peti_count(&s, kg(961), None).ok(), Some(Some(33)));
    }

    #[test]
    fn entered_zero_is_validation() {
        assert_validation(peti_count(&silver(), kg(955), Some(0)), "peti");
    }

    #[test]
    fn package_qty_zero_is_validation() {
        let bad = with_package(Some(Qty::from_e4(0)));
        assert_validation(peti_count(&bad, kg(955), None), "package_qty");
        assert_validation(peti_count(&bad, kg(955), Some(3)), "package_qty");
        let neg = with_package(Some(Qty::from_e4(-300_000)));
        assert_validation(peti_count(&neg, kg(955), None), "package_qty");
    }

    #[test]
    fn recompute_after_cut_uses_new_qty() {
        let s = silver();
        assert_eq!(peti_count(&s, kg(961), None).ok(), Some(Some(33)));
        assert_eq!(peti_count(&s, kg(955), None).ok(), Some(Some(32)));
    }
}
