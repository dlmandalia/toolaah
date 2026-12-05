//! U2.53 `wire/query_escalate.rs`: escalate an open query, list the banners and write a
//! destination JID (04-lld/09-delta-v048-api.md §1; paths/query_escalate.yaml; FR-150, FR-151,
//! FR-2). The router runs in process against a `mockall` mock of `EscalateApi` that returns the
//! U2.51 outcomes. There is no resend route for this kind (R3-3).
//!
//! Every test is named `wire_query_escalate_*` inside `mod wire_query_escalate`, so
//! `cargo test -p toolaah-core-bin -- wire_query_escalate` selects all of them.

mod wire_query_escalate {
    use std::sync::Arc;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use mockall::mock;
    use serde_json::{Value, json};
    use toolaah_core_bin::wire::invoice::Actor;
    use toolaah_core_bin::wire::query_escalate::{
        BannerItem, BannerPage, DestClass, DestJidReply, EscalateApi, EscalateReply, QeFut, router,
    };
    use toolaah_types::AskId;
    use tower::ServiceExt;

    mock! {
        Api {}
        impl EscalateApi for Api {
            fn
            escalate(&self, ask_id: AskId, actor: Actor) -> QeFut<EscalateReply>;
            fn
            banners(&self, cursor: Option<String>) -> QeFut<BannerPage>;
            fn
            put_dest_jid(&self, jid: String, class: DestClass, expected_version: i32, actor: Actor) -> QeFut<DestJidReply>;
        }
    }

    macro_rules! app {
        ($api:expr) => {
            Router::new().nest("/v1", router(Arc::new($api)))
        };
    }

    /// Sends `$method $path` with an optional JSON `$body` to `$app`; yields `(status, json)`.
    macro_rules! send {
        ($app:expr, $method:expr, $path:expr) => {
            send!($app, $method, $path, Value::Null)
        };
        ($app:expr, $method:expr, $path:expr, $body:expr) => {{
            let body: Value = $body;
            let req = Request::builder()
                .method($method)
                .uri($path)
                .header("content-type", "application/json")
                .body(if body.is_null() {
                    Body::empty()
                } else {
                    Body::from(body.to_string())
                })
                .unwrap();
            let res = $app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, json)
        }};
    }

    macro_rules! ready {
        ($v:expr) => {
            Box::pin(async move { $v })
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

    macro_rules! escalated {
        () => {
            EscalateReply::Escalated {
                banner_id: 7,
                outbox_id: 41,
            }
        };
    }

    #[tokio::test]
    async fn wire_query_escalate_escalates_and_replays_the_first_result() {
        let mut api = MockApi::new();
        api.expect_escalate()
            .withf(|id, actor| *id == AskId::new(7) && *actor == ui!())
            .times(2)
            .returning(|_, _| ready!(Ok(escalated!())));
        api.expect_banners().times(0);
        let app = app!(api);
        let body = json!({"actor": {"user": "Ravi", "device_id": "desk-2"}});

        let (status, first) = send!(app, "POST", "/v1/asks/7/escalate", body.clone());
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            first,
            json!({"ask": "ESCALATED", "banner_id": 7, "outbox_id": 41})
        );
        let (status, again) = send!(app, "POST", "/v1/asks/7/escalate", body);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again, first);
    }

    #[tokio::test]
    async fn wire_query_escalate_not_open_is_2021() {
        let mut api = MockApi::new();
        api.expect_escalate()
            .times(1)
            .returning(|_, _| ready!(Ok(EscalateReply::NotOpen)));
        let app = app!(api);

        let body = json!({"actor": {"wa_jid": "919812345678@s.whatsapp.net"}});
        let (status, body) = send!(app, "POST", "/v1/asks/7/escalate", body);
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2021);
        assert_eq!(body["code"], "QUERY_ESCALATE_STATE");
    }

    #[tokio::test]
    async fn wire_query_escalate_banners_are_listed() {
        let mut api = MockApi::new();
        api.expect_banners()
            .withf(|c| c.is_none())
            .times(1)
            .returning(|_| {
                ready!(Ok(BannerPage {
                    items: vec![BannerItem {
                        ask_id: 7,
                        at: "2027-01-15T03:00:00Z".to_owned(),
                        actor: "Ravi@desk-2".to_owned(),
                    }],
                    next_cursor: Some("c2".to_owned()),
                }))
            });
        api.expect_banners()
            .withf(|c| c.as_deref() == Some("c2"))
            .times(1)
            .returning(|_| {
                ready!(Ok(BannerPage {
                    items: Vec::new(),
                    next_cursor: None,
                }))
            });
        api.expect_escalate().times(0);
        let app = app!(api);

        let (status, body) = send!(app, "GET", "/v1/banners");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({
                "items": [{"ask_id": 7, "at": "2027-01-15T03:00:00Z", "actor": "Ravi@desk-2"}],
                "next_cursor": "c2",
            })
        );
        let (status, body) = send!(app, "GET", "/v1/banners?cursor=c2");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({"items": []}));
    }

    #[tokio::test]
    async fn wire_query_escalate_ui_and_wa_actors_reach_the_port_unchanged() {
        let mut api = MockApi::new();
        api.expect_escalate()
            .withf(|id, actor| *id == AskId::new(7) && *actor == ui!())
            .times(1)
            .returning(|_, _| ready!(Ok(escalated!())));
        api.expect_escalate()
            .withf(|id, actor| *id == AskId::new(8) && *actor == wa!())
            .times(1)
            .returning(|_, _| {
                ready!(Ok(EscalateReply::Escalated {
                    banner_id: 8,
                    outbox_id: 42,
                }))
            });
        let app = app!(api);

        let ui = json!({"actor": {"user": "Ravi", "device_id": "desk-2"}});
        let (status, _) = send!(app, "POST", "/v1/asks/7/escalate", ui);
        assert_eq!(status, StatusCode::OK);
        let wa = json!({"actor": {"wa_jid": "919812345678@s.whatsapp.net"}});
        let (status, body) = send!(app, "POST", "/v1/asks/8/escalate", wa);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["banner_id"], 8);
    }

    #[tokio::test]
    async fn wire_query_escalate_bad_actors_get_4xx_and_no_port_call() {
        let mut api = MockApi::new();
        api.expect_escalate().times(0);
        api.expect_put_dest_jid().times(0);
        let app = app!(api);

        let bad = [
            ("missing", json!({})),
            ("bare string", json!({"actor": "Ravi"})),
            ("no device_id", json!({"actor": {"user": "Ravi"}})),
            (
                "empty user",
                json!({"actor": {"user": "", "device_id": "desk-2"}}),
            ),
            (
                "empty device_id",
                json!({"actor": {"user": "Ravi", "device_id": " "}}),
            ),
            ("not a jid", json!({"actor": {"wa_jid": "Ravi"}})),
            (
                "mixed",
                json!({"actor": {"user": "Ravi", "device_id": "d", "wa_jid": "1@g.us"}}),
            ),
        ];
        for (why, body) in bad {
            let (status, _) = send!(app, "POST", "/v1/asks/7/escalate", body.clone());
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{why}");
            let mut put = body;
            put["class"] = json!("dipen_admin");
            put["expected_version"] = json!(0);
            let (status, _) = send!(app, "PUT", "/v1/dest-jid/91981@s.whatsapp.net", put);
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{why} on dest-jid"
            );
        }
    }

    #[tokio::test]
    async fn wire_query_escalate_has_no_resend_route() {
        let mut api = MockApi::new();
        api.expect_escalate().times(0);
        api.expect_banners().times(0);
        api.expect_put_dest_jid().times(0);
        let app = app!(api);
        let body = json!({"actor": {"user": "Ravi", "device_id": "desk-2"}});

        for path in [
            "/v1/asks/7/resend",
            "/v1/banners/7/resend",
            "/v1/asks/7/escalate/resend",
            "/v1/banners/resend",
        ] {
            let (status, _) = send!(app, "POST", path, body.clone());
            assert!(
                status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
                "{path}: {status}"
            );
        }
    }

    #[tokio::test]
    async fn wire_query_escalate_dest_jid_write() {
        let mut api = MockApi::new();
        api.expect_put_dest_jid()
            .withf(|jid, class, v, actor| {
                jid == "120363@g.us" && *class == DestClass::LksGroup && *v == 0 && *actor == ui!()
            })
            .times(1)
            .returning(|_, _, _, _| {
                ready!(Ok(DestJidReply::Saved {
                    allowlist_version: 1
                }))
            });
        api.expect_put_dest_jid()
            .withf(|jid, class, v, _| {
                jid == "919812345678@s.whatsapp.net" && *class == DestClass::DipenAdmin && *v == 3
            })
            .times(1)
            .returning(|_, _, _, _| ready!(Ok(DestJidReply::Pinned)));
        let app = app!(api);
        let actor = json!({"user": "Ravi", "device_id": "desk-2"});

        let body = json!({"class": "lks_group", "expected_version": 0, "actor": actor.clone()});
        let (status, body) = send!(app, "PUT", "/v1/dest-jid/120363@g.us", body);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({"allowlist_version": 1}));

        let body = json!({"class": "dipen_admin", "expected_version": 3, "actor": actor.clone()});
        let (status, body) = send!(app, "PUT", "/v1/dest-jid/919812345678@s.whatsapp.net", body);
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code_num"], 2022);
        assert_eq!(body["code"], "DEST_JID_PINNED");

        let body = json!({"class": "supplier", "expected_version": 0, "actor": actor});
        let (status, _) = send!(app, "PUT", "/v1/dest-jid/120363@g.us", body);
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}
