//! U2.48 `wire/booking_post.rs`: the held list, the clerk actions and the alert counts of
//! `/v1/booking-posts` (04-lld/08-delta-v042-api.md §2; paths/booking_post.yaml; FR-143, FR-144,
//! FR-146, FR-148, FR-149). The router runs in process against a fake `BookingPostApi` and a
//! `FakeClock`; the fake returns the U2.47 outcomes and errors the real adapter would.

mod wire_booking_post {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::extract::FromRef;
    use axum::http::{Request, StatusCode};
    use serde_json::{Value, json};
    use toolaah_clock::{Clock, FakeClock, UtcTime};
    use toolaah_core_bin::wire::booking_post::{
        Action, Alerts, BookingPostApi, Clerk, HeldRow, PostError, PostFut, router,
    };
    use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
    use toolaah_outbox::booking_post::txn::clerk::{ClerkOutcome, MarkSent};
    use toolaah_outbox::booking_post::txn::{expire, intent};
    use toolaah_outbox::booking_post::{
        BULLION_JID, BookingPostError, BookingPostId, BookingPostStore, BpState,
        MemBookingPostStore,
    };
    use toolaah_types::{OutboxId, TradeId, Version};
    use tower::ServiceExt;

    /// 2027-01-15 03:00 UTC.
    const T: i64 = 1_800_000_000_000_000;

    /// One trait call as the fake saw it.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Call {
        Held(Option<BpState>),
        Resend(BookingPostId, Version),
        MarkSent(MarkSent, UtcTime, Option<String>),
        Drop(BookingPostId, Version, String),
        Alerts,
    }

    /// Fake U2.47: records each call and answers from `state`, as the clerk txns do for one row.
    struct FakeApi {
        state: BpState,
        rows: Vec<HeldRow>,
        calls: Mutex<Vec<Call>>,
    }

    impl FakeApi {
        fn new(state: BpState) -> FakeApi {
            FakeApi {
                state,
                rows: Vec::new(),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, call: Call) {
            self.calls.lock().unwrap().push(call);
        }
    }

    const PARKED: [BpState; 2] = [BpState::SendUnknown, BpState::HeldUnposted];

    impl BookingPostApi for FakeApi {
        fn held(&self, state: Option<BpState>) -> PostFut<'_, Vec<HeldRow>> {
            self.record(Call::Held(state));
            let rows = self
                .rows
                .iter()
                .filter(|r| state.is_none_or(|s| r.state == s))
                .cloned()
                .collect();
            Box::pin(async move { Ok(rows) })
        }

        fn resend(&self, id: BookingPostId, expected: Version) -> PostFut<'_, ClerkOutcome> {
            self.record(Call::Resend(id, expected));
            let cur = self.state;
            Box::pin(async move {
                if id.get() == 404 {
                    return Err(PostError::NotFound);
                }
                if !PARKED.contains(&cur) {
                    return Err(BookingPostError::State { cur }.into());
                }
                Ok(ClerkOutcome::Resent {
                    id,
                    outbox_id: OutboxId::new(9),
                })
            })
        }

        fn mark_sent(
            &self,
            req: MarkSent,
            at: UtcTime,
            note: Option<String>,
        ) -> PostFut<'_, AckOutcome> {
            let id = req.id;
            self.record(Call::MarkSent(req, at, note));
            Box::pin(async move {
                Ok(AckOutcome::Posted {
                    id,
                    trade_id: TradeId::new(77),
                })
            })
        }

        fn drop_post(
            &self,
            id: BookingPostId,
            expected: Version,
            reason: String,
        ) -> PostFut<'_, ClerkOutcome> {
            self.record(Call::Drop(id, expected, reason));
            let cur = self.state;
            Box::pin(async move {
                if !PARKED.contains(&cur) {
                    return Err(BookingPostError::State { cur }.into());
                }
                Ok(ClerkOutcome::Dropped { id })
            })
        }

        fn alerts(&self) -> PostFut<'_, Alerts> {
            self.record(Call::Alerts);
            Box::pin(async move {
                Ok(Alerts {
                    held: 2,
                    send_unknown: 1,
                    unhanded_60s: 3,
                    oldest_age_s: 125,
                })
            })
        }
    }

    #[derive(Clone)]
    struct St {
        api: Arc<dyn BookingPostApi>,
        clock: Arc<dyn Clock>,
    }

    impl FromRef<St> for Arc<dyn BookingPostApi> {
        fn from_ref(s: &St) -> Self {
            s.api.clone()
        }
    }

    impl FromRef<St> for Arc<dyn Clock> {
        fn from_ref(s: &St) -> Self {
            s.clock.clone()
        }
    }

    fn app(api: Arc<FakeApi>) -> Router {
        let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(UtcTime::from_unix_micros(T)));
        Router::new()
            .nest("/v1", router::<St>())
            .with_state(St { api, clock })
    }

    fn row(id: i64, state: BpState, actions: &[Action]) -> HeldRow {
        HeldRow {
            id: BookingPostId::new(id),
            state,
            age_s: 90,
            auto_attempts: 3,
            manual_resends: 0,
            version: Version::new(3),
            last_reason: Some("local_log".to_owned()),
            actions: actions.to_vec(),
        }
    }

    async fn send(app: Router, req: Request<Body>) -> (StatusCode, Value) {
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    fn get(path: &str) -> Request<Body> {
        Request::get(path)
            .header("X-Source", "ui")
            .body(Body::empty())
            .unwrap()
    }

    fn post(path: &str, actor: &str, body: Value) -> Request<Body> {
        Request::post(path)
            .header("X-Source", "ui")
            .header("X-Actor", actor)
            .header("Idempotency-Key", "k-1")
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    fn assert_problem(status: StatusCode, body: &Value, want: StatusCode, code_num: u64) {
        assert_eq!(status, want, "{body}");
        assert_eq!(body["code_num"], json!(code_num), "{body}");
        assert!(body["code"].is_string(), "{body}");
    }

    #[tokio::test]
    async fn mark_sent_offered_in_held_send_unknown_acked() {
        let mut api = FakeApi::new(BpState::HeldUnposted);
        api.rows = vec![
            row(
                1,
                BpState::HeldUnposted,
                &[Action::Resend, Action::MarkSent, Action::Drop],
            ),
            row(
                2,
                BpState::SendUnknown,
                &[Action::Resend, Action::MarkSent, Action::Drop],
            ),
            row(3, BpState::Acked, &[Action::MarkSent]),
        ];
        let api = Arc::new(api);
        let (status, body) = send(app(api.clone()), get("/v1/booking-posts/held")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let rows = body.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (row, state) in rows.iter().zip(["HELD_UNPOSTED", "SEND_UNKNOWN", "ACKED"]) {
            assert_eq!(row["state"], json!(state));
            assert!(
                row["actions"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("mark_sent")),
                "{row}"
            );
            for key in [
                "id",
                "age_s",
                "auto_attempts",
                "manual_resends",
                "version",
                "last_reason",
            ] {
                assert!(row.get(key).is_some(), "{key} missing in {row}");
            }
        }
        assert_eq!(rows[2]["actions"], json!(["mark_sent"]));
        assert_eq!(api.calls(), [Call::Held(None)]);

        let (status, body) = send(
            app(api.clone()),
            get("/v1/booking-posts/held?state=SEND_UNKNOWN"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body.as_array().unwrap().len(), 1);
        assert_eq!(api.calls()[1], Call::Held(Some(BpState::SendUnknown)));
    }

    #[tokio::test]
    async fn held_state_filter_outside_the_three_is_422_1001() {
        let api = Arc::new(FakeApi::new(BpState::HeldUnposted));
        for state in ["SENDING", "POSTED", "bogus"] {
            let path = format!("/v1/booking-posts/held?state={state}");
            let (status, body) = send(app(api.clone()), get(&path)).await;
            assert_problem(status, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);
        }
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn mark_sent_not_seen_400_2016() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        for body in [
            json!({"expected_version": 3, "seen_in_group": false}),
            json!({"expected_version": 3}),
            json!({"expected_version": 3, "seen_in_group": "true"}),
        ] {
            let req = post("/v1/booking-posts/5/mark-sent", "clerk1", body);
            let (status, body) = send(app(api.clone()), req).await;
            assert_problem(status, &body, StatusCode::BAD_REQUEST, 2016);
            assert_eq!(body["code"], json!("CLERK_SEEN_REQUIRED"));
        }
        assert!(api.calls().is_empty(), "{:?}", api.calls());
    }

    #[tokio::test]
    async fn mark_sent_audits_user_and_time() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        let req = post(
            "/v1/booking-posts/5/mark-sent",
            "clerk1",
            json!({"expected_version": 3, "seen_in_group": true, "note": "seen 10:02", "actor": "someone"}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"state": "POSTED", "trade_id": 77}));
        let want = MarkSent {
            id: BookingPostId::new(5),
            expected_version: Version::new(3),
            user: "clerk1".to_owned(),
            seen_in_group: true,
        };
        assert_eq!(
            api.calls(),
            [Call::MarkSent(
                want,
                UtcTime::from_unix_micros(T),
                Some("seen 10:02".to_owned())
            )]
        );
    }

    #[tokio::test]
    async fn resend_while_sending_409_2014() {
        let api = Arc::new(FakeApi::new(BpState::Sending));
        let req = post(
            "/v1/booking-posts/5/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_problem(status, &body, StatusCode::CONFLICT, 2014);
        assert_eq!(body["code"], json!("BOOKING_POST_STATE"));
        assert_eq!(
            api.calls(),
            [Call::Resend(BookingPostId::new(5), Version::new(3))]
        );

        let parked = Arc::new(FakeApi::new(BpState::HeldUnposted));
        let req = post(
            "/v1/booking-posts/5/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app(parked), req).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"state": "SENDING"}));
    }

    #[tokio::test]
    async fn drop_from_acked_409_2014() {
        let api = Arc::new(FakeApi::new(BpState::Acked));
        let req = post(
            "/v1/booking-posts/5/drop",
            "clerk1",
            json!({"expected_version": 3, "reason": "duplicate"}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_problem(status, &body, StatusCode::CONFLICT, 2014);
        assert_eq!(
            api.calls(),
            [Call::Drop(
                BookingPostId::new(5),
                Version::new(3),
                "duplicate".to_owned()
            )]
        );

        let parked = Arc::new(FakeApi::new(BpState::SendUnknown));
        let req = post(
            "/v1/booking-posts/5/drop",
            "clerk1",
            json!({"expected_version": 3, "reason": "duplicate"}),
        );
        let (status, body) = send(app(parked), req).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"state": "DROPPED"}));
    }

    #[tokio::test]
    async fn drop_needs_a_reason() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        for body in [
            json!({"expected_version": 3}),
            json!({"expected_version": 3, "reason": "  "}),
        ] {
            let req = post("/v1/booking-posts/5/drop", "clerk1", body);
            let (status, body) = send(app(api.clone()), req).await;
            assert_problem(status, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);
        }
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn alerts_shape() {
        let api = Arc::new(FakeApi::new(BpState::HeldUnposted));
        let (status, body) = send(app(api.clone()), get("/v1/booking-posts/alerts")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({"held": 2, "send_unknown": 1, "unhanded_60s": 3, "oldest_age_s": 125})
        );
        assert_eq!(api.calls(), [Call::Alerts]);
    }

    /// Clerk writes are UI only and need a user: `X-Source: wa` or a blank `X-Actor` is 422 / 1001
    /// with no call, so the FR-148 audit never stores an empty `acked_by`.
    #[tokio::test]
    async fn clerk_writes_refuse_non_ui_source_and_blank_actor() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        for path in ["resend", "mark-sent", "drop"] {
            let body =
                json!({"expected_version": 3, "seen_in_group": true, "reason": "x"}).to_string();
            let wa = Request::post(format!("/v1/booking-posts/5/{path}"))
                .header("X-Source", "wa")
                .header("Idempotency-Key", "k-1")
                .body(Body::from(body.clone()))
                .unwrap();
            let (status, res) = send(app(api.clone()), wa).await;
            assert_problem(status, &res, StatusCode::UNPROCESSABLE_ENTITY, 1001);
            assert_eq!(res["fields"][0]["path"], json!("X-Source"), "{res}");
            for actor in ["", "   "] {
                let req = post(
                    &format!("/v1/booking-posts/5/{path}"),
                    actor,
                    serde_json::from_str(&body).unwrap(),
                );
                let (status, res) = send(app(api.clone()), req).await;
                assert_problem(status, &res, StatusCode::UNPROCESSABLE_ENTITY, 1001);
                assert_eq!(res["fields"][0]["path"], json!("X-Actor"), "{res}");
            }
        }
        assert!(api.calls().is_empty(), "{:?}", api.calls());
    }

    #[tokio::test]
    async fn guard_detail_names_no_rule() {
        struct Guarded;
        impl BookingPostApi for Guarded {
            fn held(&self, _: Option<BpState>) -> PostFut<'_, Vec<HeldRow>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn resend(&self, _: BookingPostId, _: Version) -> PostFut<'_, ClerkOutcome> {
                Box::pin(async { Err(BookingPostError::Guard("trg_secret_rule").into()) })
            }
            fn mark_sent(
                &self,
                _: MarkSent,
                _: UtcTime,
                _: Option<String>,
            ) -> PostFut<'_, AckOutcome> {
                Box::pin(async { Err(BookingPostError::Guard("trg_secret_rule").into()) })
            }
            fn drop_post(
                &self,
                _: BookingPostId,
                _: Version,
                _: String,
            ) -> PostFut<'_, ClerkOutcome> {
                Box::pin(async { Err(BookingPostError::Guard("trg_secret_rule").into()) })
            }
            fn alerts(&self) -> PostFut<'_, Alerts> {
                Box::pin(async { Err(BookingPostError::Guard("trg_secret_rule").into()) })
            }
        }
        let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(UtcTime::from_unix_micros(T)));
        let app = Router::new().nest("/v1", router::<St>()).with_state(St {
            api: Arc::new(Guarded),
            clock,
        });
        let req = post(
            "/v1/booking-posts/5/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app, req).await;
        assert_problem(status, &body, StatusCode::CONFLICT, 2014);
        assert!(!body.to_string().contains("trg_secret_rule"), "{body}");
    }

    #[tokio::test]
    async fn writes_need_idempotency_key_and_source() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        for path in ["resend", "mark-sent", "drop"] {
            let body =
                json!({"expected_version": 3, "seen_in_group": true, "reason": "x"}).to_string();
            let no_key = Request::post(format!("/v1/booking-posts/5/{path}"))
                .header("X-Source", "ui")
                .body(Body::from(body.clone()))
                .unwrap();
            let (status, res) = send(app(api.clone()), no_key).await;
            assert_problem(status, &res, StatusCode::UNPROCESSABLE_ENTITY, 1001);
            let no_source = Request::post(format!("/v1/booking-posts/5/{path}"))
                .header("Idempotency-Key", "k-1")
                .body(Body::from(body))
                .unwrap();
            let (status, res) = send(app(api.clone()), no_source).await;
            assert_problem(status, &res, StatusCode::UNPROCESSABLE_ENTITY, 1001);
        }
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn bad_version_and_unknown_id() {
        let api = Arc::new(FakeApi::new(BpState::SendUnknown));
        let req = post(
            "/v1/booking-posts/5/resend",
            "clerk1",
            json!({"expected_version": "3"}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_problem(status, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);
        assert!(api.calls().is_empty());

        let req = post(
            "/v1/booking-posts/404/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_problem(status, &body, StatusCode::NOT_FOUND, 1003);

        let req = post(
            "/v1/booking-posts/abc/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app(api.clone()), req).await;
        assert_problem(status, &body, StatusCode::NOT_FOUND, 1003);
    }

    /// The `Clerk` adapter over the U2.47 in-memory store: the audit holds the `X-Actor` user and
    /// the handler's `Clock` time, and a missing row is 404 / 1003.
    #[tokio::test]
    async fn clerk_adapter_audits_user_and_time_over_u2_47() {
        let clock = FakeClock::new(UtcTime::from_unix_micros(T));
        let store = Arc::new(MemBookingPostStore::new(Arc::new(clock.clone())));
        let req = intent::NewIntent {
            idem_key: "k1".to_owned(),
            dup_key: b"dup-k1".to_vec(),
            chat_jid: BULLION_JID.to_owned(),
            payload: "{}".to_owned(),
            msg_claim_key: "claim-k1".to_owned(),
        };
        let mut tx = store.begin().await.unwrap();
        let out = intent::run(&*store, &mut tx, &clock, req).await.unwrap();
        store.commit(tx).await.unwrap();
        let intent::IntentOutcome::Created { id, outbox_id } = out else {
            panic!("intent not created: {out:?}");
        };
        let until = UtcTime::from_unix_micros(T + 10_000_000);
        assert!(store.edit(|d| d.hand_out(outbox_id, until)));
        clock.advance(Duration::from_secs(11));
        assert_eq!(expire::sweep(&*store).await.unwrap(), vec![id]);
        let version = store.snapshot().booking_posts[0].version.get();

        let st = St {
            api: Arc::new(Clerk::new(store.clone(), Arc::new(clock.clone()))),
            clock: Arc::new(clock.clone()),
        };
        let app = || {
            Router::new()
                .nest("/v1", router::<St>())
                .with_state(st.clone())
        };
        let path = format!("/v1/booking-posts/{}/mark-sent", id.get());
        let body = json!({"expected_version": version, "seen_in_group": true, "actor": "someone"});
        let (status, res) = send(app(), post(&path, "clerk1", body)).await;
        assert_eq!(status, StatusCode::OK, "{res}");
        assert_eq!(res["state"], json!("POSTED"));
        let bp = store.snapshot().booking_posts[0].clone();
        assert_eq!(bp.state, BpState::Posted);
        assert_eq!(bp.acked_by.as_deref(), Some("clerk1"));
        assert_eq!(bp.ack_at, Some(clock.now_utc()));
        assert_eq!(bp.seen_in_group, Some(true));

        let path = format!("/v1/booking-posts/{}/resend", id.get());
        let body = json!({"expected_version": version});
        let (status, res) = send(app(), post(&path, "clerk1", body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{res}");
        assert_eq!(res, json!({"state": "POSTED"}), "NFR-17 no-op");

        let (status, res) = send(app(), post("/v1/booking-posts/999/resend", "clerk1", body)).await;
        assert_problem(status, &res, StatusCode::NOT_FOUND, 1003);
    }

    #[tokio::test]
    async fn f6_conflict_is_200_acked() {
        struct Conflict;
        impl BookingPostApi for Conflict {
            fn held(&self, _: Option<BpState>) -> PostFut<'_, Vec<HeldRow>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn resend(&self, _: BookingPostId, _: Version) -> PostFut<'_, ClerkOutcome> {
                Box::pin(async { Err(BookingPostError::Version.into()) })
            }
            fn mark_sent(
                &self,
                _: MarkSent,
                _: UtcTime,
                _: Option<String>,
            ) -> PostFut<'_, AckOutcome> {
                Box::pin(async {
                    Err(BookingPostError::F6Conflict {
                        ask_id: toolaah_types::AskId::new(4),
                    }
                    .into())
                })
            }
            fn drop_post(
                &self,
                _: BookingPostId,
                _: Version,
                _: String,
            ) -> PostFut<'_, ClerkOutcome> {
                Box::pin(async { Err(BookingPostError::Db(toolaah_ports::ErrorCode::Busy).into()) })
            }
            fn alerts(&self) -> PostFut<'_, Alerts> {
                Box::pin(async { Err(BookingPostError::Db(toolaah_ports::ErrorCode::Busy).into()) })
            }
        }
        let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(UtcTime::from_unix_micros(T)));
        let app = || {
            Router::new().nest("/v1", router::<St>()).with_state(St {
                api: Arc::new(Conflict),
                clock: clock.clone(),
            })
        };
        let req = post(
            "/v1/booking-posts/5/mark-sent",
            "clerk1",
            json!({"expected_version": 3, "seen_in_group": true}),
        );
        let (status, body) = send(app(), req).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"state": "ACKED"}));

        let req = post(
            "/v1/booking-posts/5/resend",
            "clerk1",
            json!({"expected_version": 3}),
        );
        let (status, body) = send(app(), req).await;
        assert_problem(status, &body, StatusCode::CONFLICT, 2001);

        let req = post(
            "/v1/booking-posts/5/drop",
            "clerk1",
            json!({"expected_version": 3, "reason": "dup"}),
        );
        let (status, body) = send(app(), req).await;
        assert_problem(status, &body, StatusCode::SERVICE_UNAVAILABLE, 3004);
        assert!(body["retry_after_ms"].is_number(), "{body}");
    }
}
