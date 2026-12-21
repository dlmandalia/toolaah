//! CR-073 WA side of the pending-delivery report (04-lld/10-delta-v053-api.md §2, §3, §5; FR-157,
//! FR-2): the `JidResolver` adapter over `toolaah_party::jid_lookup::resolve_actor`, reading only
//! through the report transaction it is handed, and the `WaReport` handler that calls
//! `PendingDelivery::wa` and renders through `toolaah_notify::pending_delivery`. All fakes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use toolaah_core_bin::wire::wa::{
    FAILED_TEXT, JidResolver, REFUSED_TEXT, RETRY_TEXT, ReportNames, WaReport,
};
use toolaah_party::jid_lookup::{Denial, DenialAudit};
use toolaah_ports::{Error, ErrorCode};
use toolaah_read::pending_delivery::{
    ActorResolver, Entry, GroupRow, PendingDelivery, ReportAudit, ReportError, ReportStore,
    ReportTx, Scope, StoreError,
};

const OWN: &str = "919876543210@s.whatsapp.net";
const OWN_NUMBER: &str = "919876543210";
const SHARED: &str = "919111111111@s.whatsapp.net";
const SHARED_NUMBER: &str = "919111111111";
const STRANGER: &str = "919222222222@s.whatsapp.net";
const LKS: &str = "120363000000000001@g.us";
const OTHER_CHAT: &str = "120363000000000002@g.us";

const PARTY_A: i64 = 1;
const PARTY_B: i64 = 2;
const NAME_A: &str = "Asha Silver Traders";
const NAME_B: &str = "Bala Gold House";
const SILVER: i64 = 10;

type Log = Arc<Mutex<Vec<String>>>;

/// Scripted reads; every call is logged.
#[derive(Clone, Default)]
struct Script {
    numbers: HashMap<String, Vec<i64>>,
    classes: HashMap<String, String>,
    timeout_on_number: bool,
    timeout_on_class: bool,
    timeout_on_rows: bool,
    fail_on_rows: bool,
}

fn script() -> Script {
    let mut s = Script::default();
    s.numbers.insert(OWN_NUMBER.into(), vec![PARTY_A]);
    s.numbers
        .insert(SHARED_NUMBER.into(), vec![PARTY_A, PARTY_B]);
    s.classes.insert(LKS.into(), "lks_group".into());
    s
}

struct FakeTx {
    script: Script,
    log: Log,
}

/// One party's buy silver rows: a date row, the working line, the section and the side grand.
fn rows(party: i64) -> Vec<GroupRow> {
    let row = |g: (bool, bool, bool), party_id, commodity_id, date: Option<&str>| GroupRow {
        g_party: g.0,
        g_date: g.1,
        g_commodity: g.2,
        party_id,
        side: "buy".into(),
        commodity_id,
        promised_date: date.map(str::to_owned),
        booked: 100_000,
        delivered: 40_000,
        netted: 0,
        pending: 60_000,
        incomplete_qty: 0,
        short_awaiting_decision: false,
    };
    vec![
        row(
            (false, false, false),
            Some(party),
            Some(SILVER),
            Some("2026-12-10"),
        ),
        row((false, true, false), Some(party), Some(SILVER), None),
        row((false, true, true), Some(party), None, None),
        row((true, true, true), None, None, None),
    ]
}

impl ReportTx for FakeTx {
    async fn report_rows(&mut self, party_id: Option<i64>) -> Result<Vec<GroupRow>, StoreError> {
        self.log.lock().unwrap().push(format!("rows {party_id:?}"));
        if self.script.timeout_on_rows {
            return Err(StoreError::StatementTimeout);
        }
        if self.script.fail_on_rows {
            return Err(StoreError::Other(Error::new(ErrorCode::Internal, "db")));
        }
        Ok(match party_id {
            Some(p) => rows(p),
            None => [rows(PARTY_A), rows(PARTY_B)].concat(),
        })
    }

    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<i64>, StoreError> {
        self.log.lock().unwrap().push(format!("number {number}"));
        if self.script.timeout_on_number {
            return Err(StoreError::StatementTimeout);
        }
        Ok(self.script.numbers.get(number).cloned().unwrap_or_default())
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, StoreError> {
        self.log.lock().unwrap().push(format!("class {chat_jid}"));
        if self.script.timeout_on_class {
            return Err(StoreError::StatementTimeout);
        }
        Ok(self.script.classes.get(chat_jid).cloned())
    }

    async fn commit(self) -> Result<(), StoreError> {
        self.log.lock().unwrap().push("commit".into());
        Ok(())
    }
}

struct FakeStore {
    script: Script,
    log: Log,
}

impl ReportStore for FakeStore {
    type Tx = FakeTx;

    async fn begin(&self) -> Result<FakeTx, StoreError> {
        self.log.lock().unwrap().push("begin".into());
        Ok(FakeTx {
            script: self.script.clone(),
            log: self.log.clone(),
        })
    }
}

/// Records every 2027 and every 3007.
#[derive(Clone, Default)]
struct Audits {
    denied: Arc<Mutex<Vec<(String, String, Denial)>>>,
    failed: Arc<Mutex<Vec<(Entry, u16)>>>,
}

impl DenialAudit for Audits {
    async fn actor_denied(&self, sender_jid: &str, chat_jid: &str, denial: Denial) {
        self.denied
            .lock()
            .unwrap()
            .push((sender_jid.into(), chat_jid.into(), denial));
    }
}

impl ReportAudit for Audits {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.failed.lock().unwrap().push((entry, code_num));
    }
}

struct Names;

impl ReportNames for Names {
    async fn party_name(&self, party_id: i64) -> Result<String, Error> {
        match party_id {
            PARTY_A => Ok(NAME_A.into()),
            PARTY_B => Ok(NAME_B.into()),
            _ => Err(Error::new(ErrorCode::NotFound, "no party")),
        }
    }

    async fn commodity(&self, commodity_id: i64) -> Result<(String, String), Error> {
        match commodity_id {
            SILVER => Ok(("Silver".into(), "kg".into())),
            _ => Err(Error::new(ErrorCode::NotFound, "no commodity")),
        }
    }
}

/// Knows no name at all.
struct NoNames;

impl ReportNames for NoNames {
    async fn party_name(&self, _: i64) -> Result<String, Error> {
        Err(Error::new(ErrorCode::NotFound, "no party"))
    }

    async fn commodity(&self, _: i64) -> Result<(String, String), Error> {
        Err(Error::new(ErrorCode::NotFound, "no commodity"))
    }
}

async fn resolve(s: Script, sender: &str, chat: &str) -> (Result<Scope, ReportError>, Log, Audits) {
    let log = Log::default();
    let audits = Audits::default();
    let mut tx = FakeTx {
        script: s,
        log: log.clone(),
    };
    let got = JidResolver::new(audits.clone())
        .resolve(&mut tx, sender, chat)
        .await;
    (got, log, audits)
}

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

// 11e: the resolver.

#[tokio::test]
async fn resolver_own_number_is_own_party() {
    let (got, log, audits) = resolve(script(), OWN, OTHER_CHAT).await;
    assert!(matches!(got, Ok(Scope::Party(PARTY_A))), "{got:?}");
    assert_eq!(logged(&log), vec![format!("number {OWN_NUMBER}")]);
    assert!(audits.denied.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resolver_number_on_two_parties_is_2027_once() {
    let (got, log, audits) = resolve(script(), SHARED, LKS).await;
    assert!(matches!(got, Err(ReportError::Actor)), "{got:?}");
    assert_eq!(logged(&log), vec![format!("number {SHARED_NUMBER}")]);
    assert_eq!(
        *audits.denied.lock().unwrap(),
        vec![(SHARED.to_owned(), LKS.to_owned(), Denial::ManyParties)]
    );
}

#[tokio::test]
async fn resolver_unknown_number_outside_lks_is_2027_once() {
    let (got, log, audits) = resolve(script(), STRANGER, OTHER_CHAT).await;
    assert!(matches!(got, Err(ReportError::Actor)), "{got:?}");
    assert_eq!(
        logged(&log),
        vec![
            "number 919222222222".to_owned(),
            format!("class {OTHER_CHAT}")
        ]
    );
    assert_eq!(
        *audits.denied.lock().unwrap(),
        vec![(STRANGER.to_owned(), OTHER_CHAT.to_owned(), Denial::NoParty)]
    );
}

#[tokio::test]
async fn resolver_unknown_number_in_lks_is_all_parties() {
    let (got, log, audits) = resolve(script(), STRANGER, LKS).await;
    assert!(matches!(got, Ok(Scope::AllParties)), "{got:?}");
    assert_eq!(logged(&log).len(), 2);
    assert!(audits.denied.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resolver_own_number_in_lks_is_own_party_only() {
    let (got, _, audits) = resolve(script(), OWN, LKS).await;
    assert!(matches!(got, Ok(Scope::Party(PARTY_A))), "{got:?}");
    assert!(audits.denied.lock().unwrap().is_empty());
}

#[tokio::test]
async fn resolver_timeout_on_either_read_is_3007_not_2027() {
    let mut on_number = script();
    on_number.timeout_on_number = true;
    let mut on_class = script();
    on_class.timeout_on_class = true;
    for (s, sender) in [(on_number, OWN), (on_class, STRANGER)] {
        let (got, _, audits) = resolve(s, sender, OTHER_CHAT).await;
        assert!(matches!(got, Err(ReportError::Timeout)), "{got:?}");
        assert!(audits.denied.lock().unwrap().is_empty());
    }
}

// 11f: the WA handler.

fn handler<N: ReportNames>(
    s: Script,
    names: N,
) -> (WaReport<FakeStore, Audits, Audits, N>, Log, Audits) {
    let log = Log::default();
    let audits = Audits::default();
    let reports = Arc::new(PendingDelivery::new(
        FakeStore {
            script: s,
            log: log.clone(),
        },
        audits.clone(),
    ));
    let wa = WaReport::new(reports, JidResolver::new(audits.clone()), names);
    (wa, log, audits)
}

fn no_report_data(reply: &[String]) {
    let text = reply.join("\n");
    assert!(!text.contains(NAME_A) && !text.contains(NAME_B), "{text}");
    assert!(!text.contains("Pending delivery"), "{text}");
    assert!(!text.contains("pending-delivery report, send"), "{text}");
}

#[tokio::test]
async fn wa_report_free_text_and_token_plus_party_are_help_without_begin() {
    let help = toolaah_notify::pending_delivery::pending_delivery_help();
    for text in [
        "hello",
        "pending delivery Asha Silver Traders",
        "pending 2026-12-01",
    ] {
        let (wa, log, _) = handler(script(), Names);
        assert_eq!(wa.reply(text, OWN, OTHER_CHAT).await, vec![help.clone()]);
        assert!(logged(&log).is_empty(), "{text}: {:?}", logged(&log));
    }
}

#[tokio::test]
async fn wa_report_each_token_names_only_the_resolved_party() {
    for text in [
        "pending delivery",
        "Pending-Delivery",
        "/pendingdelivery",
        " pending ",
    ] {
        let (wa, log, _) = handler(script(), Names);
        let reply = wa.reply(text, OWN, OTHER_CHAT).await;
        let body = reply.join("\n");
        assert!(body.starts_with("Pending delivery"), "{text}: {body}");
        assert!(body.contains(NAME_A), "{body}");
        assert!(!body.contains(NAME_B), "{body}");
        assert!(body.contains("Silver"), "{body}");
        assert!(logged(&log).contains(&format!("rows Some({PARTY_A})")));
    }
}

#[tokio::test]
async fn wa_report_2027_is_the_refusal_text() {
    let (wa, _, audits) = handler(script(), Names);
    let reply = wa.reply("pending", SHARED, OTHER_CHAT).await;
    assert_eq!(reply, vec![REFUSED_TEXT.to_owned()]);
    no_report_data(&reply);
    assert_eq!(audits.denied.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn wa_report_3007_is_the_retry_text() {
    let mut s = script();
    s.timeout_on_rows = true;
    let (wa, _, audits) = handler(s, Names);
    let reply = wa.reply("pending", OWN, OTHER_CHAT).await;
    assert_eq!(reply, vec![RETRY_TEXT.to_owned()]);
    assert!(RETRY_TEXT.to_lowercase().contains("try"), "{RETRY_TEXT}");
    no_report_data(&reply);
    assert_eq!(*audits.failed.lock().unwrap(), vec![(Entry::Wa, 3007)]);
    assert!(audits.denied.lock().unwrap().is_empty());
}

#[tokio::test]
async fn wa_report_store_error_or_missing_name_is_the_failure_text() {
    let mut s = script();
    s.fail_on_rows = true;
    let (wa, _, _) = handler(s, Names);
    let reply = wa.reply("pending", OWN, OTHER_CHAT).await;
    assert_eq!(reply, vec![FAILED_TEXT.to_owned()]);
    no_report_data(&reply);
    let (wa, _, _) = handler(script(), NoNames);
    let reply = wa.reply("pending", OWN, OTHER_CHAT).await;
    assert_eq!(reply, vec![FAILED_TEXT.to_owned()]);
    no_report_data(&reply);
}

#[test]
fn wa_report_texts_carry_no_help_or_report() {
    for t in [REFUSED_TEXT, RETRY_TEXT, FAILED_TEXT] {
        no_report_data(&[t.to_owned()]);
    }
}

// Req. 4: the HTTP seam over the same service type maps 3007 and store errors by their own codes.

#[tokio::test]
async fn http_seam_maps_timeout_and_store_errors() {
    use axum::body::Bytes;
    use axum::http::HeaderMap;
    use toolaah_core_bin::wire::pending_delivery::{HttpSeam, PendingDeliverySeam};

    let mut timeout = script();
    timeout.timeout_on_rows = true;
    let mut failing = script();
    failing.fail_on_rows = true;
    for (s, status, code, code_num) in [
        (timeout, 503, "STATEMENT_TIMEOUT", 3007),
        (failing, 500, "INTERNAL", ErrorCode::Internal.num()),
    ] {
        let audits = Audits::default();
        let reports = Arc::new(PendingDelivery::new(
            FakeStore {
                script: s,
                log: Log::default(),
            },
            audits.clone(),
        ));
        let e = HttpSeam::new(reports)
            .report(None, HeaderMap::new(), Bytes::new())
            .await
            .unwrap_err();
        assert_eq!((e.status, e.code, e.code_num), (status, code, code_num));
        assert!(!e.trace_id.is_empty());
        assert!(!e.detail.contains(NAME_A) && !e.detail.contains(NAME_B));
        if code_num == 3007 {
            assert_eq!(*audits.failed.lock().unwrap(), vec![(Entry::Http, 3007)]);
        }
    }
}
