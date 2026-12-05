//! U2.28 `wire/notes.rs`: `POST /v1/trades/{id}/qty-cut`, `GET /v1/settlements[/{id}]`,
//! `GET /v1/notes[/{id}]`, `PATCH /v1/notes/{id}` and `POST /v1/notes/{id}/cancel` over the M38
//! `NoteService` / `SettleService` slots of `AppState` (04-lld/05-delta-v027-notes.md §2;
//! paths/notes.yaml; FR-126, FR-127).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_core_bin::state::{AppState, Mode, StateBuilder};
use toolaah_core_bin::wire::notes::router;
use toolaah_ports::{
    AskRef, Error, ErrorCode, IstDate, MockDb, MockNoteService, MockSettleService, Note,
    NoteDirection, NoteFilter, NoteId, NoteKind, NoteStatus, QtyCut, Settlement, SettlementId,
    Source, UtcTime,
};
use toolaah_types::{AskId, IssuerId, Money, PartyId, Qty, TradeId, Version};
use tower::ServiceExt;

const ACTOR: &str = "919800000001";
const TOKEN: &str = "bridge-token";

struct Auth;

impl BridgeAuth for Auth {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// The router over a test-mode state with only the two M38 slots set.
fn app(notes: MockNoteService, settle: MockSettleService) -> Router {
    let mut b = StateBuilder::new(
        common::clock(),
        Arc::new(MockDb::new()),
        Arc::new(common::FakeMon::healthy()),
    );
    b.set_note_service(Arc::new(notes));
    b.set_settle_service(Arc::new(settle));
    b.mark_mock("NoteService");
    b.mark_mock("SettleService");
    let state: AppState = match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    };
    router(Arc::new(Auth)).with_state(state)
}

/// Sends one request; `write` adds `X-Source: ui`, `X-Actor` and `Idempotency-Key`.
async fn send(
    app: Router,
    method: &str,
    uri: &str,
    write: bool,
    if_match: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if write {
        req = req
            .header("X-Source", "ui")
            .header("X-Actor", ACTOR)
            .header("Idempotency-Key", "k-1");
    }
    if let Some(v) = if_match {
        req = req.header("If-Match", v);
    }
    let req = match body {
        Some(b) => req
            .header("Content-Type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, headers, body)
}

/// The golden DN: 35 kg at 153752 - 152739 = 1013 paise/kg, 35,455 receivable.
fn note(id: i64, version: i32, rev: &str) -> Note {
    Note {
        id: NoteId::new(id),
        issuer: IssuerId::new(1),
        fy: "2026-27".into(),
        settlement_id: Some(SettlementId::new(5)),
        version: Version::new(version),
        supersedes: None,
        reverses: None,
        note_date: IstDate {
            year: 2027,
            month: 1,
            day: 15,
        },
        kind: NoteKind::Dn,
        party: PartyId::new(7),
        booking_serial: 42,
        reason: Some("qty cut".into()),
        qty: Qty::from_e4(350_000),
        booked_mcx: Money::from_paise(15_000_000),
        sqoff_mcx: Money::from_paise(14_898_700),
        diff_per_kg: Money::from_paise(101_300),
        amount_rupee: 35_455,
        direction: NoteDirection::Receivable,
        source: Source::Ui,
        note_number: Some(format!("DN/2026-27/12{rev}")),
        status: NoteStatus::Issued,
    }
}

fn settlement(id: i64) -> Settlement {
    Settlement {
        id: SettlementId::new(id),
        trade_id: TradeId::new(3),
        ask_id: AskId::new(9),
        cut_msg_id: None,
        qty: Qty::from_e4(350_000),
        sell_net: Money::from_paise(15_375_200),
        buyback_net: Money::from_paise(15_273_900),
        diff_per_kg: Money::from_paise(101_300),
        sqoff_mcx: Money::from_paise(14_898_700),
        amount_rupee: 35_455,
        trade_version: Version::new(4),
        settle_dup_key: vec![1, 2],
        dup_ord: 0,
        today_ist: IstDate {
            year: 2027,
            month: 1,
            day: 15,
        },
        at: UtcTime::from_unix_micros(common::START),
    }
}

fn err(code: ErrorCode) -> Error {
    Error::new(code, "from the mock")
}

fn assert_problem(status: StatusCode, body: &Value, want: StatusCode, code_num: u64) {
    assert_eq!(status, want, "{body}");
    assert_eq!(body["code_num"], code_num, "{body}");
    assert_eq!(body["status"], want.as_u16(), "{body}");
}

#[tokio::test]
async fn notes_routes_against_mock() {
    // qty-cut: 202 {ask}; trade id, qty, sq-off, If-Match version, actor and a null cut msg id
    // reach the port.
    let mut s = MockSettleService::new();
    s.expect_qty_cut()
        .withf(|ctx, trade, expected, cut| {
            ctx.source == Source::Ui
                && ctx.actor == ACTOR
                && ctx.msg_id.is_none()
                && *trade == TradeId::new(3)
                && *expected == Some(Version::new(4))
                && *cut
                    == QtyCut {
                        qty: Qty::from_e4(350_000),
                        sqoff_mcx_paise: Money::from_paise(14_898_700),
                    }
        })
        .times(1)
        .returning(|_, _, _, _| Ok(AskRef::new(AskId::new(9), "Q-001")));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "POST",
        "/v1/trades/3/qty-cut",
        true,
        Some("4"),
        Some(json!({"qty": "350000", "sqoff_mcx_paise": "14898700"})),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body, json!({"ask": {"id": "9", "q_no": "Q-001"}}));

    // qty-cut without If-Match passes no version.
    let mut s = MockSettleService::new();
    s.expect_qty_cut()
        .withf(|_, _, expected, _| expected.is_none())
        .times(1)
        .returning(|_, _, _, _| Ok(AskRef::new(AskId::new(10), "Q-002")));
    let (st, _, _) = send(
        app(MockNoteService::new(), s),
        "POST",
        "/v1/trades/3/qty-cut",
        true,
        None,
        Some(json!({"qty": "10000", "sqoff_mcx_paise": "14898700"})),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED);

    // qty-cut edge validation: 422 / 1001 with fields, zero port calls (AT-FR-126-e at the edge).
    for (bad, path) in [
        (json!({"qty": "0", "sqoff_mcx_paise": "14898700"}), "qty"),
        (json!({"qty": "-5", "sqoff_mcx_paise": "14898700"}), "qty"),
        (json!({"qty": "35.5", "sqoff_mcx_paise": "14898700"}), "qty"),
        (json!({"qty": 350000, "sqoff_mcx_paise": "14898700"}), "qty"),
        (json!({"qty": "350000"}), "sqoff_mcx_paise"),
        (
            json!({"qty": "350000", "sqoff_mcx_paise": "x"}),
            "sqoff_mcx_paise",
        ),
    ] {
        let mut s = MockSettleService::new();
        s.expect_qty_cut().never();
        let (st, _, body) = send(
            app(MockNoteService::new(), s),
            "POST",
            "/v1/trades/3/qty-cut",
            true,
            None,
            Some(bad),
        )
        .await;
        assert_problem(st, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);
        assert!(
            body["fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["path"] == path),
            "{body}"
        );
    }

    // qty-cut without Idempotency-Key: 422 / 1001, zero port calls.
    let mut s = MockSettleService::new();
    s.expect_qty_cut().never();
    let req = Request::post("/v1/trades/3/qty-cut")
        .header("X-Source", "ui")
        .header("Content-Type", "application/json")
        .body(Body::from(
            json!({"qty": "350000", "sqoff_mcx_paise": "14898700"}).to_string(),
        ))
        .unwrap();
    let res = app(MockNoteService::new(), s).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // qty-cut: 2005 from the port is 409.
    let mut s = MockSettleService::new();
    s.expect_qty_cut()
        .times(1)
        .returning(|_, _, _, _| Err(err(ErrorCode::ReleasedLocked)));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "POST",
        "/v1/trades/3/qty-cut",
        true,
        None,
        Some(json!({"qty": "350000", "sqoff_mcx_paise": "14898700"})),
    )
    .await;
    assert_problem(st, &body, StatusCode::CONFLICT, 2005);

    // Settlements: list and view are 200; an unknown id is 404 / 1003; 3001 is 503.
    let mut s = MockSettleService::new();
    s.expect_settlement_list()
        .times(1)
        .returning(|| Ok(vec![settlement(5)]));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "GET",
        "/v1/settlements",
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["amount_rupee"], "35455");
    assert_eq!(body[0]["qty"], "350000");

    let mut s = MockSettleService::new();
    s.expect_settlement_get()
        .withf(|id| *id == SettlementId::new(5))
        .times(1)
        .returning(|id| Ok(settlement(id.get())));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "GET",
        "/v1/settlements/5",
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["id"], 5);
    assert_eq!(body["trade_id"], 3);
    assert_eq!(body["ask_id"], "9");
    assert_eq!(body["sell_net_paise"], "15375200");
    assert_eq!(body["buyback_net_paise"], "15273900");
    assert_eq!(body["diff_paise_per_kg"], "101300");
    assert_eq!(body["today_ist"], "2027-01-15");
    assert_eq!(body["cut_msg_id"], Value::Null);

    let mut s = MockSettleService::new();
    s.expect_settlement_get()
        .times(1)
        .returning(|_| Err(err(ErrorCode::NotFound)));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "GET",
        "/v1/settlements/99",
        false,
        None,
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::NOT_FOUND, 1003);

    let mut s = MockSettleService::new();
    s.expect_settlement_list()
        .times(1)
        .returning(|| Err(err(ErrorCode::QuorumLost)));
    let (st, _, body) = send(
        app(MockNoteService::new(), s),
        "GET",
        "/v1/settlements",
        false,
        None,
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::SERVICE_UNAVAILABLE, 3001);

    // Notes list: 200; filters reach the port; an unknown type is 422 / 1001 with no call.
    let mut n = MockNoteService::new();
    n.expect_list()
        .withf(|f| {
            *f == NoteFilter {
                kind: Some(NoteKind::Dn),
                issuer: Some(IssuerId::new(1)),
                fy: Some("2026-27".into()),
            }
        })
        .times(1)
        .returning(|_| Ok(vec![note(11, 1, "")]));
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "GET",
        "/v1/notes?type=DN&issuer=1&fy=2026-27",
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body[0]["type"], "DN");

    let mut n = MockNoteService::new();
    n.expect_list()
        .withf(|f| *f == NoteFilter::default())
        .times(1)
        .returning(|_| Ok(Vec::new()));
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "GET",
        "/v1/notes",
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body, json!([]));

    let mut n = MockNoteService::new();
    n.expect_list().never();
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "GET",
        "/v1/notes?type=XN",
        false,
        None,
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);

    // Note view: 200 with the 14 FR-127 fields and ETag = version; unknown is 404 / 1003.
    let mut n = MockNoteService::new();
    n.expect_get()
        .withf(|id| *id == NoteId::new(11))
        .times(1)
        .returning(|_| Ok(note(11, 3, "")));
    let (st, headers, body) = send(
        app(n, MockSettleService::new()),
        "GET",
        "/v1/notes/11",
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(headers["etag"], "3");
    for field in [
        "note_date",
        "type",
        "party_id",
        "booking_serial",
        "reason",
        "qty",
        "booked_mcx_paise",
        "sqoff_mcx_paise",
        "diff_paise_per_kg",
        "amount_rupee",
        "direction",
        "source",
        "note_number",
        "status",
    ] {
        assert!(
            !body[field].is_null() && body[field] != "",
            "{field}: {body}"
        );
    }
    assert_eq!(body["note_date"], "2027-01-15");
    assert_eq!(body["type"], "DN");
    assert_eq!(body["amount_rupee"], "35455");
    assert_eq!(body["direction"], "RECEIVABLE");
    assert_eq!(body["source"], "ui");
    assert_eq!(body["status"], "ISSUED");
    assert_eq!(body["note_number"], "DN/2026-27/12");
    assert_eq!(body["version"], 3);

    let mut n = MockNoteService::new();
    n.expect_get()
        .times(1)
        .returning(|_| Err(err(ErrorCode::NotFound)));
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "GET",
        "/v1/notes/99",
        false,
        None,
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::NOT_FOUND, 1003);

    // PATCH: the version and reason reach the port; 200 with the -Rn note and its ETag.
    let mut n = MockNoteService::new();
    n.expect_edit()
        .withf(|ctx, id, expected, reason| {
            ctx.actor == ACTOR
                && *id == NoteId::new(11)
                && *expected == Version::new(3)
                && reason.as_deref() == Some("rate typo")
        })
        .times(1)
        .returning(|_, _, _, _| Ok(note(12, 1, "-R1")));
    let (st, headers, body) = send(
        app(n, MockSettleService::new()),
        "PATCH",
        "/v1/notes/11",
        true,
        Some("3"),
        Some(json!({"reason": "rate typo"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(headers["etag"], "1");
    assert_eq!(body["note_number"], "DN/2026-27/12-R1");

    // Cancel: the version reaches the port; 200.
    let mut n = MockNoteService::new();
    n.expect_cancel()
        .withf(|ctx, id, expected| {
            ctx.actor == ACTOR && *id == NoteId::new(11) && *expected == Version::new(3)
        })
        .times(1)
        .returning(|_, _, _| {
            let mut c = note(13, 1, "");
            c.status = NoteStatus::Cancelled;
            c.note_number = None;
            Ok(c)
        });
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "POST",
        "/v1/notes/11/cancel",
        true,
        Some("3"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "CANCELLED");

    // PATCH and cancel without If-Match: 428 / 1006, zero port calls.
    for (method, uri) in [("PATCH", "/v1/notes/11"), ("POST", "/v1/notes/11/cancel")] {
        let mut n = MockNoteService::new();
        n.expect_edit().never();
        n.expect_cancel().never();
        let (st, _, body) = send(
            app(n, MockSettleService::new()),
            method,
            uri,
            true,
            None,
            Some(json!({"reason": "x"})),
        )
        .await;
        assert_problem(st, &body, StatusCode::PRECONDITION_REQUIRED, 1006);
    }

    // PATCH and cancel on a stale version or a non-ISSUED note (port 2001): 409 / 2001.
    let mut n = MockNoteService::new();
    n.expect_edit()
        .times(1)
        .returning(|_, _, _, _| Err(err(ErrorCode::VersionStale)));
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "PATCH",
        "/v1/notes/11",
        true,
        Some("2"),
        Some(json!({})),
    )
    .await;
    assert_problem(st, &body, StatusCode::CONFLICT, 2001);

    let mut n = MockNoteService::new();
    n.expect_cancel()
        .times(1)
        .returning(|_, _, _| Err(err(ErrorCode::VersionStale)));
    let (st, _, body) = send(
        app(n, MockSettleService::new()),
        "POST",
        "/v1/notes/11/cancel",
        true,
        Some("2"),
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::CONFLICT, 2001);

    // A non-integer id is 422 / 1001 with no call.
    let (st, _, body) = send(
        app(MockNoteService::new(), MockSettleService::new()),
        "GET",
        "/v1/notes/abc",
        false,
        None,
        None,
    )
    .await;
    assert_problem(st, &body, StatusCode::UNPROCESSABLE_ENTITY, 1001);
}

/// One write with `X-Source: wa`, `X-Actor`, `Idempotency-Key`, `If-Match: 3` and `auth` as the
/// `Authorization` header.
async fn send_wa(app: Router, method: &str, uri: &str, auth: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("X-Source", "wa")
        .header("X-Actor", ACTOR)
        .header("Idempotency-Key", "k-wa")
        .header("If-Match", "3")
        .header("Content-Type", "application/json");
    if let Some(v) = auth {
        req = req.header("Authorization", v);
    }
    let body = json!({"qty": "350000", "sqoff_mcx_paise": "14898700", "reason": "r"});
    let res = app
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

/// core-v1.yaml `Access`: an `X-Source: wa` write needs a valid bridge bearer; a missing or wrong
/// one is 401 / 1005 with zero port calls. A valid one reaches the port with `Source::Wa`.
#[tokio::test]
async fn notes_writes_need_bridge_bearer_for_wa() {
    let writes = [
        ("POST", "/v1/trades/3/qty-cut"),
        ("PATCH", "/v1/notes/11"),
        ("POST", "/v1/notes/11/cancel"),
    ];
    let wrong = "Bearer nope".to_string();
    for (method, uri) in writes {
        for auth in [None, Some(wrong.as_str())] {
            let mut n = MockNoteService::new();
            n.expect_edit().never();
            n.expect_cancel().never();
            let mut s = MockSettleService::new();
            s.expect_qty_cut().never();
            let (st, body) = send_wa(app(n, s), method, uri, auth).await;
            assert_problem(st, &body, StatusCode::UNAUTHORIZED, 1005);
        }
    }

    let bearer = format!("Bearer {TOKEN}");
    let mut s = MockSettleService::new();
    s.expect_qty_cut()
        .withf(|ctx, _, _, _| ctx.source == Source::Wa)
        .times(1)
        .returning(|_, _, _, _| Ok(AskRef::new(AskId::new(9), "Q-001")));
    let (st, body) = send_wa(
        app(MockNoteService::new(), s),
        "POST",
        "/v1/trades/3/qty-cut",
        Some(&bearer),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");

    let mut n = MockNoteService::new();
    n.expect_edit()
        .withf(|ctx, _, _, _| ctx.source == Source::Wa)
        .times(1)
        .returning(|_, _, _, _| Ok(note(12, 1, "-R1")));
    let (st, body) = send_wa(
        app(n, MockSettleService::new()),
        "PATCH",
        "/v1/notes/11",
        Some(&bearer),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");

    let mut n = MockNoteService::new();
    n.expect_cancel()
        .withf(|ctx, _, _| ctx.source == Source::Wa)
        .times(1)
        .returning(|_, _, _| Ok(note(13, 1, "")));
    let (st, body) = send_wa(
        app(n, MockSettleService::new()),
        "POST",
        "/v1/notes/11/cancel",
        Some(&bearer),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");

    // A UI write with a wrong bearer is 401 too (contacts::authorize); none is still fine above.
    let mut s = MockSettleService::new();
    s.expect_qty_cut().never();
    let req = Request::post("/v1/trades/3/qty-cut")
        .header("X-Source", "ui")
        .header("X-Actor", ACTOR)
        .header("Idempotency-Key", "k-ui")
        .header("Authorization", "Bearer nope")
        .header("Content-Type", "application/json")
        .body(Body::from(
            json!({"qty": "350000", "sqoff_mcx_paise": "14898700"}).to_string(),
        ))
        .unwrap();
    let res = app(MockNoteService::new(), s).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}
