//! U2.53 `wire/invoice.rs`: ingest, first-CURRENT, the FR-156 bind prompt and the UI and WA
//! supersede confirms of `/v1/invoices` (04-lld/09-delta-v048-api.md §1; paths/invoice.yaml;
//! FR-152, FR-155, FR-156, FR-2). The router runs in process against a `mockall` mock of
//! `InvoiceApi` that returns the U2.52 outcomes and errors.
//!
//! Every test is named `wire_invoice_*` inside `mod wire_invoice`, so
//! `cargo test -p toolaah-core-bin -- wire_invoice` selects all of them. In the mock tests, helpers
//! are macros and the mock's function keywords sit alone on their own line, so a grep for the
//! keyword followed by a space counts only those tests (U2.53 acceptance criterion 2).
//!
//! CR-116: `mod pg` runs the same router over the real `PgInvoiceApi` on a `full_db` schema with
//! the `SeqLedger` and a test `BridgeAuth`; each `wire_invoice_pg_*` test prints `SKIP db` and
//! passes without `TOOLAAH_TEST_DB_URL`. `wire_invoice_unset_slot_is_503_3004` boots the app
//! without a `PgDb`, so the invoice slot stays unset.

mod common;

mod wire_invoice {
    use std::sync::Arc;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use mockall::mock;
    use serde_json::{Value, json};
    use toolaah_api::routes::wa::BridgeAuth;
    use toolaah_core_bin::wire::invoice::{
        Actor, Channel, Confirm, Ingest, InvFut, InvoiceApi, Prompted, router,
    };
    use toolaah_docs::invoice::{Confirmed, FirstCurrent, Ingested, InvoiceError, InvoiceStatus};
    use tower::ServiceExt;

    mock! {
        Api {}
        impl InvoiceApi for Api {
            fn
            ingest(&self, req: Ingest) -> InvFut<Ingested>;
            fn
            first_current(&self, id: i64, expected_version: i32, actor: Actor) -> InvFut<FirstCurrent>;
            fn
            bind_prompt(&self, old_invoice_id: i64, new_invoice_id: i64, actor: Actor) -> InvFut<Prompted>;
            fn
            token_pair(&self, token: String) -> InvFut<Option<(i64, i64)>>;
            fn
            confirm(&self, req: Confirm) -> InvFut<Confirmed>;
        }
    }

    mock! {
        Auth {}
        impl BridgeAuth for Auth {
            fn
            verify(&self, token: &str) -> bool;
        }
    }

    /// The bridge bearer the mock `BridgeAuth` accepts.
    const TOKEN: &str = "bridge-token";

    /// `Authorization` and `X-Source` of a bridge (WA) request.
    /// No extra headers.
    const NO_HEADERS: [(&str, &str); 0] = [];

    const BRIDGE: [(&str, &str); 2] =
        [("authorization", "Bearer bridge-token"), ("x-source", "wa")];

    /// The WA claim key: a GOWA message id, as the bridge sends it (ADR-038 Q1).
    const CLAIM: &str = "3EB0A1B2C3D4";

    /// [`BRIDGE`] plus the WA confirm's `Idempotency-Key` ([`CLAIM`]).
    const WA_CONFIRM: [(&str, &str); 3] = [
        ("authorization", "Bearer bridge-token"),
        ("x-source", "wa"),
        ("idempotency-key", CLAIM),
    ];

    /// The router under `/v1` over `$api`, with a bridge auth that accepts only [`TOKEN`].
    macro_rules! app {
        ($api:expr) => {{
            let mut auth = MockAuth::new();
            auth.expect_verify().returning(|t| t == TOKEN);
            Router::new().nest("/v1", router(Arc::new($api), Arc::new(auth)))
        }};
    }

    /// POSTs `$body` with `$headers` to `$path` on `$app`; yields `(status, json body)`.
    macro_rules! post {
        ($app:expr, $path:expr, $body:expr) => {
            post!($app, $path, $body, NO_HEADERS)
        };
        ($app:expr, $path:expr, $body:expr, $headers:expr) => {{
            let mut req = Request::post($path).header("content-type", "application/json");
            for (k, v) in $headers {
                req = req.header(k, v);
            }
            let req = req.body(Body::from($body.to_string())).unwrap();
            let res = $app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let body: Value = if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap()
            };
            (status, body)
        }};
    }

    /// A ready future of `$v`.
    macro_rules! ready {
        ($v:expr) => {
            Box::pin(async move { $v })
        };
    }

    /// A mock that refuses every write: each `$m` is expected zero times.
    macro_rules! no_calls {
        ($api:ident: $($m:ident),*) => {
            $( $api.$m().times(0); )*
        };
    }

    macro_rules! ui_actor {
        () => {
            json!({"user": "Ravi", "device_id": "desk-2"})
        };
    }

    macro_rules! wa_actor {
        () => {
            json!({"wa_jid": "919812345678@s.whatsapp.net"})
        };
    }

    macro_rules! ui {
        () => {
            Actor::Ui {
                user: "Ravi".to_owned(),
                device_id: "desk-2".to_owned(),
            }
        };
    }

    macro_rules! wa {
        () => {
            Actor::Wa {
                wa_jid: "919812345678@s.whatsapp.net".to_owned(),
            }
        };
    }

    /// A UI confirm body for old 82 / new 83 with `$token`.
    macro_rules! confirm_body {
        ($token:expr, $actor:expr) => {
            json!({
                "old_invoice_id": 82,
                "new_invoice_id": 83,
                "bind_token": $token,
                "expected_versions": {"old": 2, "new": 1},
                "actor": $actor,
            })
        };
    }

    macro_rules! confirmed {
        () => {
            Confirmed {
                old: InvoiceStatus::Superseded,
                new: InvoiceStatus::Current,
                adjust_id: Some(501),
            }
        };
    }

    #[tokio::test]
    async fn wire_invoice_bind_prompt_returns_token_and_prompt_without_binding() {
        let mut api = MockApi::new();
        let mut first = true;
        api.expect_bind_prompt()
            .withf(|old, new, actor| *old == 82 && *new == 83 && *actor == ui!())
            .times(2)
            .returning(move |_, _, _| {
                let created = std::mem::replace(&mut first, false);
                ready!(Ok(Prompted {
                    token: "tok-82-83".to_owned(),
                    prompt: "Inv 1043 replaces 1042?".to_owned(),
                    created,
                }))
            });
        api.expect_confirm().times(0);
        api.expect_token_pair().times(0);
        let app = app!(api);
        let body = json!({"old_invoice_id": 82, "actor": ui_actor!()});

        let (status, first) = post!(app, "/v1/invoices/83/bind-prompt", body);
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(first["token"], "tok-82-83");
        assert_eq!(first["prompt"], "Inv 1043 replaces 1042?");

        let (status, again) = post!(app, "/v1/invoices/83/bind-prompt", body);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again, first);
    }

    #[tokio::test]
    async fn wire_invoice_ingest_and_first_current_never_confirm() {
        let mut api = MockApi::new();
        api.expect_ingest()
            .withf(|r| {
                r.issuer_id == 4
                    && r.invoice_no == "1043"
                    && r.fy.is_none()
                    && r.booking_id == Some(10)
                    && r.payload == r#"{"net_paise":100}"#
                    && r.actor == wa!()
            })
            .times(1)
            .returning(|_| {
                ready!(Ok(Ingested {
                    id: 83,
                    status: InvoiceStatus::Received,
                }))
            });
        api.expect_first_current()
            .withf(|id, v, actor| *id == 83 && *v == 1 && *actor == ui!())
            .times(1)
            .returning(|id, _, _| {
                ready!(Ok(FirstCurrent {
                    id,
                    status: InvoiceStatus::Current,
                    chain_root_id: id,
                }))
            });
        no_calls!(api: expect_confirm, expect_token_pair, expect_bind_prompt);
        let app = app!(api);

        let ingest = json!({
            "issuer_id": 4,
            "invoice_no": "1043",
            "booking_id": 10,
            "payload": {"net_paise": 100},
            "actor": wa_actor!(),
        });
        let (status, body) = post!(app, "/v1/invoices", ingest, BRIDGE);
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body, json!({"id": 83, "status": "RECEIVED"}));

        let current = json!({"expected_version": 1, "actor": ui_actor!()});
        let (status, body) = post!(app, "/v1/invoices/83/current", current);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({"id": 83, "status": "CURRENT", "chain_root_id": 83})
        );
    }

    #[tokio::test]
    async fn wire_invoice_amount_overflow_and_line_target_are_500_internal_without_leak() {
        let mut overflow = MockApi::new();
        overflow
            .expect_ingest()
            .times(1)
            .returning(|_| ready!(Err(InvoiceError::AmountOverflow)));
        overflow
            .expect_first_current()
            .times(1)
            .returning(|_, _, _| ready!(Err(InvoiceError::AmountOverflow)));
        no_calls!(overflow: expect_confirm, expect_token_pair, expect_bind_prompt);
        let mut line = MockApi::new();
        line.expect_ingest()
            .times(1)
            .returning(|_| ready!(Err(InvoiceError::LineTarget)));
        line.expect_first_current()
            .times(1)
            .returning(|_, _, _| ready!(Err(InvoiceError::LineTarget)));
        no_calls!(line: expect_confirm, expect_token_pair, expect_bind_prompt);
        let leaks = [
            "overflow",
            "non-positive",
            "AmountOverflow",
            "LineTarget",
            "trade_id",
            "net_id",
            "amount kind",
        ];

        for (variant, api) in [("AmountOverflow", overflow), ("LineTarget", line)] {
            let app = app!(api);
            let ingest = json!({
                "issuer_id": 4,
                "invoice_no": "1043",
                "payload": {"net_paise": 100},
                "actor": wa_actor!(),
            });
            let current = json!({"expected_version": 1, "actor": ui_actor!()});
            for (path, req, headers) in [
                ("/v1/invoices", ingest, &BRIDGE[..]),
                ("/v1/invoices/83/current", current, &[][..]),
            ] {
                let (status, body) = post!(app, path, req, headers.iter().copied());
                assert_eq!(
                    status,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "{variant} on {path}"
                );
                assert_eq!(body["code"], "INTERNAL", "{variant} on {path}");
                assert_eq!(body["code_num"], 9001, "{variant} on {path}");
                assert_eq!(body["status"], 500, "{variant} on {path}");
                assert!(body["detail"].is_string(), "{variant} on {path}");
                let text = body.to_string();
                for leak in leaks {
                    assert!(
                        !text.contains(leak),
                        "{variant} on {path} leaks {leak:?}: {text}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn wire_invoice_stale_token_is_2023_with_no_write() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .withf(|t| t == "tok-old")
            .times(1)
            .returning(|_| ready!(Ok(None)));
        api.expect_confirm().times(0);
        let app = app!(api);

        let (status, body) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-old", ui_actor!())
        );
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2023);
        assert_eq!(body["code"], "BIND_TOKEN_STALE");
    }

    #[tokio::test]
    async fn wire_invoice_token_for_another_pair_is_2023_with_no_write() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .times(2)
            .returning(|_| ready!(Ok(Some((81, 83)))));
        api.expect_confirm().times(0);
        let app = app!(api);

        let (status, body) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-81-83", ui_actor!())
        );
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2023);

        let mut wa = confirm_body!("tok-81-83", wa_actor!());
        wa["msg_claim_id"] = json!(9);
        let (status, body) = post!(app, "/v1/wa/invoices/confirm", wa, WA_CONFIRM);
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2023);
    }

    #[tokio::test]
    async fn wire_invoice_confirm_without_token_is_rejected_before_any_call() {
        let mut api = MockApi::new();
        no_calls!(api: expect_token_pair, expect_confirm);
        let app = app!(api);

        let mut body = confirm_body!("x", ui_actor!());
        body.as_object_mut().unwrap().remove("bind_token");
        let (status, _) = post!(app, "/v1/invoices/confirm", body);
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let (status, _) = post!(app, "/v1/invoices/confirm", confirm_body!("", ui_actor!()));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn wire_invoice_cas_miss_and_unique_violation_are_2019() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .returning(|_| ready!(Ok(Some((82, 83)))));
        api.expect_confirm()
            .times(1)
            .returning(|_| ready!(Err(InvoiceError::State("supersede CAS hit 0 rows"))));
        api.expect_first_current().times(1).returning(|_, _, _| {
            ready!(Err(InvoiceError::State(
                "another CURRENT invoice holds the live key"
            )))
        });
        let app = app!(api);

        let (status, body) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-82-83", ui_actor!())
        );
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2019);
        assert_eq!(body["code"], "INVOICE_STATE");

        let current = json!({"expected_version": 1, "actor": ui_actor!()});
        let (status, body) = post!(app, "/v1/invoices/83/current", current);
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2019);
    }

    #[tokio::test]
    async fn wire_invoice_wa_confirm_without_claim_is_2025() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .returning(|_| ready!(Ok(Some((82, 83)))));
        api.expect_confirm()
            .times(1)
            .returning(|_| ready!(Err(InvoiceError::MsgClaimRequired)));
        let app = app!(api);

        let mut body = confirm_body!("tok-82-83", wa_actor!());
        body["msg_claim_id"] = json!(9);
        let (status, body) = post!(app, "/v1/wa/invoices/confirm", body, WA_CONFIRM);
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2025);
        assert_eq!(body["code"], "MSG_CLAIM_REQUIRED");
    }

    #[tokio::test]
    async fn wire_invoice_replay_of_the_same_pair_returns_the_first_body() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .times(2)
            .returning(|_| ready!(Ok(Some((82, 83)))));
        api.expect_confirm()
            .times(2)
            .returning(|_| ready!(Ok(confirmed!())));
        let app = app!(api);

        let (status, first) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-82-83", ui_actor!())
        );
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            first,
            json!({"old": "SUPERSEDED", "new": "CURRENT", "adjust_id": 501})
        );
        let (status, again) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-82-83", ui_actor!())
        );
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again, first);
    }

    #[tokio::test]
    async fn wire_invoice_ui_and_wa_actors_reach_the_port_unchanged() {
        let mut api = MockApi::new();
        api.expect_token_pair()
            .returning(|_| ready!(Ok(Some((82, 83)))));
        api.expect_confirm()
            .withf(|r| {
                r.channel == Channel::Ui
                    && r.old_invoice_id == 82
                    && r.new_invoice_id == 83
                    && r.bind_token == "tok-82-83"
                    && r.expected_old == 2
                    && r.expected_new == 1
                    && r.actor == ui!()
            })
            .times(1)
            .returning(|_| ready!(Ok(confirmed!())));
        api.expect_confirm()
            .withf(|r| {
                r.channel
                    == Channel::Wa {
                        msg_claim_key: CLAIM.to_owned(),
                    }
                    && r.actor == wa!()
            })
            .times(1)
            .returning(|_| ready!(Ok(confirmed!())));
        let app = app!(api);

        let (status, _) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-82-83", ui_actor!())
        );
        assert_eq!(status, StatusCode::OK);
        let mut body = confirm_body!("tok-82-83", wa_actor!());
        body["msg_claim_id"] = json!(9);
        let (status, _) = post!(app, "/v1/wa/invoices/confirm", body, WA_CONFIRM);
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn wire_invoice_bad_actors_get_4xx_and_no_port_call() {
        let mut api = MockApi::new();
        no_calls!(api: expect_ingest, expect_first_current, expect_bind_prompt, expect_token_pair, expect_confirm);
        let app = app!(api);

        let bad = [
            ("missing", Value::Null),
            ("bare string", json!("Ravi")),
            ("no device_id", json!({"user": "Ravi"})),
            ("empty user", json!({"user": "", "device_id": "desk-2"})),
            ("blank user", json!({"user": "  ", "device_id": "desk-2"})),
            ("empty device_id", json!({"user": "Ravi", "device_id": ""})),
            (
                "mixed",
                json!({"user": "Ravi", "device_id": "desk-2", "wa_jid": "1@s.whatsapp.net"}),
            ),
            ("not a jid", json!({"wa_jid": "Ravi"})),
            (
                "extra key",
                json!({"user": "Ravi", "device_id": "desk-2", "role": "admin"}),
            ),
        ];
        for (why, actor) in bad {
            let mut ui = confirm_body!("tok-82-83", actor.clone());
            let mut wa = ui.clone();
            wa["msg_claim_id"] = json!(9);
            let mut prompt = json!({"old_invoice_id": 82, "actor": actor.clone()});
            let mut current = json!({"expected_version": 1, "actor": actor.clone()});
            let mut ingest =
                json!({"issuer_id": 4, "invoice_no": "1043", "payload": {}, "actor": actor});
            for b in [&mut ui, &mut wa, &mut prompt, &mut current, &mut ingest] {
                if b["actor"].is_null() {
                    b.as_object_mut().unwrap().remove("actor");
                }
            }
            for (path, body) in [
                ("/v1/invoices/confirm", ui),
                ("/v1/wa/invoices/confirm", wa),
                ("/v1/invoices/83/bind-prompt", prompt),
                ("/v1/invoices/83/current", current),
                ("/v1/invoices", ingest),
            ] {
                let (status, _) = post!(app, path, body);
                assert!(status.is_client_error(), "{why} on {path}: {status}");
            }
        }

        let (status, _) = post!(
            app,
            "/v1/invoices/confirm",
            confirm_body!("tok-82-83", wa_actor!())
        );
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "WA actor on the UI confirm"
        );
        let mut body = confirm_body!("tok-82-83", ui_actor!());
        body["msg_claim_id"] = json!(9);
        let (status, _) = post!(app, "/v1/wa/invoices/confirm", body, WA_CONFIRM);
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "UI actor on the WA confirm"
        );
    }

    #[tokio::test]
    async fn wire_invoice_wa_identity_needs_the_bridge_bearer() {
        let mut api = MockApi::new();
        no_calls!(api: expect_ingest, expect_first_current, expect_bind_prompt, expect_token_pair, expect_confirm);
        let app = app!(api);
        let mut wa = confirm_body!("tok-82-83", wa_actor!());
        wa["msg_claim_id"] = json!(9);
        let wrong = [("authorization", "Bearer nope"), ("x-source", "wa")];
        let wa_source = [("x-source", "wa")];

        let unauthorized = [
            (
                "WA confirm, no bearer",
                "/v1/wa/invoices/confirm",
                wa.clone(),
                &[][..],
            ),
            (
                "WA confirm, X-Source wa, no bearer",
                "/v1/wa/invoices/confirm",
                wa.clone(),
                &wa_source[..],
            ),
            (
                "WA confirm, wrong bearer",
                "/v1/wa/invoices/confirm",
                wa.clone(),
                &wrong[..],
            ),
            (
                "UI confirm, wrong bearer",
                "/v1/invoices/confirm",
                confirm_body!("tok-82-83", ui_actor!()),
                &wrong[..],
            ),
            (
                "ingest, WA actor, no bearer",
                "/v1/invoices",
                json!({"issuer_id": 4, "invoice_no": "1043", "payload": {}, "actor": wa_actor!()}),
                &[][..],
            ),
            (
                "first-CURRENT, WA actor, no bearer",
                "/v1/invoices/83/current",
                json!({"expected_version": 1, "actor": wa_actor!()}),
                &[][..],
            ),
            (
                "bind-prompt, WA actor, no bearer",
                "/v1/invoices/83/bind-prompt",
                json!({"old_invoice_id": 82, "actor": wa_actor!()}),
                &[][..],
            ),
        ];
        for (why, path, body, headers) in unauthorized {
            let (status, body) = post!(app, path, body, headers.iter().copied());
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}");
            assert_eq!(body["code_num"], 1005, "{why}");
        }

        let ui_as_wa = json!({"expected_version": 1, "actor": ui_actor!()});
        let (status, _) = post!(app, "/v1/invoices/83/current", ui_as_wa, BRIDGE);
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "X-Source wa with a UI actor"
        );
    }

    #[tokio::test]
    async fn wire_invoice_unset_slot_is_503_3004() {
        let clock = crate::common::clock();
        let st = crate::common::startup(
            clock,
            crate::common::FakeConnector::ok(crate::common::FakeMon::healthy()),
            |_, _| {},
        );
        let app = crate::common::spawn_app(st).await;
        assert!(app.state.invoice.is_none());
        for path in [
            "/v1/invoices",
            "/v1/invoices/confirm",
            "/v1/invoices/83/current",
            "/v1/invoices/83/bind-prompt",
            "/v1/wa/invoices/confirm",
        ] {
            let (status, body) = crate::common::get(app.addr, path).await;
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(status, 503, "{path}");
            assert_eq!(body["code_num"], 3004, "{path}");
        }
        app.stop();
        assert_eq!(app.done.await.unwrap(), 0);
    }

    /// One HTTP/1.1 UI POST of `body` to `path` on the booted app; status and JSON body.
    async fn send(addr: std::net::SocketAddr, path: &str, body: &Value) -> (u16, Value) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let body = body.to_string();
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text.split(' ').nth(1).map_or(0, |c| c.parse().unwrap_or(0));
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// The booted app's mount: the `{id}` routes reach the port with the path id, though the
    /// outer `route_service` path captures `{id}` too.
    #[tokio::test]
    async fn wire_invoice_mounted_id_routes_reach_the_port() {
        let mut api = MockApi::new();
        api.expect_first_current()
            .withf(|id, v, actor| *id == 83 && *v == 1 && *actor == ui!())
            .times(1)
            .returning(|id, _, _| {
                ready!(Ok(FirstCurrent {
                    id,
                    status: InvoiceStatus::Current,
                    chain_root_id: id,
                }))
            });
        api.expect_bind_prompt()
            .withf(|old, new, actor| *old == 82 && *new == 83 && *actor == ui!())
            .times(1)
            .returning(|_, _, _| {
                ready!(Ok(Prompted {
                    token: "tok-82-83".to_owned(),
                    prompt: "Inv 1043 replaces 1042?".to_owned(),
                    created: true,
                }))
            });
        no_calls!(api: expect_confirm, expect_token_pair, expect_ingest);
        let api: Arc<dyn InvoiceApi> = Arc::new(api);
        let st = crate::common::startup(
            crate::common::clock(),
            crate::common::FakeConnector::ok(crate::common::FakeMon::healthy()),
            move |b, _| {
                b.set_invoice(api);
            },
        );
        let app = crate::common::spawn_app(st).await;
        let body = json!({"expected_version": 1, "actor": ui_actor!()});
        let (status, res) = send(app.addr, "/v1/invoices/83/current", &body).await;
        assert_eq!(status, 200, "{res}");
        assert_eq!(res["chain_root_id"], 83);
        let body = json!({"old_invoice_id": 82, "actor": ui_actor!()});
        let (status, res) = send(app.addr, "/v1/invoices/83/bind-prompt", &body).await;
        assert_eq!(status, 201, "{res}");
        assert_eq!(res["token"], "tok-82-83");
        app.stop();
        assert_eq!(app.done.await.unwrap(), 0);
    }

    /// CR-116 PostgreSQL HTTP tests: the real router over `PgInvoiceApi` on a `full_db` schema.
    mod pg {
        use sqlx::PgConnection;
        use toolaah_core_bin::wire::invoice::PgInvoiceApi;
        use toolaah_db::db::{DbConfig, PgDb};
        use toolaah_ports::Ledger;

        use super::*;
        use crate::common::{SeqLedger, TestDb, clock, full_db, scoped_url};

        /// One refusal case: label, request headers, status, `code_num`, field or code text.
        type Refusal<'a> = (&'a str, Vec<(&'a str, &'a str)>, StatusCode, u16, &'a str);

        /// The bridge bearer check: only [`TOKEN`].
        struct TestAuth;

        impl BridgeAuth for TestAuth {
            fn verify(&self, token: &str) -> bool {
                token == TOKEN
            }
        }

        /// `PgInvoiceApi`, except that `token_pair` names `pair` for any token, so only the
        /// confirm's own check inside the pair lock can refuse the token.
        struct PairPasses {
            inner: PgInvoiceApi,
            pair: (i64, i64),
        }

        impl InvoiceApi for PairPasses {
            fn ingest(&self, req: Ingest) -> InvFut<Ingested> {
                self.inner.ingest(req)
            }

            fn first_current(&self, id: i64, v: i32, actor: Actor) -> InvFut<FirstCurrent> {
                self.inner.first_current(id, v, actor)
            }

            fn bind_prompt(&self, old: i64, new: i64, actor: Actor) -> InvFut<Prompted> {
                self.inner.bind_prompt(old, new, actor)
            }

            fn token_pair(&self, _token: String) -> InvFut<Option<(i64, i64)>> {
                let pair = self.pair;
                Box::pin(async move { Ok(Some(pair)) })
            }

            fn confirm(&self, req: Confirm) -> InvFut<Confirmed> {
                self.inner.confirm(req)
            }
        }

        struct Pg {
            db: TestDb,
            c: PgConnection,
            app: Router,
            api: PgInvoiceApi,
            ledger: Arc<SeqLedger>,
        }

        fn on(api: impl InvoiceApi + 'static) -> Router {
            Router::new().nest("/v1", router(Arc::new(api), Arc::new(TestAuth)))
        }

        /// One `full_db` apply at a time: concurrent applies race on the cluster-wide role grants
        /// ("tuple concurrently updated").
        static APPLY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

        /// A `full_db` schema and the router over `PgInvoiceApi` on it; `None` (`SKIP db`)
        /// without a test database.
        async fn setup(name: &str) -> Option<Pg> {
            let db = {
                let _apply = APPLY.lock().await;
                full_db(name).await?
            };
            let c = db.connect().await;
            let clock = clock();
            let pg = PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap();
            let ledger = Arc::new(SeqLedger::default());
            let api = PgInvoiceApi::new(Arc::new(pg), clock, ledger.clone());
            Some(Pg {
                db,
                c,
                app: on(api.clone()),
                api,
                ledger,
            })
        }

        async fn done(p: Pg) {
            drop(p.c);
            p.db.drop_schema().await;
        }

        /// Every row the "0 writes" rule covers: invoice id, status and version; the
        /// `invoice_adjust`, `outbox` and `invoice_bind_prompt` counts; each note's status, version
        /// and pointer. Plus the ledger double's append count.
        async fn snapshot(p: &mut Pg) -> (String, i64) {
            let rows: String = sqlx::query_scalar(
                "SELECT concat_ws(' | ', \
                 (SELECT string_agg(id || ':' || status || ':' || version, ',' ORDER BY id) FROM invoice), \
                 (SELECT count(*) FROM invoice_adjust), (SELECT count(*) FROM outbox), \
                 (SELECT count(*) FROM invoice_bind_prompt), \
                 (SELECT string_agg(id || ':' || status || ':' || version || ':' || \
                  coalesce(adjusted_in_invoice_id::text, '-'), ',' ORDER BY id) FROM note))",
            )
            .fetch_one(&mut p.c)
            .await
            .unwrap();
            (rows, p.ledger.verify_chain().await.unwrap().get())
        }

        async fn status(p: &mut Pg, id: i64) -> (String, i32) {
            sqlx::query_as("SELECT status, version FROM invoice WHERE id = $1")
                .bind(id)
                .fetch_one(&mut p.c)
                .await
                .unwrap()
        }

        /// `POST /v1/invoices` for party 7, booking 9 with one bar; asserts 201 RECEIVED.
        async fn ingest(app: &Router, no: &str, net: i64) -> i64 {
            let body = json!({
                "issuer_id": 1,
                "invoice_no": no,
                "fy": "2026-27",
                "party_id": 7,
                "booking_id": 9,
                "payload": {"net_paise": net, "bars": [{"bar_no": format!("{no}-bar"), "weight": 10_000}]},
                "actor": ui_actor!(),
            });
            let (status, body) = post!(app, "/v1/invoices", body);
            assert_eq!(status, StatusCode::CREATED, "{body}");
            assert_eq!(body["status"], "RECEIVED");
            body["id"].as_i64().unwrap()
        }

        async fn first_current(app: &Router, id: i64) -> (StatusCode, Value) {
            let body = json!({"expected_version": 1, "actor": ui_actor!()});
            post!(app, &format!("/v1/invoices/{id}/current"), body)
        }

        async fn prompt(app: &Router, old: i64, new: i64) -> (StatusCode, Value) {
            let body = json!({"old_invoice_id": old, "actor": ui_actor!()});
            post!(app, &format!("/v1/invoices/{new}/bind-prompt"), body)
        }

        /// A (net 1000) CURRENT at version 2, B (net 1250) RECEIVED, and B's prompt token for A.
        struct Chain {
            a: i64,
            b: i64,
            token: String,
        }

        async fn chain(app: &Router) -> Chain {
            let a = ingest(app, "A-1", 1000).await;
            let (status, body) = first_current(app, a).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let b = ingest(app, "A-2", 1250).await;
            let (status, body) = prompt(app, a, b).await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
            Chain {
                a,
                b,
                token: body["token"].as_str().unwrap().to_owned(),
            }
        }

        fn confirm_of(ch: &Chain, token: &str, actor: Value) -> Value {
            json!({
                "old_invoice_id": ch.a,
                "new_invoice_id": ch.b,
                "bind_token": token,
                "expected_versions": {"old": 2, "new": 1},
                "actor": actor,
            })
        }

        fn wa_confirm_of(ch: &Chain) -> Value {
            let mut body = confirm_of(ch, &ch.token, wa_actor!());
            body["msg_claim_id"] = json!(9);
            body
        }

        /// An ISSUED DN of a fresh issuer whose stored invoice ref is `invoice` (NULL: none).
        async fn dn(p: &mut Pg, invoice: Option<i64>) -> i64 {
            let issuer: i64 = sqlx::query_scalar(
                "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ('LKS', 'G1', '2026-27') \
                 RETURNING id",
            )
            .fetch_one(&mut p.c)
            .await
            .unwrap();
            sqlx::query_scalar(
                "INSERT INTO note (issuer_id, fy, kind, status, amount_rupee, invoice_id) \
                 VALUES ($1, '2026-27', 'DN', 'ISSUED', 500, $2) RETURNING id",
            )
            .bind(issuer)
            .bind(invoice)
            .fetch_one(&mut p.c)
            .await
            .unwrap()
        }

        async fn note(p: &mut Pg, id: i64) -> (String, i32, Option<i64>) {
            sqlx::query_as("SELECT status, version, adjusted_in_invoice_id FROM note WHERE id = $1")
                .bind(id)
                .fetch_one(&mut p.c)
                .await
                .unwrap()
        }

        /// A live claim keyed `key` (the route only locks it).
        async fn claim(p: &mut Pg, key: &str) {
            sqlx::query(
                "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
                 VALUES ($1, 'IN_PROGRESS', 1, 1, clock_timestamp() + interval '1 hour')",
            )
            .bind(key)
            .execute(&mut p.c)
            .await
            .unwrap();
        }

        /// `(id, delta_paise)` of every `invoice_adjust` row of the pair.
        async fn adjusts(p: &mut Pg, ch: &Chain) -> Vec<(i64, i64)> {
            sqlx::query_as(
                "SELECT id, delta_paise FROM invoice_adjust \
                 WHERE old_invoice_id = $1 AND new_invoice_id = $2",
            )
            .bind(ch.a)
            .bind(ch.b)
            .fetch_all(&mut p.c)
            .await
            .unwrap()
        }

        async fn outbox_kind(p: &mut Pg, kind: &str) -> i64 {
            sqlx::query_scalar("SELECT count(*) FROM outbox WHERE payload->>'kind' = $1")
                .bind(kind)
                .fetch_one(&mut p.c)
                .await
                .unwrap()
        }

        /// The confirmed A -> B pair: A SUPERSEDED, B CURRENT, one `invoice_adjust` row with
        /// `delta_paise = 1250 - 1000` and the id the body names.
        async fn assert_superseded(p: &mut Pg, ch: &Chain, body: &Value) {
            assert_eq!(body["old"], "SUPERSEDED", "{body}");
            assert_eq!(body["new"], "CURRENT", "{body}");
            assert_eq!(status(p, ch.a).await.0, "SUPERSEDED");
            assert_eq!(status(p, ch.b).await.0, "CURRENT");
            let rows = adjusts(p, ch).await;
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(rows[0].1, 250);
            assert_eq!(body["adjust_id"], rows[0].0);
        }

        #[tokio::test]
        async fn wire_invoice_pg_ingest_is_201_received_with_bars() {
            let Some(mut p) = setup("inv_ingest").await else {
                return;
            };
            let id = ingest(&p.app, "I-1", 500).await;
            assert_eq!(status(&mut p, id).await, ("RECEIVED".to_owned(), 1));
            let bars: Vec<(String, i64)> =
                sqlx::query_as("SELECT bar_no, weight_e4 FROM invoice_bar WHERE invoice_id = $1")
                    .bind(id)
                    .fetch_all(&mut p.c)
                    .await
                    .unwrap();
            assert_eq!(bars, [("I-1-bar".to_owned(), 10_000)]);
            assert_eq!(snapshot(&mut p).await.1, 1, "one invoice.received event");
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_first_current_is_200() {
            let Some(mut p) = setup("inv_first").await else {
                return;
            };
            let id = ingest(&p.app, "F-1", 500).await;
            let (status_code, body) = first_current(&p.app, id).await;
            assert_eq!(status_code, StatusCode::OK, "{body}");
            assert_eq!(
                body,
                json!({"id": id, "status": "CURRENT", "chain_root_id": id})
            );
            assert_eq!(status(&mut p, id).await, ("CURRENT".to_owned(), 2));
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_first_current_loser_commits_its_notice() {
            let Some(mut p) = setup("inv_loser").await else {
                return;
            };
            let a = ingest(&p.app, "L-1", 500).await;
            assert_eq!(first_current(&p.app, a).await.0, StatusCode::OK);
            let c = ingest(&p.app, "L-2", 600).await;
            let (status_code, body) = first_current(&p.app, c).await;
            assert_eq!(status_code, StatusCode::CONFLICT, "{body}");
            assert_eq!(body["code_num"], 2019);
            assert_eq!(status(&mut p, c).await, ("RECEIVED".to_owned(), 1));
            let notices: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' AND dest_class = 'lks_group' \
                 AND payload = jsonb_build_object('kind', 'invoice_bind_needed', 'invoice_id', $1::bigint)",
            )
            .bind(c)
            .fetch_one(&mut p.c)
            .await
            .unwrap();
            assert_eq!(notices, 1, "the loser's LKS notice is committed");
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_bind_prompt_201_then_200_same_token() {
            let Some(mut p) = setup("inv_prompt").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let before = snapshot(&mut p).await;
            let (status_code, again) = prompt(&p.app, ch.a, ch.b).await;
            assert_eq!(status_code, StatusCode::OK, "{again}");
            assert_eq!(again["token"], ch.token.as_str());
            assert_eq!(again["prompt"], "Inv A-2 replaces A-1?");
            assert_eq!(snapshot(&mut p).await, before, "a repeat writes nothing");
            assert_eq!(status(&mut p, ch.a).await, ("CURRENT".to_owned(), 2));
            assert_eq!(status(&mut p, ch.b).await, ("RECEIVED".to_owned(), 1));
            assert_eq!(outbox_kind(&mut p, "invoice_bind_prompt").await, 1);
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_ui_confirm_adjusts_the_dn_in_the_new_invoice() {
            let Some(mut p) = setup("inv_ui_dn").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let note_id = dn(&mut p, Some(ch.a)).await;
            let (status_code, body) = post!(
                p.app,
                "/v1/invoices/confirm",
                confirm_of(&ch, &ch.token, ui_actor!())
            );
            assert_eq!(status_code, StatusCode::OK, "{body}");
            assert_superseded(&mut p, &ch, &body).await;
            // ADR-038 A1: the pointer is the invoice the DN was adjusted in; T5b passed at COMMIT.
            assert_eq!(
                note(&mut p, note_id).await,
                ("ADJUSTED".to_owned(), 2, Some(ch.b))
            );
            assert_eq!(outbox_kind(&mut p, "invoice_superseded").await, 1);
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_replayed_confirm_returns_the_first_body() {
            let Some(mut p) = setup("inv_replay").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let note_id = dn(&mut p, Some(ch.a)).await;
            let body = confirm_of(&ch, &ch.token, ui_actor!());
            let (status_code, first) = post!(p.app, "/v1/invoices/confirm", body);
            assert_eq!(status_code, StatusCode::OK, "{first}");
            let before = snapshot(&mut p).await;
            let (status_code, again) = post!(p.app, "/v1/invoices/confirm", body);
            assert_eq!(status_code, StatusCode::OK, "{again}");
            assert_eq!(again, first);
            assert_eq!(snapshot(&mut p).await, before, "a replay writes nothing");
            assert_superseded(&mut p, &ch, &again).await;
            assert_eq!(
                note(&mut p, note_id).await,
                ("ADJUSTED".to_owned(), 2, Some(ch.b))
            );
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_confirm_with_no_dn_on_the_old_invoice() {
            let Some(mut p) = setup("inv_no_dn").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let other = ingest(&p.app, "O-1", 10).await;
            let note_id = dn(&mut p, Some(other)).await;
            let (status_code, body) = post!(
                p.app,
                "/v1/invoices/confirm",
                confirm_of(&ch, &ch.token, ui_actor!())
            );
            assert_eq!(status_code, StatusCode::OK, "{body}");
            assert_superseded(&mut p, &ch, &body).await;
            assert_eq!(note(&mut p, note_id).await, ("ISSUED".to_owned(), 1, None));
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_dn_without_a_stored_ref_is_not_touched() {
            let Some(mut p) = setup("inv_null_ref").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let note_id = dn(&mut p, None).await;
            let (status_code, body) = post!(
                p.app,
                "/v1/invoices/confirm",
                confirm_of(&ch, &ch.token, ui_actor!())
            );
            assert_eq!(status_code, StatusCode::OK, "{body}");
            assert_superseded(&mut p, &ch, &body).await;
            assert_eq!(note(&mut p, note_id).await, ("ISSUED".to_owned(), 1, None));
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_stale_or_other_pair_token_is_2023_with_no_write() {
            let Some(mut p) = setup("inv_stale").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let c = ingest(&p.app, "A-3", 900).await;
            let (status_code, other) = prompt(&p.app, ch.a, c).await;
            assert_eq!(status_code, StatusCode::CREATED, "{other}");
            let other = other["token"].as_str().unwrap().to_owned();
            let before = snapshot(&mut p).await;
            for token in ["no-such-token", other.as_str()] {
                let (status_code, body) = post!(
                    p.app,
                    "/v1/invoices/confirm",
                    confirm_of(&ch, token, ui_actor!())
                );
                assert_eq!(status_code, StatusCode::CONFLICT, "{token}: {body}");
                assert_eq!(body["code_num"], 2023, "{token}");
                assert_eq!(snapshot(&mut p).await, before, "{token}: 0 writes");
            }
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_in_lock_token_recheck_is_2023_with_no_write() {
            let Some(mut p) = setup("inv_in_lock").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let app = on(PairPasses {
                inner: p.api.clone(),
                pair: (ch.a, ch.b),
            });
            let before = snapshot(&mut p).await;
            let (status_code, body) = post!(
                app,
                "/v1/invoices/confirm",
                confirm_of(&ch, "forged-token", ui_actor!())
            );
            assert_eq!(status_code, StatusCode::CONFLICT, "{body}");
            assert_eq!(body["code_num"], 2023);
            assert_eq!(snapshot(&mut p).await, before, "0 writes");
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_wa_confirm_on_the_idempotency_key_claim_is_200() {
            let Some(mut p) = setup("inv_wa").await else {
                return;
            };
            let ch = chain(&p.app).await;
            let note_id = dn(&mut p, Some(ch.a)).await;
            claim(&mut p, CLAIM).await;
            let headers = WA_CONFIRM.into_iter().chain([("x-msg-id", CLAIM)]);
            let (status_code, body) = post!(
                p.app,
                "/v1/wa/invoices/confirm",
                wa_confirm_of(&ch),
                headers
            );
            assert_eq!(status_code, StatusCode::OK, "{body}");
            assert_superseded(&mut p, &ch, &body).await;
            assert_eq!(
                note(&mut p, note_id).await,
                ("ADJUSTED".to_owned(), 2, Some(ch.b))
            );
            let state: String = sqlx::query_scalar("SELECT state FROM msg_claim WHERE key = $1")
                .bind(CLAIM)
                .fetch_one(&mut p.c)
                .await
                .unwrap();
            assert_eq!(state, "IN_PROGRESS", "the route only locks the claim");
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_wa_refusals_have_no_write() {
            let Some(mut p) = setup("inv_wa_refuse").await else {
                return;
            };
            let ch = chain(&p.app).await;
            claim(&mut p, CLAIM).await;
            let before = snapshot(&mut p).await;
            let mismatch = WA_CONFIRM.into_iter().chain([("x-msg-id", "3EB0FFFFFFFF")]);
            let no_claim = [
                ("authorization", "Bearer bridge-token"),
                ("x-source", "wa"),
                ("idempotency-key", "3EB0FFFFFFFF"),
            ];
            let cases: [Refusal; 3] = [
                (
                    "no Idempotency-Key",
                    BRIDGE.to_vec(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    1001,
                    "Idempotency-Key",
                ),
                (
                    "X-Msg-Id mismatch",
                    mismatch.collect(),
                    StatusCode::UNPROCESSABLE_ENTITY,
                    1001,
                    "X-Msg-Id",
                ),
                (
                    "no live claim for the key",
                    no_claim.to_vec(),
                    StatusCode::CONFLICT,
                    2025,
                    "MSG_CLAIM_REQUIRED",
                ),
            ];
            for (why, headers, want, code, names) in cases {
                let (status_code, body) = post!(
                    p.app,
                    "/v1/wa/invoices/confirm",
                    wa_confirm_of(&ch),
                    headers
                );
                assert_eq!(status_code, want, "{why}: {body}");
                assert_eq!(body["code_num"], code, "{why}");
                assert!(body.to_string().contains(names), "{why}: {body}");
                assert_eq!(snapshot(&mut p).await, before, "{why}: 0 writes");
            }
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_claim_keyed_by_decimal_msg_claim_id_is_2025() {
            let Some(mut p) = setup("inv_wa_decimal").await else {
                return;
            };
            let ch = chain(&p.app).await;
            // The body's `msg_claim_id` is 9; a claim keyed "9" is not the WA message's claim.
            claim(&mut p, "9").await;
            let before = snapshot(&mut p).await;
            let (status_code, body) = post!(
                p.app,
                "/v1/wa/invoices/confirm",
                wa_confirm_of(&ch),
                WA_CONFIRM
            );
            assert_eq!(status_code, StatusCode::CONFLICT, "{body}");
            assert_eq!(body["code_num"], 2025);
            assert_eq!(snapshot(&mut p).await, before, "0 writes");
            done(p).await;
        }

        #[tokio::test]
        async fn wire_invoice_pg_bearer_refusals_are_401() {
            let Some(mut p) = setup("inv_bearer").await else {
                return;
            };
            let ch = chain(&p.app).await;
            claim(&mut p, CLAIM).await;
            let before = snapshot(&mut p).await;
            let wrong = [
                ("authorization", "Bearer nope"),
                ("x-source", "wa"),
                ("idempotency-key", CLAIM),
            ];
            let unbridged = [("idempotency-key", CLAIM)];
            for (why, path, body, headers) in [
                (
                    "WA confirm, wrong bearer",
                    "/v1/wa/invoices/confirm",
                    wa_confirm_of(&ch),
                    &wrong[..],
                ),
                (
                    "WA confirm, no bearer",
                    "/v1/wa/invoices/confirm",
                    wa_confirm_of(&ch),
                    &unbridged[..],
                ),
                (
                    "UI confirm, wrong bearer",
                    "/v1/invoices/confirm",
                    confirm_of(&ch, &ch.token, ui_actor!()),
                    &wrong[..1],
                ),
            ] {
                let (status_code, body) = post!(p.app, path, body, headers.iter().copied());
                assert_eq!(status_code, StatusCode::UNAUTHORIZED, "{why}: {body}");
                assert_eq!(body["code_num"], 1005, "{why}");
                assert_eq!(snapshot(&mut p).await, before, "{why}: 0 writes");
            }
            done(p).await;
        }
    }
}
