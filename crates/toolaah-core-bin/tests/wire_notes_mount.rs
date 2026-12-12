//! CR-119 (D-602): the 7 M25 notes, settlement and qty-cut routes on the router core-bin serves,
//! `app::router` (04-lld/05-delta-v027-notes.md §2; paths/notes.yaml). The state is a Test-mode
//! `StateBuilder` with the api's `Read` / `Settings` mocks and, where a case needs them,
//! `MockNoteService` / `MockSettleService` in the two M38 slots. `bridge_auth` is unset, so the
//! notes writes see the deny-all bridge auth (D-602c).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use toolaah_core_bin::app;
use toolaah_core_bin::state::{Mode, StateBuilder};
use toolaah_core_bin::wire::pending_delivery::PATH as PENDING_DELIVERY;
use toolaah_ports::{
    AskRef, IstDate, MockDb, MockNoteService, MockRead, MockSettings, MockSettleService, Note,
    NoteDirection, NoteId, NoteKind, NoteStatus, Settlement, SettlementId, Source, UtcTime,
};
use toolaah_types::{AskId, IssuerId, Money, PartyId, Qty, TradeId, Version};
use tower::ServiceExt;

const ACTOR: &str = "919800000001";

/// The served router over a test-mode state with the api mocks and, when given, the M38 slots.
fn served(slots: Option<(MockNoteService, MockSettleService)>) -> Router {
    let mut b = StateBuilder::new(
        common::clock(),
        Arc::new(MockDb::new()),
        Arc::new(common::FakeMon::healthy()),
    );
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
    if let Some((notes, settle)) = slots {
        b.set_note_service(Arc::new(notes));
        b.set_settle_service(Arc::new(settle));
        b.mark_mock("NoteService");
        b.mark_mock("SettleService");
    }
    let state = match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    };
    match app::router(&state) {
        Ok(r) => r,
        Err(e) => panic!("router failed: exit {}: {e}", e.exit_code()),
    }
}

/// Sends one request with `headers`; the status and the JSON body (`Null` when empty).
async fn send(
    app: Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, *v);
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
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

/// The UI write headers: `X-Source: ui`, `X-Actor` and `Idempotency-Key`, no `Authorization`.
const UI_WRITE: [(&str, &str); 3] = [
    ("X-Source", "ui"),
    ("X-Actor", ACTOR),
    ("Idempotency-Key", "k-1"),
];

fn cut_body() -> Value {
    json!({"qty": "350000", "sqoff_mcx_paise": "14898700"})
}

fn note(id: i64) -> Note {
    Note {
        id: NoteId::new(id),
        issuer: IssuerId::new(1),
        fy: "2026-27".into(),
        settlement_id: Some(SettlementId::new(5)),
        version: Version::new(1),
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
        note_number: Some("DN/2026-27/12".into()),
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

fn assert_problem(status: StatusCode, body: &Value, want: StatusCode, code_num: u64) {
    assert_eq!(status, want, "{body}");
    assert_eq!(body["code_num"], code_num, "{body}");
}

/// (a) A UI qty-cut with no bearer reaches the settle slot with the path's trade id: 202 `{ask}`.
#[tokio::test]
async fn wire_notes_mount_qty_cut_ui_write_is_202() {
    let mut s = MockSettleService::new();
    s.expect_qty_cut()
        .withf(|ctx, trade, expected, _| {
            ctx.source == Source::Ui
                && ctx.actor == ACTOR
                && *trade == TradeId::new(3)
                && expected.is_none()
        })
        .times(1)
        .returning(|_, _, _, _| Ok(AskRef::new(AskId::new(9), "Q-001")));
    let (st, body) = send(
        served(Some((MockNoteService::new(), s))),
        "POST",
        "/v1/trades/3/qty-cut",
        &UI_WRITE,
        Some(cut_body()),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body, json!({"ask": {"id": "9", "q_no": "Q-001"}}));
}

/// (b) `GET /v1/settlements` is 200 with the slot's rows as a JSON array.
#[tokio::test]
async fn wire_notes_mount_settlement_list_is_200_array() {
    let mut s = MockSettleService::new();
    s.expect_settlement_list()
        .times(1)
        .returning(|| Ok(vec![settlement(5)]));
    let (st, body) = send(
        served(Some((MockNoteService::new(), s))),
        "GET",
        "/v1/settlements",
        &[],
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["id"], 5);
}

/// (c) `GET /v1/notes` is 200 with the slot's rows as a JSON array.
#[tokio::test]
async fn wire_notes_mount_note_list_is_200_array() {
    let mut n = MockNoteService::new();
    n.expect_list().times(1).returning(|_| Ok(vec![note(11)]));
    let (st, body) = send(
        served(Some((n, MockSettleService::new()))),
        "GET",
        "/v1/notes",
        &[],
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["id"], 11);
}

/// The `{id}` routes reach the port with the path's id once mounted at their full paths.
#[tokio::test]
async fn wire_notes_mount_id_routes_reach_the_port() {
    let mut s = MockSettleService::new();
    s.expect_settlement_get()
        .withf(|id| *id == SettlementId::new(5))
        .times(1)
        .returning(|_| Ok(settlement(5)));
    let mut n = MockNoteService::new();
    n.expect_get()
        .withf(|id| *id == NoteId::new(11))
        .times(1)
        .returning(|_| Ok(note(11)));
    let app = served(Some((n, s)));
    let (st, body) = send(app.clone(), "GET", "/v1/settlements/5", &[], None).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["id"], 5);
    let (st, body) = send(app, "GET", "/v1/notes/11", &[], None).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["id"], 11);
}

/// (d) Without `bridge_auth` every bearer is refused: 401 / 1005 on each write, port not called
/// (the mocks expect nothing, so a call would fail the test).
#[tokio::test]
async fn wire_notes_mount_any_bearer_is_401_deny_all() {
    let app = served(Some((MockNoteService::new(), MockSettleService::new())));
    let mut ui = UI_WRITE.to_vec();
    ui.push(("Authorization", "Bearer any-token"));
    let (st, body) = send(
        app.clone(),
        "POST",
        "/v1/trades/3/qty-cut",
        &ui,
        Some(cut_body()),
    )
    .await;
    assert_problem(st, &body, StatusCode::UNAUTHORIZED, 1005);
    let mut edit = ui.clone();
    edit.push(("If-Match", "1"));
    let (st, body) = send(
        app.clone(),
        "PATCH",
        "/v1/notes/11",
        &edit,
        Some(json!({"reason": "x"})),
    )
    .await;
    assert_problem(st, &body, StatusCode::UNAUTHORIZED, 1005);
    let (st, body) = send(app.clone(), "POST", "/v1/notes/11/cancel", &edit, None).await;
    assert_problem(st, &body, StatusCode::UNAUTHORIZED, 1005);
    // A WA write with a bearer is refused too.
    let wa = [
        ("X-Source", "wa"),
        ("X-Actor", ACTOR),
        ("Idempotency-Key", "k-2"),
        ("Authorization", "Bearer any-token"),
    ];
    let (st, body) = send(app, "POST", "/v1/trades/3/qty-cut", &wa, Some(cut_body())).await;
    assert_problem(st, &body, StatusCode::UNAUTHORIZED, 1005);
}

/// (e) With both M38 slots unset (prod until CR-122) the lists answer 503 / 3004.
#[tokio::test]
async fn wire_notes_mount_unset_slots_are_503_3004() {
    let app = served(None);
    for path in ["/v1/notes", "/v1/settlements"] {
        let (st, body) = send(app.clone(), "GET", path, &[], None).await;
        assert_problem(st, &body, StatusCode::SERVICE_UNAVAILABLE, 3004);
    }
}

/// (f) Routes served before CR-119 still answer through the same router: health is 200 and the
/// pending-delivery report with no Postgres handle is 503 / 3004.
#[tokio::test]
async fn wire_notes_mount_existing_routes_unchanged() {
    let app = served(None);
    let (st, body) = send(app.clone(), "GET", "/v1/healthz", &[], None).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let (st, body) = send(app, "GET", PENDING_DELIVERY, &[], None).await;
    assert_problem(st, &body, StatusCode::SERVICE_UNAVAILABLE, 3004);
}
