//! U2.45 `wire/contacts.rs`: `GET`/`POST`/`PATCH`/`DELETE /v1/parties/{id}/contacts` and
//! `PATCH /v1/parties/{id}/send-switch` over the U2.40 `ContactsCore` and `SendSwitchCore`
//! (04-lld/06-delta-v032-data.md §4; paths/contacts.yaml; FR-74, FR-75, FR-132). Auth follows
//! core-v1.yaml `Access`: `X-Source: wa` needs the bridge bearer, a wrong bearer is 401 / 1005.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_core_bin::wire::contacts::router;
use toolaah_party::contacts::{
    Contact, ContactId, ContactInsert, ContactStore, ContactsCore, NewContact,
};
use toolaah_party::party_service::CondWrite;
use toolaah_party::send_switch::{SendSwitch, SendSwitchCore, SendSwitchStore};
use toolaah_ports::Error;
use toolaah_types::{PartyId, Version};
use tower::ServiceExt;

const TOKEN: &str = "bridge-token";

struct Auth;

impl BridgeAuth for Auth {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// In-memory `party_contact` with `UNIQUE (party_id, number)`, counting every store call. Clones
/// share the rows.
#[derive(Clone, Default)]
struct MemContacts {
    rows: Arc<Mutex<Vec<Contact>>>,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl ContactStore for MemContacts {
    async fn insert_contact(
        &self,
        party_id: PartyId,
        body: NewContact,
    ) -> Result<ContactInsert, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        if rows
            .iter()
            .any(|c| c.party_id == party_id && c.number == body.number)
        {
            return Ok(ContactInsert::Duplicate);
        }
        let id = ContactId::new(rows.len() as i64 + 1);
        rows.push(Contact {
            id,
            party_id,
            number: body.number,
            nickname: body.nickname,
            source_msg_id: body.source_msg_id,
        });
        Ok(ContactInsert::Inserted(id))
    }

    async fn list_contacts(&self, party_id: PartyId) -> Result<Vec<Contact>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let rows = self.rows.lock().unwrap();
        Ok(rows
            .iter()
            .filter(|c| c.party_id == party_id)
            .cloned()
            .collect())
    }

    async fn get_contact(
        &self,
        party_id: PartyId,
        id: ContactId,
    ) -> Result<Option<Contact>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let rows = self.rows.lock().unwrap();
        Ok(rows
            .iter()
            .find(|c| c.party_id == party_id && c.id == id)
            .cloned())
    }

    async fn update_nickname(
        &self,
        party_id: PartyId,
        id: ContactId,
        nickname: String,
    ) -> Result<bool, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        match rows
            .iter_mut()
            .find(|c| c.party_id == party_id && c.id == id)
        {
            Some(c) => {
                c.nickname = nickname;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn delete_contact(&self, party_id: PartyId, id: ContactId) -> Result<bool, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|c| !(c.party_id == party_id && c.id == id));
        Ok(rows.len() != before)
    }
}

/// In-memory `party_send_switch` with a version CAS, counting every store call. Clones share the
/// rows.
#[derive(Clone, Default)]
struct MemSwitch {
    rows: Arc<Mutex<Vec<SendSwitch>>>,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl SendSwitchStore for MemSwitch {
    async fn get_switch(&self, party_id: PartyId) -> Result<Option<SendSwitch>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let rows = self.rows.lock().unwrap();
        Ok(rows.iter().find(|s| s.party_id == party_id).copied())
    }

    async fn insert_switch(&self, switch: SendSwitch) -> Result<CondWrite, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        if rows.iter().any(|s| s.party_id == switch.party_id) {
            return Ok(CondWrite::Stale);
        }
        rows.push(switch);
        Ok(CondWrite::Applied)
    }

    async fn update_switch(
        &self,
        expected: Version,
        switch: SendSwitch,
    ) -> Result<CondWrite, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        match rows
            .iter_mut()
            .find(|s| s.party_id == switch.party_id && s.version == expected)
        {
            Some(s) => {
                *s = switch;
                Ok(CondWrite::Applied)
            }
            None => Ok(CondWrite::Stale),
        }
    }
}

struct Fx {
    contacts: Arc<ContactsCore<MemContacts>>,
    contact_store: MemContacts,
    switch: Arc<SendSwitchCore<MemSwitch>>,
    switch_store: MemSwitch,
}

impl Fx {
    fn new() -> Fx {
        let contact_store = MemContacts::default();
        let switch_store = MemSwitch::default();
        Fx {
            contacts: Arc::new(ContactsCore::new(contact_store.clone())),
            contact_store,
            switch: Arc::new(SendSwitchCore::new(switch_store.clone())),
            switch_store,
        }
    }

    fn store_calls(&self) -> usize {
        self.contact_store.calls.load(Ordering::SeqCst)
            + self.switch_store.calls.load(Ordering::SeqCst)
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, Option<String>, Value) {
        let app = router(self.contacts.clone(), self.switch.clone(), Arc::new(Auth));
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let etag = res
            .headers()
            .get("etag")
            .map(|v| v.to_str().unwrap().to_string());
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, etag, body)
    }
}

/// A UI request with the write headers.
fn ui(method: &str, uri: &str, body: Option<Value>) -> axum::http::request::Builder {
    let b = Request::builder()
        .method(method)
        .uri(uri)
        .header("X-Source", "ui")
        .header("X-Actor", "ui")
        .header("Idempotency-Key", format!("k-{method}-{uri}"));
    if body.is_some() {
        b.header("content-type", "application/json")
    } else {
        b
    }
}

fn body(v: Option<Value>) -> Body {
    v.map_or_else(Body::empty, |v| Body::from(v.to_string()))
}

fn contact(number: &str) -> Value {
    json!({"number": number, "nickname": "Ravi", "source_msg_id": "m-1"})
}

async fn add(fx: &Fx, party: i64, number: &str) -> (StatusCode, Value) {
    let b = Some(contact(number));
    let req = ui("POST", &format!("/v1/parties/{party}/contacts"), b.clone())
        .body(body(b))
        .unwrap();
    let (status, _, v) = fx.call(req).await;
    (status, v)
}

#[tokio::test]
async fn contacts_post_second_number_then_get_lists_both() {
    let fx = Fx::new();
    let (s1, first) = add(&fx, 7, "919800000001").await;
    assert_eq!(s1, StatusCode::CREATED, "{first}");
    assert_eq!(first["party_id"], 7);
    assert_eq!(first["number"], "919800000001");
    let (s2, second) = add(&fx, 7, "919800000002").await;
    assert_eq!(s2, StatusCode::CREATED, "{second}");

    let req = ui("GET", "/v1/parties/7/contacts", None)
        .body(Body::empty())
        .unwrap();
    let (status, _, list) = fx.call(req).await;
    assert_eq!(status, StatusCode::OK);
    let numbers: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["number"].as_str().unwrap())
        .collect();
    assert_eq!(numbers, ["919800000001", "919800000002"]);
    assert!(list[0].get("send_on").is_none(), "a contact has no switch");
}

#[tokio::test]
async fn contacts_duplicate_number_is_422_1001_on_number() {
    let fx = Fx::new();
    assert_eq!(add(&fx, 7, "919800000001").await.0, StatusCode::CREATED);
    let (status, problem) = add(&fx, 7, "919800000001").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem["code_num"], 1001);
    assert_eq!(problem["fields"][0]["path"], "number");
    // The same number under another party is allowed (V14).
    assert_eq!(add(&fx, 8, "919800000001").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn contacts_post_leaves_send_switch_off() {
    let fx = Fx::new();
    assert_eq!(add(&fx, 7, "919800000001").await.0, StatusCode::CREATED);
    let sw = fx.switch.get(PartyId::new(7)).await.unwrap();
    assert!(
        !sw.send_on,
        "FR-75: saving a contact never turns the switch on"
    );
    assert!(fx.switch_store.rows.lock().unwrap().is_empty());
}

#[tokio::test]
async fn contacts_patch_nickname_and_delete_by_contact_id() {
    let fx = Fx::new();
    let (_, c) = add(&fx, 7, "919800000001").await;
    let id = c["id"].as_i64().unwrap();

    let b = Some(json!({"nickname": "Ravi bhai"}));
    let req = ui(
        "PATCH",
        &format!("/v1/parties/7/contacts?contact_id={id}"),
        b.clone(),
    )
    .header("If-Match", "1")
    .body(body(b))
    .unwrap();
    let (status, _, v) = fx.call(req).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["nickname"], "Ravi bhai");

    let req = ui(
        "DELETE",
        &format!("/v1/parties/7/contacts?contact_id={id}"),
        None,
    )
    .body(Body::empty())
    .unwrap();
    assert_eq!(fx.call(req).await.0, StatusCode::NO_CONTENT);

    let req = ui(
        "DELETE",
        &format!("/v1/parties/7/contacts?contact_id={id}"),
        None,
    )
    .body(Body::empty())
    .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(problem["code_num"], 1003);
}

#[tokio::test]
async fn contacts_patch_without_if_match_is_428() {
    let fx = Fx::new();
    let (_, c) = add(&fx, 7, "919800000001").await;
    let id = c["id"].as_i64().unwrap();
    let b = Some(json!({"nickname": "x"}));
    let req = ui(
        "PATCH",
        &format!("/v1/parties/7/contacts?contact_id={id}"),
        b.clone(),
    )
    .body(body(b))
    .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(problem["code_num"], 1006);
}

#[tokio::test]
async fn contacts_post_without_idempotency_key_is_422_and_no_store_call() {
    let fx = Fx::new();
    let req = Request::builder()
        .method("POST")
        .uri("/v1/parties/7/contacts")
        .header("X-Source", "ui")
        .body(body(Some(contact("919800000001"))))
        .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem["code_num"], 1001);
    assert_eq!(fx.store_calls(), 0);
}

#[tokio::test]
async fn send_switch_without_if_match_is_428_1006() {
    let fx = Fx::new();
    let b = Some(json!({"on": true}));
    let req = ui("PATCH", "/v1/parties/7/send-switch", b.clone())
        .body(body(b))
        .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(problem["code_num"], 1006);
    assert_eq!(fx.store_calls(), 0);
}

#[tokio::test]
async fn send_switch_on_bumps_version_and_sets_etag() {
    let fx = Fx::new();
    let v = Version::INITIAL.get();
    let b = Some(json!({"on": true}));
    let req = ui("PATCH", "/v1/parties/7/send-switch", b.clone())
        .header("If-Match", v.to_string())
        .body(body(b))
        .unwrap();
    let (status, etag, sw) = fx.call(req).await;
    assert_eq!(status, StatusCode::OK, "{sw}");
    assert_eq!(sw["party_id"], 7);
    assert_eq!(sw["send_on"], true);
    assert_eq!(sw["version"], v + 1);
    assert_eq!(etag.as_deref(), Some((v + 1).to_string().as_str()));

    // Flip back off: the version goes up again.
    let b = Some(json!({"on": false}));
    let req = ui("PATCH", "/v1/parties/7/send-switch", b.clone())
        .header("If-Match", (v + 1).to_string())
        .body(body(b))
        .unwrap();
    let (status, _, sw) = fx.call(req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sw["send_on"], false);
    assert_eq!(sw["version"], v + 2);
}

#[tokio::test]
async fn send_switch_stale_if_match_is_409_and_no_write() {
    let fx = Fx::new();
    let b = Some(json!({"on": true}));
    let req = ui("PATCH", "/v1/parties/7/send-switch", b.clone())
        .header("If-Match", "5")
        .body(body(b))
        .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(problem["code_num"], 2001);
    assert!(fx.switch_store.rows.lock().unwrap().is_empty());
}

#[tokio::test]
async fn send_switch_body_without_on_is_422() {
    let fx = Fx::new();
    let b = Some(json!({"on": "yes"}));
    let req = ui("PATCH", "/v1/parties/7/send-switch", b.clone())
        .header("If-Match", "1")
        .body(body(b))
        .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem["fields"][0]["path"], "on");
    assert_eq!(fx.store_calls(), 0);
}

#[tokio::test]
async fn unauthenticated_wa_call_refused() {
    let fx = Fx::new();
    let cases = [
        (
            "PATCH",
            "/v1/parties/7/send-switch",
            Some(json!({"on": true})),
        ),
        (
            "POST",
            "/v1/parties/7/contacts",
            Some(contact("919800000001")),
        ),
        ("GET", "/v1/parties/7/contacts", None),
        ("DELETE", "/v1/parties/7/contacts?contact_id=1", None),
    ];
    for (method, uri, b) in cases {
        for bearer in [None, Some("Bearer wrong"), Some("Basic abc")] {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("X-Source", "wa")
                .header("X-Actor", "919800000001")
                .header("Idempotency-Key", "k")
                .header("If-Match", "1");
            if let Some(v) = bearer {
                req = req.header("Authorization", v);
            }
            let (status, _, problem) = fx.call(req.body(body(b.clone())).unwrap()).await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "{method} {uri} {bearer:?}"
            );
            assert_eq!(problem["code_num"], 1005);
        }
    }
    // A UI request that presents a wrong bearer is refused too.
    let req = ui(
        "PATCH",
        "/v1/parties/7/send-switch",
        Some(json!({"on": true})),
    )
    .header("If-Match", "1")
    .header("Authorization", "Bearer wrong")
    .body(body(Some(json!({"on": true}))))
    .unwrap();
    assert_eq!(fx.call(req).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(fx.store_calls(), 0, "no store call on a refused request");

    // With the right bearer a wa request goes through.
    let req = Request::builder()
        .method("PATCH")
        .uri("/v1/parties/7/send-switch")
        .header("X-Source", "wa")
        .header("X-Actor", "919800000001")
        .header("Idempotency-Key", "k")
        .header("If-Match", "1")
        .header("Authorization", format!("Bearer {TOKEN}"))
        .body(body(Some(json!({"on": true}))))
        .unwrap();
    assert_eq!(fx.call(req).await.0, StatusCode::OK);
}

#[tokio::test]
async fn missing_x_source_is_422_and_no_store_call() {
    let fx = Fx::new();
    let req = Request::builder()
        .uri("/v1/parties/7/contacts")
        .body(Body::empty())
        .unwrap();
    let (status, _, problem) = fx.call(req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem["fields"][0]["path"], "X-Source");
    assert_eq!(fx.store_calls(), 0);
}
