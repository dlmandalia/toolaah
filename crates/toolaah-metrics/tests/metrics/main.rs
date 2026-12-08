//! U1.107 M35 metrics tests (binary `metrics`). Every test path starts with `metrics::`, so
//! `cargo nextest run -p toolaah-metrics -E 'test(/metrics/)'` selects all of them.
// Test closures return `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod metrics {
    use std::future::{Future, ready};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use toolaah_metrics::metrics::{
        CostLine, MetricsRecorder, MetricsStore, RSS_ALARM_BYTES, RSS_LIMIT_BYTES, RssLevel,
        RssSample, attempt_outcome_text, classify_rss, cost_summary, p95, parse_vm_rss,
        process_rss_bytes, reallot_latency, reply_latency, save_latency,
    };
    use toolaah_ports::{AiAttemptRow, AttemptOutcome, Error, ErrorCode, LatencyRow, Metrics};
    use toolaah_types::Money;

    /// Drives a future with no runtime; the fake's futures are ready at once.
    fn block_on<F: Future>(fut: F) -> F::Output {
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

    /// One store call with its argument, in the order the fake saw it.
    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Latency(LatencyRow),
        Rss(RssSample),
        Ai(AiAttemptRow),
    }

    /// In-memory `MetricsStore`: logs every call and returns the injected error, if any.
    #[derive(Clone, Default)]
    struct FakeStore {
        calls: Arc<Mutex<Vec<Call>>>,
        fail: Arc<Mutex<Option<Error>>>,
    }

    impl FakeStore {
        fn failing(err: Error) -> FakeStore {
            let fake = FakeStore::default();
            *lock(&fake.fail) = Some(err);
            fake
        }

        fn calls(&self) -> Vec<Call> {
            lock(&self.calls).clone()
        }

        fn record(&self, call: Call) -> Result<(), Error> {
            lock(&self.calls).push(call);
            match lock(&self.fail).clone() {
                Some(err) => Err(err),
                None => Ok(()),
            }
        }
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl MetricsStore for FakeStore {
        fn insert_latency(
            &self,
            row: &LatencyRow,
        ) -> impl Future<Output = Result<(), Error>> + Send {
            ready(self.record(Call::Latency(row.clone())))
        }

        fn insert_rss(&self, sample: &RssSample) -> impl Future<Output = Result<(), Error>> + Send {
            ready(self.record(Call::Rss(sample.clone())))
        }

        fn insert_ai_attempt(
            &self,
            row: &AiAttemptRow,
        ) -> impl Future<Output = Result<(), Error>> + Send {
            ready(self.record(Call::Ai(row.clone())))
        }
    }

    fn recorder(fake: &FakeStore) -> Arc<dyn Metrics> {
        Arc::new(MetricsRecorder::new(fake.clone()))
    }

    fn wa_row() -> LatencyRow {
        let mut row = LatencyRow::default();
        row.path = "wa".into();
        row.outcome = "ok".into();
        row.t0 = Some(1_000);
        row.t1 = Some(1_010);
        row.t2 = Some(1_050);
        row.t3 = Some(1_200);
        row.t4 = Some(1_400);
        row.t5 = Some(1_450);
        row.t6 = Some(1_500);
        row.t7 = Some(1_800);
        row
    }

    fn save_row(t2: i64, t_commit: i64, t_visible: i64) -> LatencyRow {
        let mut row = LatencyRow::default();
        row.path = "save".into();
        row.outcome = "ok".into();
        row.t2 = Some(t2);
        row.t_commit = Some(t_commit);
        row.t_visible = Some(t_visible);
        row
    }

    fn attempt(
        provider: &str,
        model: &str,
        tokens: Option<i32>,
        cost: Option<i64>,
    ) -> AiAttemptRow {
        let mut row = AiAttemptRow::new("claim-1", 1, provider, model, AttemptOutcome::Ok, 900, 20);
        row.tokens = tokens;
        row.cost_paise = cost.map(Money::from_paise);
        row
    }

    fn paths(err: &Error) -> Vec<String> {
        err.fields.iter().map(|f| f.path.to_string()).collect()
    }

    fn rules(err: &Error) -> Vec<String> {
        err.fields.iter().map(|f| f.rule.to_string()).collect()
    }

    const OUTCOMES: [(AttemptOutcome, &str); 8] = [
        (AttemptOutcome::Ok, "ok"),
        (AttemptOutcome::Timeout, "timeout"),
        (AttemptOutcome::Limit, "limit"),
        (AttemptOutcome::Error, "error"),
        (AttemptOutcome::Invalid, "invalid"),
        (AttemptOutcome::Skipped, "skipped"),
        (AttemptOutcome::Busy, "busy"),
        (AttemptOutcome::Fenced, "fenced"),
    ];

    /// AT-NFR-1-a: reply latency t0 -> t7 is recorded as given and measured with a p95.
    #[test]
    fn at_nfr_1_a() {
        let fake = FakeStore::default();
        let metrics = recorder(&fake);
        let row = wa_row();
        assert_eq!(block_on(metrics.latency(row.clone())), Ok(()));
        assert_eq!(fake.calls(), vec![Call::Latency(row.clone())]);

        assert_eq!(reply_latency(&row), Some(800));

        let replies: Vec<i64> = (1..=20).rev().map(|i| i * 100).collect();
        assert_eq!(p95(&replies), Some(1_900));
        assert_eq!(p95(&[42]), Some(42));
        assert_eq!(p95(&[]), None);
        let hundred: Vec<i64> = (1..=100).rev().collect();
        assert_eq!(p95(&hundred), Some(95));

        let mut no_t7 = wa_row();
        no_t7.t7 = None;
        assert_eq!(reply_latency(&no_t7), None);
        let mut backwards = wa_row();
        backwards.t7 = Some(999);
        assert_eq!(reply_latency(&backwards), None);
        let mut overflow = wa_row();
        overflow.t0 = Some(i64::MIN);
        overflow.t7 = Some(i64::MAX);
        assert_eq!(reply_latency(&overflow), None);
    }

    /// AT-NFR-2-a: save (t2 -> COMMIT) and re-allot (COMMIT -> visible) latencies.
    #[test]
    fn at_nfr_2_a() {
        let fake = FakeStore::default();
        let metrics = recorder(&fake);
        let row = save_row(5_000, 5_180, 6_100);
        assert_eq!(block_on(metrics.latency(row.clone())), Ok(()));
        let calls = fake.calls();
        assert_eq!(calls, vec![Call::Latency(row.clone())]);
        let Some(Call::Latency(stored)) = calls.first() else {
            panic!("expected one latency call, got {calls:?}");
        };
        assert_eq!(stored.t0, None);
        assert_eq!(stored.t7, None);
        assert_eq!(stored.t_pickup, None);
        assert_eq!(stored.t_alloc_commit, None);

        assert_eq!(save_latency(&row), Some(180));
        assert_eq!(reallot_latency(&row), Some(920));
        assert_eq!(reply_latency(&row), None);

        let rows: Vec<LatencyRow> = (1..=20)
            .map(|i| save_row(0, i * 10, i * 10 + i * 50))
            .collect();
        let saves: Vec<i64> = rows.iter().filter_map(save_latency).collect();
        let reallots: Vec<i64> = rows.iter().filter_map(reallot_latency).collect();
        assert_eq!(saves.len(), 20);
        assert_eq!(p95(&saves), Some(190));
        assert_eq!(p95(&reallots), Some(950));

        let mut no_commit = save_row(5_000, 5_180, 6_100);
        no_commit.t_commit = None;
        assert_eq!(save_latency(&no_commit), None);
        assert_eq!(reallot_latency(&no_commit), None);
        assert_eq!(save_latency(&save_row(5_000, 4_999, 6_100)), None);
        assert_eq!(reallot_latency(&save_row(5_000, 5_180, 5_179)), None);
    }

    /// AT-NFR-7-a: every attempt is logged; cost per provider/model in integer paise.
    #[test]
    fn at_nfr_7_a() {
        let fake = FakeStore::default();
        let metrics = recorder(&fake);
        let mut expected = Vec::new();
        for (outcome, text) in OUTCOMES {
            assert_eq!(attempt_outcome_text(outcome), Ok(text));
            let mut row = attempt("gemini", "flash", Some(120), Some(3));
            row.outcome = outcome;
            assert_eq!(block_on(metrics.ai_cost(row.clone())), Ok(()));
            expected.push(Call::Ai(row));
        }
        assert_eq!(fake.calls(), expected);

        let rows = vec![
            attempt("openai", "mini", Some(100), Some(10)),
            attempt("gemini", "pro", None, None),
            attempt("gemini", "flash", Some(50), Some(7)),
            attempt("openai", "mini", None, None),
            attempt("gemini", "flash", Some(30), Some(4)),
            attempt("openai", "mini", Some(20), Some(5)),
            attempt("gemini", "flash", None, None),
            attempt("gemini", "pro", Some(9), None),
        ];
        let lines = cost_summary(&rows).expect("summary");
        assert_eq!(
            lines,
            vec![
                CostLine {
                    provider: "gemini".into(),
                    model: "flash".into(),
                    calls: 3,
                    calls_cost_unknown: 1,
                    tokens_total: 80,
                    cost_total: Money::from_paise(11),
                    cost_per_call_paise: Some(5),
                },
                CostLine {
                    provider: "gemini".into(),
                    model: "pro".into(),
                    calls: 2,
                    calls_cost_unknown: 2,
                    tokens_total: 9,
                    cost_total: Money::from_paise(0),
                    cost_per_call_paise: None,
                },
                CostLine {
                    provider: "openai".into(),
                    model: "mini".into(),
                    calls: 3,
                    calls_cost_unknown: 1,
                    tokens_total: 120,
                    cost_total: Money::from_paise(15),
                    cost_per_call_paise: Some(7),
                },
            ]
        );
        assert_eq!(cost_summary(&[]), Ok(Vec::new()));

        let big = [
            attempt("gemini", "flash", None, Some(i64::MAX)),
            attempt("gemini", "flash", None, Some(1)),
        ];
        let err = cost_summary(&big).expect_err("overflow");
        assert_eq!(err.code, ErrorCode::Internal);

        let negative_cost = [attempt("gemini", "flash", None, Some(-1))];
        let err = cost_summary(&negative_cost).expect_err("negative cost");
        assert_eq!(err.code, ErrorCode::Validation);
        let negative_tokens = [attempt("gemini", "flash", Some(-1), None)];
        let err = cost_summary(&negative_tokens).expect_err("negative tokens");
        assert_eq!(err.code, ErrorCode::Validation);
    }

    /// AT-NFR-19-a: core RSS samples are recorded; 850 MiB alarm, 1 GiB limit.
    #[test]
    fn at_nfr_19_a() {
        let fake = FakeStore::default();
        let metrics = recorder(&fake);
        let n = 600 * 1024 * 1024;
        assert_eq!(block_on(metrics.rss("core".into(), n)), Ok(()));
        assert_eq!(
            fake.calls(),
            vec![Call::Rss(RssSample {
                process: "core".into(),
                rss_bytes: n,
            })]
        );

        assert_eq!(RSS_ALARM_BYTES, 891_289_600);
        assert_eq!(RSS_LIMIT_BYTES, 1_073_741_824);
        assert_eq!(classify_rss(0), Ok(RssLevel::Ok));
        assert_eq!(classify_rss(RSS_ALARM_BYTES - 1), Ok(RssLevel::Ok));
        assert_eq!(classify_rss(RSS_ALARM_BYTES), Ok(RssLevel::Alarm));
        assert_eq!(classify_rss(RSS_LIMIT_BYTES), Ok(RssLevel::Alarm));
        assert_eq!(classify_rss(RSS_LIMIT_BYTES + 1), Ok(RssLevel::OverLimit));
        let err = classify_rss(-1).expect_err("negative rss");
        assert_eq!(err.code, ErrorCode::Validation);
    }

    /// CR-099: `VmRSS` in kB from a `/proc/self/status` text, as bytes.
    #[test]
    fn parse_vm_rss_reads_kb_as_bytes() {
        let status = "Name:\ttoolaah-core\nVmPeak:\t  912340 kB\nVmHWM:\t   81920 kB\n\
                      VmRSS:\t   71680 kB\nRssAnon:\t   40960 kB\nThreads:\t17\n";
        assert_eq!(parse_vm_rss(status), Some(71_680 * 1024));
    }

    /// CR-099: a missing line, a non-numeric value or an overflow is `None`, never a default.
    #[test]
    fn parse_vm_rss_rejects_bad_input() {
        assert_eq!(parse_vm_rss("Name:\tcore\nVmHWM:\t 81920 kB\n"), None);
        assert_eq!(parse_vm_rss(""), None);
        assert_eq!(parse_vm_rss("VmRSS:\t  lots kB\n"), None);
        assert_eq!(parse_vm_rss("VmRSS:\t  -5 kB\n"), None);
        assert_eq!(parse_vm_rss("VmRSS:\t  71680\n"), None);
        let over = format!("VmRSS:\t{} kB\n", i64::MAX / 1024 + 1);
        assert_eq!(parse_vm_rss(&over), None);
        let huge = format!("VmRSS:\t{}0 kB\n", u64::MAX);
        assert_eq!(parse_vm_rss(&huge), None);
    }

    /// CR-099: the live reader is `Some(n > 0)` on Linux and `None` elsewhere.
    #[test]
    fn process_rss_bytes_is_live_on_linux_only() {
        let rss = process_rss_bytes();
        if cfg!(target_os = "linux") {
            assert!(rss.is_some_and(|n| n > 0), "{rss:?}");
        } else {
            assert_eq!(rss, None);
        }
    }

    /// `MetricsRecorder` behind `dyn Metrics`: one matching store call per method.
    ///
    /// The ports `mock` feature is not enabled as a dev-dependency of this crate, so the
    /// `MockMetrics` half is not exercised here (noted in evidence/U1.107).
    #[test]
    fn metrics_implements_port_against_mock() {
        let fake = FakeStore::default();
        let metrics: Arc<dyn Metrics> = recorder(&fake);

        let row = wa_row();
        assert_eq!(block_on(metrics.latency(row.clone())), Ok(()));
        assert_eq!(fake.calls(), vec![Call::Latency(row.clone())]);

        assert_eq!(block_on(metrics.rss("wa-bridge".into(), 0)), Ok(()));
        let sample = RssSample {
            process: "wa-bridge".into(),
            rss_bytes: 0,
        };
        assert_eq!(
            fake.calls(),
            vec![Call::Latency(row.clone()), Call::Rss(sample.clone())]
        );

        let ai = attempt("openai", "mini", Some(10), Some(2));
        assert_eq!(block_on(metrics.ai_cost(ai.clone())), Ok(()));
        assert_eq!(
            fake.calls(),
            vec![Call::Latency(row), Call::Rss(sample), Call::Ai(ai)]
        );
    }

    /// Bad input: `Validation`, one `FieldErr` per bad field, zero store calls. Store errors
    /// pass through unchanged after exactly one call.
    #[test]
    fn metrics_errors_typed_zero_writes() {
        fn invalid(fake: &FakeStore, result: Result<(), Error>, want: &[&str]) -> Error {
            let err = result.expect_err("validation");
            assert_eq!(err.code, ErrorCode::Validation);
            assert_eq!(paths(&err), want);
            assert!(fake.calls().is_empty(), "store called: {:?}", fake.calls());
            err
        }

        // latency
        let fake = FakeStore::default();
        let metrics = recorder(&fake);
        let mut row = wa_row();
        row.path = String::new();
        let err = invalid(&fake, block_on(metrics.latency(row)), &["path"]);
        assert_eq!(rules(&err), ["non_empty"]);
        let mut row = wa_row();
        row.outcome = String::new();
        invalid(&fake, block_on(metrics.latency(row)), &["outcome"]);
        let mut row = wa_row();
        row.t3 = Some(-1);
        let err = invalid(&fake, block_on(metrics.latency(row)), &["t3"]);
        assert_eq!(rules(&err), ["non_negative"]);
        let mut row = save_row(1, 2, 3);
        row.t_commit = Some(-5);
        invalid(&fake, block_on(metrics.latency(row)), &["t_commit"]);
        let mut row = wa_row();
        row.path = String::new();
        row.t_visible = Some(-1);
        let err = invalid(
            &fake,
            block_on(metrics.latency(row)),
            &["path", "t_visible"],
        );
        assert_eq!(err.fields.len(), 2);

        // rss
        invalid(&fake, block_on(metrics.rss(String::new(), 1)), &["process"]);
        let err = invalid(
            &fake,
            block_on(metrics.rss("core".into(), -1)),
            &["rss_bytes"],
        );
        assert_eq!(rules(&err), ["non_negative"]);
        invalid(
            &fake,
            block_on(metrics.rss(String::new(), -1)),
            &["process", "rss_bytes"],
        );

        // ai_cost
        type Spoil = fn(&mut AiAttemptRow);
        let cases: Vec<(Spoil, &str, &str)> = vec![
            (|r| r.claim_key = String::new(), "claim_key", "non_empty"),
            (|r| r.provider = String::new(), "provider", "non_empty"),
            (|r| r.model = String::new(), "model", "non_empty"),
            (|r| r.attempt_id = -1, "attempt_id", "non_negative"),
            (|r| r.ms = -1, "ms", "non_negative"),
            (|r| r.queue_ms = -1, "queue_ms", "non_negative"),
            (|r| r.tokens = Some(-1), "tokens", "non_negative"),
            (
                |r| r.cost_paise = Some(Money::from_paise(-1)),
                "cost_paise",
                "non_negative",
            ),
        ];
        for (spoil, path, rule) in cases {
            let mut row = attempt("openai", "mini", Some(10), Some(2));
            spoil(&mut row);
            let err = invalid(&fake, block_on(metrics.ai_cost(row)), &[path]);
            assert_eq!(rules(&err), [rule]);
        }
        let mut row = attempt("openai", "mini", Some(10), Some(2));
        row.provider = String::new();
        row.ms = -3;
        let err = invalid(&fake, block_on(metrics.ai_cost(row)), &["provider", "ms"]);
        assert_eq!(err.fields.len(), 2);

        // store failures pass through unchanged, after exactly one call, with no retry
        for injected in [
            Error::new(ErrorCode::QuorumLost, "quorum lost"),
            Error::new(ErrorCode::Internal, "store broke"),
        ] {
            let fake = FakeStore::failing(injected.clone());
            let metrics = recorder(&fake);
            assert_eq!(block_on(metrics.latency(wa_row())), Err(injected.clone()));
            assert_eq!(fake.calls().len(), 1);

            let fake = FakeStore::failing(injected.clone());
            let metrics = recorder(&fake);
            assert_eq!(
                block_on(metrics.rss("core".into(), 1)),
                Err(injected.clone())
            );
            assert_eq!(fake.calls().len(), 1);

            let fake = FakeStore::failing(injected.clone());
            let metrics = recorder(&fake);
            let ai = attempt("openai", "mini", None, None);
            assert_eq!(block_on(metrics.ai_cost(ai)), Err(injected.clone()));
            assert_eq!(fake.calls().len(), 1);
        }
    }
}
