// U0.7 visible tests. Full names are `ports::<name>` so the issue's
// `cargo nextest run --workspace -E 'test(/ports/)'` selects them once U0.0/U0.9 adds the workspace.

mod ports {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;
    use toolaah_ports::*;

    fn manifest_dir() -> PathBuf {
        // Runtime path: shared CARGO_TARGET_DIR reuses test binaries compiled
        // in another worktree, so env!("CARGO_MANIFEST_DIR") can point at a
        // directory that no longer exists (ADR-024 R9).
        std::env::var_os("CARGO_MANIFEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
    }

    fn root() -> PathBuf {
        manifest_dir().join("../..")
    }

    /// Std-only block-on for the ready futures the mocks return; tokio is not a dependency.
    #[cfg(feature = "mock")]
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

    #[cfg(feature = "mock")]
    #[test]
    // `returning` closures yield `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
    #[allow(clippy::result_large_err)]
    fn ports_compile_with_feature_mock() {
        use std::sync::Arc;
        use toolaah_types::{EventSeq, Money};

        let mut ledger = MockLedger::new();
        ledger
            .expect_verify_chain()
            .times(1)
            .returning(|| Ok(EventSeq::new(7)));
        let ledger: Arc<dyn Ledger + Send + Sync> = Arc::new(ledger);
        assert_eq!(block_on(ledger.verify_chain()), Ok(EventSeq::new(7)));

        let mut db = MockDb::new();
        db.expect_quorum_probe()
            .returning(|| Err(Error::new(ErrorCode::QuorumLost, "vps down")));
        let db: Arc<dyn Db + Send + Sync> = Arc::new(db);
        let err = block_on(db.quorum_probe()).unwrap_err();
        assert_eq!(err.code, ErrorCode::QuorumLost);
        assert_eq!(err.code.num(), 3001);

        let mut pricing = MockPricing::new();
        pricing
            .expect_round_inr()
            .returning(|_| Err(PricingErr::Overflow));
        let pricing: Arc<dyn Pricing + Send + Sync> = Arc::new(pricing);
        let exact = toolaah_types::value_at_rate(
            toolaah_types::Qty::from_e4(10_000),
            Money::from_paise(100),
            toolaah_types::Qty::from_e4(10_000),
        )
        .unwrap();
        assert_eq!(pricing.round_inr(exact), Err(PricingErr::Overflow));

        let _: Arc<dyn Idem + Send + Sync> = Arc::new(MockIdem::new());
        let _: Arc<dyn SiteConfig + Send + Sync> = Arc::new(MockSiteConfig::new());
        let _: Arc<dyn Settings + Send + Sync> = Arc::new(MockSettings::new());
        let _: Arc<dyn PartyService + Send + Sync> = Arc::new(MockPartyService::new());
        let _: Arc<dyn AliasMatcher + Send + Sync> = Arc::new(MockAliasMatcher::new());
        let _: Arc<dyn Units + Send + Sync> = Arc::new(MockUnits::new());
        let _: Arc<dyn Tax + Send + Sync> = Arc::new(MockTax::new());
        let _: Arc<dyn TradeService + Send + Sync> = Arc::new(MockTradeService::new());
        let _: Arc<dyn StockService + Send + Sync> = Arc::new(MockStockService::new());
        let _: Arc<dyn AllocEngine + Send + Sync> = Arc::new(MockAllocEngine::new());
        let _: Arc<dyn AllocService + Send + Sync> = Arc::new(MockAllocService::new());
        let _: Arc<dyn ExcessLedger + Send + Sync> = Arc::new(MockExcessLedger::new());
        let _: Arc<dyn DocStore + Send + Sync> = Arc::new(MockDocStore::new());
        let _: Arc<dyn Series + Send + Sync> = Arc::new(MockSeries::new());
        let _: Arc<dyn Render + Send + Sync> = Arc::new(MockRender::new());
        let _: Arc<dyn DoService + Send + Sync> = Arc::new(MockDoService::new());
        let _: Arc<dyn VaultDelivery + Send + Sync> = Arc::new(MockVaultDelivery::new());
        let _: Arc<dyn TemplateStore + Send + Sync> = Arc::new(MockTemplateStore::new());
        let _: Arc<dyn DeliveryService + Send + Sync> = Arc::new(MockDeliveryService::new());
        let _: Arc<dyn Recon + Send + Sync> = Arc::new(MockRecon::new());
        let _: Arc<dyn Asks + Send + Sync> = Arc::new(MockAsks::new());
        let _: Arc<dyn Outbox + Send + Sync> = Arc::new(MockOutbox::new());
        let _: Arc<dyn Notify + Send + Sync> = Arc::new(MockNotify::new());
        let _: Arc<dyn WaParse + Send + Sync> = Arc::new(MockWaParse::new());
        let _: Arc<dyn WaFlow + Send + Sync> = Arc::new(MockWaFlow::new());
        let _: Arc<dyn Api + Send + Sync> = Arc::new(MockApi::new());
        let _: Arc<dyn Read + Send + Sync> = Arc::new(MockRead::new());
        let _: Arc<dyn Sheet + Send + Sync> = Arc::new(MockSheet::new());
        let _: Arc<dyn Ingest + Send + Sync> = Arc::new(MockIngest::new());
        let _: Arc<dyn AiAdapter + Send + Sync> = Arc::new(MockAiAdapter::new());
        let _: Arc<dyn Prompts + Send + Sync> = Arc::new(MockPrompts::new());
        let _: Arc<dyn WaBridge + Send + Sync> = Arc::new(MockWaBridge::new());
        let _: Arc<dyn Ui + Send + Sync> = Arc::new(MockUi::new());
        let _: Arc<dyn Deploy + Send + Sync> = Arc::new(MockDeploy::new());
        let _: Arc<dyn Ops + Send + Sync> = Arc::new(MockOps::new());
        let _: Arc<dyn Metrics + Send + Sync> = Arc::new(MockMetrics::new());
        let _: Arc<dyn E2e + Send + Sync> = Arc::new(MockE2e::new());
    }

    /// Module ids in the `03-hld-modules.md` §2 table, M37 (core-bin, no port) excluded.
    fn hld_module_ids(md: &str) -> Vec<String> {
        let mut ids = Vec::new();
        let mut in_section = false;
        for line in md.lines() {
            if line.starts_with("## ") {
                in_section = line.starts_with("## 2 ");
                continue;
            }
            if !in_section || !line.starts_with("|M") {
                continue;
            }
            let id = line.trim_start_matches('|').split('|').next().unwrap();
            let digits = &id[1..];
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if id != "M37" {
                ids.push(id.to_string());
            }
        }
        ids
    }

    fn src_text() -> String {
        let src = manifest_dir().join("src");
        let mut text = String::new();
        for entry in fs::read_dir(&src).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                text.push_str(&fs::read_to_string(&path).unwrap());
            }
        }
        text
    }

    #[test]
    fn every_module_has_a_trait() {
        let md = fs::read_to_string(root().join("03-hld-modules.md")).unwrap();
        let table = hld_module_ids(&md);
        assert!(table.contains(&"M01".to_string()), "parsed no ids: {table:?}");

        let ports: Vec<&str> = MODULE_PORTS.iter().map(|(id, _)| *id).collect();
        let table_set: BTreeSet<&str> = table.iter().map(String::as_str).collect();
        let port_set: BTreeSet<&str> = ports.iter().copied().collect();
        assert_eq!(ports.len(), port_set.len(), "duplicate id in MODULE_PORTS");
        for id in &table_set {
            assert!(port_set.contains(id), "{id} has no entry in MODULE_PORTS");
        }
        for id in &port_set {
            assert!(
                table_set.contains(id),
                "{id} is in MODULE_PORTS but not in the HLD table"
            );
        }
        assert_eq!(
            ports, table,
            "MODULE_PORTS order differs from the HLD table"
        );

        let src = src_text();
        for (id, names) in MODULE_PORTS {
            assert!(!names.is_empty(), "{id} has no trait");
            for name in *names {
                assert!(!name.is_empty(), "{id} has an empty trait name");
                let decl = format!("pub trait {name}:");
                assert!(src.contains(&decl), "{id}: no `{decl}` in src");
            }
        }
    }

    fn assert_copy<T: Copy>() {}

    #[test]
    fn pure_port_errors_are_copy() {
        assert_copy::<PricingErr>();
        assert_copy::<TaxErr>();
        assert_copy::<SolveErr>();
        assert_copy::<RenderErr>();
        assert_copy::<ParseErr>();
        assert_copy::<IngestErr>();

        let p = PricingErr::MissingField("mcx_paise");
        let p2 = p;
        assert_eq!(p, p2);
        let t = TaxErr::UnknownProfile;
        let t2 = t;
        assert_eq!(t, t2);
        let s = SolveErr::TooMany(101);
        let s2 = s;
        assert_eq!(s, s2);
        let r = RenderErr::Asset([7; 32]);
        let r2 = r;
        assert_eq!(r, r2);
        let w = ParseErr::Ambiguous("mcx", "net");
        let w2 = w;
        assert_eq!(w, w2);
        let i = IngestErr::Timeout;
        let i2 = i;
        assert_eq!(i, i2);
    }

    /// CR-048 (ADR-012-m11 items 6 and 7): `Plan.needs_review` defaults to false and
    /// `SolveErr` has no `Deadline`.
    #[test]
    fn plan_needs_review_defaults_false() {
        let plan = Plan::default();
        assert!(!plan.needs_review);
        assert!(plan.lines.is_empty());
        for e in [SolveErr::Infeasible, SolveErr::TooMany(129)] {
            match e {
                SolveErr::Infeasible | SolveErr::TooMany(_) => {}
            }
        }
    }

    /// `(num, code)` of every `[[error]]` table in `contracts/errors.toml`, parsed by hand.
    fn parse_errors_toml(toml: &str) -> Vec<(u16, String)> {
        let mut out = Vec::new();
        let mut current: Option<(Option<u16>, Option<String>)> = None;
        let mut finish = |cur: Option<(Option<u16>, Option<String>)>| {
            if let Some((num, code)) = cur {
                out.push((num.expect("missing num"), code.expect("missing code")));
            }
        };
        for line in toml.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[[error]]" {
                finish(current.take());
                current = Some((None, None));
                continue;
            }
            let entry = current.as_mut().expect("key outside [[error]]");
            let (key, value) = line.split_once('=').expect("expected key = value");
            let value = value.trim();
            match key.trim() {
                "num" => entry.0 = Some(value.parse().unwrap()),
                "code" => entry.1 = Some(value.trim_matches('"').to_string()),
                _ => {}
            }
        }
        finish(current.take());
        out
    }

    #[test]
    fn error_codes_match_errors_toml() {
        let toml = fs::read_to_string(root().join("contracts/errors.toml")).unwrap();
        let expected = parse_errors_toml(&toml);
        assert_eq!(expected.len(), 26);

        let actual: Vec<(u16, String)> = ErrorCode::ALL
            .iter()
            .map(|c| (*c as u16, c.as_str().to_string()))
            .collect();
        assert_eq!(actual, expected);
        for c in ErrorCode::ALL {
            assert_eq!(c.num(), *c as u16);
        }

        let e = Error::new(ErrorCode::VersionStale, "stale");
        assert_eq!(e.code.as_str(), "VERSION_STALE");
        assert!(e.fields.is_empty());
        assert_eq!(e.ask_id, None);
    }

    #[test]
    fn cr_043_settle_dup_held_and_ask_cas_failed() {
        assert_eq!(ErrorCode::SettleDupHeld.num(), 2009);
        assert_eq!(ErrorCode::SettleDupHeld.as_str(), "SETTLE_DUP_HELD");
        assert_eq!(ErrorCode::AskCasFailed.num(), 2010);
        assert_eq!(ErrorCode::AskCasFailed.as_str(), "ASK_CAS_FAILED");

        let at = ErrorCode::ALL
            .iter()
            .position(|c| *c == ErrorCode::ClaimLeaseLost)
            .expect("ClaimLeaseLost in ALL");
        assert_eq!(
            &ErrorCode::ALL[at..at + 3],
            &[
                ErrorCode::ClaimLeaseLost,
                ErrorCode::SettleDupHeld,
                ErrorCode::AskCasFailed
            ]
        );
    }

    #[test]
    fn cr_047_gate_still_closed_and_approval_required() {
        assert_eq!(ErrorCode::GateStillClosed.num(), 2011);
        assert_eq!(ErrorCode::GateStillClosed.as_str(), "GATE_STILL_CLOSED");
        assert_eq!(ErrorCode::ApprovalRequired.num(), 2012);
        assert_eq!(ErrorCode::ApprovalRequired.as_str(), "APPROVAL_REQUIRED");

        let at = ErrorCode::ALL
            .iter()
            .position(|c| *c == ErrorCode::AskCasFailed)
            .expect("AskCasFailed in ALL");
        assert_eq!(
            &ErrorCode::ALL[at..at + 3],
            &[
                ErrorCode::AskCasFailed,
                ErrorCode::GateStillClosed,
                ErrorCode::ApprovalRequired
            ]
        );
    }

    #[test]
    fn cr_095_invoice_state() {
        assert_eq!(ErrorCode::InvoiceState.num(), 2019);
        assert_eq!(ErrorCode::InvoiceState.as_str(), "INVOICE_STATE");

        let at = ErrorCode::ALL
            .iter()
            .position(|c| *c == ErrorCode::ApprovalRequired)
            .expect("ApprovalRequired in ALL");
        assert_eq!(
            &ErrorCode::ALL[at..at + 3],
            &[
                ErrorCode::ApprovalRequired,
                ErrorCode::InvoiceState,
                ErrorCode::QuorumLost
            ]
        );
    }

    /// CR-157: a `Tx` that defines only `commit` gets `INTERNAL` from the `fetch_text` default body.
    #[test]
    fn cr_157_fetch_text_default_is_internal() {
        use std::task::{Context, Poll, Waker};

        struct CommitOnly;

        #[async_trait::async_trait]
        impl Tx for CommitOnly {
            async fn commit(self: Box<Self>) -> Result<(), Error> {
                Ok(())
            }
        }

        let mut tx = CommitOnly;
        let mut fut = std::pin::pin!(tx.fetch_text("SELECT 'abc'::text", &[]));
        let mut cx = Context::from_waker(Waker::noop());
        let out = loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                break out;
            }
        };
        let err = out.expect_err("default fetch_text must fail");
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(
            err.detail,
            "Tx::fetch_text is implemented only by the database adapter"
        );
    }
}
