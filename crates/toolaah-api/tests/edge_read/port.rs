//! Each route passes its inputs to the matching port method once and renders the port's result.

use axum::http::StatusCode;
use mockall::predicate::eq;
use serde_json::json;
use toolaah_ports::{MockDb, MockRead, MockSettings, Setting, Source};
use toolaah_types::Version;

use crate::fakes::{BRIDGE_BEARER, app, get, page, patch, patch_with, send};

#[tokio::test]
async fn edge_read_implements_port_against_mock() {
    let mut read = MockRead::new();
    read.expect_dashboard()
        .withf(|p| p.cursor.as_deref() == Some("c1") && p.limit == 20)
        .times(1)
        .returning(|_| {
            Ok(page(
                &["{\"party\":\"A\"}", "{\"party\":\"B\"}"],
                Some("c2"),
            ))
        });
    read.expect_status()
        .withf(|p| p.cursor.is_none() && p.limit == 50)
        .times(1)
        .returning(|_| Ok(page(&["{\"trade\":7}"], None)));
    read.expect_pending()
        .withf(|p| p.cursor.is_none() && p.limit == 200)
        .times(1)
        .returning(|_| Ok(page(&[], None)));
    read.expect_events()
        .withf(|t, id, p| {
            t.as_deref() == Some("trade")
                && *id == Some(42)
                && p.cursor.as_deref() == Some("e9")
                && p.limit == 1
        })
        .times(1)
        .returning(|_, _, _| Ok(page(&["{\"seq\":1}"], Some("e10"))));

    let mut settings = MockSettings::new();
    settings
        .expect_get()
        .with(eq("ai.chain.wa_intent"))
        .times(1)
        .returning(|k| {
            Ok(Setting::new(
                k,
                Version::new(4),
                "[{\"provider\":\"local\",\"cap_ms\":null}]",
            ))
        });
    settings
        .expect_set()
        .withf(|ctx, key, expected, value| {
            ctx.source == Source::Wa
                && ctx.actor == "+911234"
                && ctx.msg_id.as_deref() == Some("wamid.1")
                && key == "ui.theme"
                && *expected == Version::new(3)
                && serde_json::from_str::<serde_json::Value>(value).ok()
                    == Some(json!({"mode": "dark"}))
        })
        .times(1)
        .returning(|_, k, _, v| Ok(Setting::new(k, Version::new(4), v)));
    settings
        .expect_set()
        .withf(|ctx, key, _, _| {
            ctx.source == Source::Ui
                && ctx.actor == "ui"
                && ctx.msg_id.is_none()
                && key == "ui.lang"
        })
        .times(1)
        .returning(|_, k, _, v| Ok(Setting::new(k, Version::new(9), v)));
    let (app, _clock) = app(read, settings, MockDb::new());

    let (status, _, body) = send(&app, get("/v1/dashboard?cursor=c1&limit=20")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"items": [{"party": "A"}, {"party": "B"}], "next_cursor": "c2"})
    );

    let (status, _, mut body) = send(&app, get("/v1/status")).await;
    assert_eq!(status, StatusCode::OK);
    // CR-099: `/status` adds the live `rss_bytes` on Linux and leaves it out elsewhere.
    let rss = body.as_object_mut().and_then(|m| m.remove("rss_bytes"));
    if cfg!(target_os = "linux") {
        assert!(rss.and_then(|v| v.as_i64()).is_some_and(|n| n > 0));
    } else {
        assert_eq!(rss, None);
    }
    assert_eq!(body, json!({"items": [{"trade": 7}], "next_cursor": null}));

    let (status, _, body) = send(&app, get("/v1/pending?limit=200")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"items": [], "next_cursor": null}));

    let uri = "/v1/events?object_type=trade&object_id=42&cursor=e9&limit=1";
    let (status, _, body) = send(&app, get(uri)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"items": [{"seq": 1}], "next_cursor": "e10"}));

    let (status, headers, body) = send(&app, get("/v1/settings/ai.chain.wa_intent")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get("etag").and_then(|v| v.to_str().ok()), Some("4"));
    assert_eq!(
        body,
        json!({"key": "ai.chain.wa_intent", "version": 4, "value": [{"provider": "local", "cap_ms": null}]})
    );

    let req = patch_with(
        "/v1/settings/ui.theme",
        &[
            ("if-match", "3"),
            ("idempotency-key", "k-7"),
            ("x-source", "wa"),
            ("authorization", BRIDGE_BEARER),
            ("x-actor", "+911234"),
            ("x-msg-id", "wamid.1"),
        ],
        "{\"value\":{\"mode\":\"dark\"}}",
    );
    let (status, headers, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers.get("etag").and_then(|v| v.to_str().ok()), Some("4"));
    assert_eq!(
        body,
        json!({"key": "ui.theme", "version": 4, "value": {"mode": "dark"}})
    );

    // X-Actor defaults to `ui` and X-Msg-Id is optional.
    let (status, headers, body) =
        send(&app, patch("/v1/settings/ui.lang", "{\"value\":\"en\"}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers.get("etag").and_then(|v| v.to_str().ok()), Some("9"));
    assert_eq!(body, json!({"key": "ui.lang", "version": 9, "value": "en"}));
}
