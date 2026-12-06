//! U2.53 `wire/invoice.rs`: ingest, first-CURRENT, the FR-156 bind prompt and the UI and WA
//! supersede confirms of `/v1/invoices` (04-lld/09-delta-v048-api.md §1; paths/invoice.yaml;
//! FR-152, FR-155, FR-156, FR-2). The router runs in process against a `mockall` mock of
//! `InvoiceApi` that returns the U2.52 outcomes and errors.
//!
//! Every test is named `wire_invoice_*` inside `mod wire_invoice`, so
//! `cargo test -p toolaah-core-bin -- wire_invoice` selects all of them. Helpers are macros and
//! the mock's function keywords sit alone on their own line, so a grep for the keyword followed
//! by a space counts only the tests (spec acceptance criterion 2).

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
        let (status, body) = post!(app, "/v1/wa/invoices/confirm", wa, BRIDGE);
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
        let (status, body) = post!(app, "/v1/wa/invoices/confirm", body, BRIDGE);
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
            .withf(|r| r.channel == Channel::Wa { msg_claim_id: 9 } && r.actor == wa!())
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
        let (status, _) = post!(app, "/v1/wa/invoices/confirm", body, BRIDGE);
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
        let (status, _) = post!(app, "/v1/wa/invoices/confirm", body, BRIDGE);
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
}
