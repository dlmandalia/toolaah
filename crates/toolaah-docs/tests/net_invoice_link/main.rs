//! U2.64 M14 net invoice link tests (12-delta-v061-txn2.md §1, §3; api §2, §4, §6): bill path B and
//! the link (wake) txn over a fake store that records every statement in order.
#![allow(clippy::result_large_err)]

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use toolaah_docs::invoice::{InvoiceError, InvoiceLineInsert, InvoiceLineStore, StoreError};
use toolaah_docs::net_invoice_link::{
    CurrentInvoice, LockedNet, NetBillOutcome, NetBillRequest, NetExtraNoteRequest,
    NetExtraNoteSeam, NetFix, NetLinkError, NetLinkOutcome, NetLinkRequest, NetLinkStore,
    OpenFixAsk, bill_path, link, map_error,
};
use toolaah_ports::{Error, ErrorCode, NewEvent, Source, Tx, UtcTime, WriteCtx};
use toolaah_types::{TradeId, Version};

/// Runs a future that never waits (every fake is ready at once).
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

const NET: i64 = 41;
const ROOT: i64 = 900;
const DO_DOC: i64 = 60;
const FIX_RATE: i64 = 15_300_000;

struct State {
    /// Every statement, in order.
    ops: Vec<String>,
    net: Option<LockedNet>,
    link_rows: u64,
    stored_root: Option<i64>,
    ask: Option<OpenFixAsk>,
    net_cas_rows: u64,
    ask_cas_rows: u64,
    /// B2 results, one per statement; empty means `None`.
    b2: VecDeque<Option<CurrentInvoice>>,
    line_err: Option<StoreError>,
    note_err: Option<String>,
    lines: Vec<InvoiceLineInsert>,
    notes: Vec<NetExtraNoteRequest>,
    links: Vec<(i64, i64)>,
    heads: Vec<Vec<NewEvent>>,
}

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct Fake {
    state: Arc<Mutex<State>>,
}

fn invoice(issued: bool) -> CurrentInvoice {
    CurrentInvoice {
        id: 901,
        invoice_no: "INV/26-27/0083".to_owned(),
        issuer_id: 3,
        issued_at: issued.then(|| UtcTime::from_unix_micros(1_794_290_400_000_000)),
    }
}

fn fix() -> NetFix {
    NetFix {
        mcx_p: FIX_RATE - 200_000,
        prem_p: 200_000,
        rate_p: FIX_RATE,
    }
}

impl Fake {
    fn new() -> Fake {
        Fake {
            state: Arc::new(Mutex::new(State {
                ops: Vec::new(),
                net: Some(LockedNet {
                    status: "AWAIT_FIX".to_owned(),
                    party_id: 5,
                    do_id: DO_DOC,
                    net_e4: 2000,
                    petis: 2,
                }),
                link_rows: 1,
                stored_root: Some(ROOT),
                ask: Some(OpenFixAsk {
                    ask_id: 700,
                    answer: Some(fix()),
                }),
                net_cas_rows: 1,
                ask_cas_rows: 1,
                b2: VecDeque::from([Some(invoice(false))]),
                line_err: None,
                note_err: None,
                lines: Vec::new(),
                notes: Vec::new(),
                links: Vec::new(),
                heads: Vec::new(),
            })),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn push(&self, op: &str) {
        self.st().ops.push(op.to_owned());
    }

    fn ops(&self) -> Vec<String> {
        self.st().ops.clone()
    }
}

impl InvoiceLineStore for Fake {
    async fn insert_invoice_line(
        &self,
        _tx: &mut Box<dyn Tx>,
        line: &InvoiceLineInsert,
    ) -> Result<i64, StoreError> {
        self.push("invoice_line");
        let mut st = self.st();
        if let Some(e) = st.line_err.clone() {
            return Err(e);
        }
        st.lines.push(*line);
        Ok(1_000)
    }
}

impl NetLinkStore for Fake {
    async fn lock_members(
        &self,
        _tx: &mut Box<dyn Tx>,
        members: &[TradeId],
    ) -> Result<Vec<(TradeId, Version)>, Error> {
        self.push("members");
        let mut ids: Vec<TradeId> = members.to_vec();
        ids.sort_by_key(|t| t.get());
        Ok(ids.into_iter().map(|t| (t, Version::new(2))).collect())
    }

    async fn lock_net(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
    ) -> Result<Option<LockedNet>, Error> {
        self.push("net");
        Ok(self.st().net.clone())
    }

    async fn insert_link(
        &self,
        _tx: &mut Box<dyn Tx>,
        net_id: i64,
        root: i64,
    ) -> Result<u64, Error> {
        self.push("link_insert");
        let mut st = self.st();
        st.links.push((net_id, root));
        Ok(st.link_rows)
    }

    async fn link_root(&self, _tx: &mut Box<dyn Tx>, _net_id: i64) -> Result<Option<i64>, Error> {
        self.push("link_root");
        Ok(self.st().stored_root)
    }

    async fn open_fix_ask(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
    ) -> Result<Option<OpenFixAsk>, Error> {
        self.push("fix_ask_read");
        Ok(self.st().ask)
    }

    async fn net_extra_billed_cas(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
        _fix: NetFix,
    ) -> Result<u64, Error> {
        self.push("net_cas");
        Ok(self.st().net_cas_rows)
    }

    async fn answer_fix_ask(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ask_id: i64,
        _net_id: i64,
    ) -> Result<u64, Error> {
        self.push("ask_cas");
        Ok(self.st().ask_cas_rows)
    }

    async fn lock_doc(&self, _tx: &mut Box<dyn Tx>, doc_id: i64) -> Result<Option<i32>, Error> {
        self.push("doc");
        Ok((doc_id == DO_DOC).then_some(1))
    }

    async fn read_doc_version(
        &self,
        _tx: &mut Box<dyn Tx>,
        _doc_id: i64,
        _ver: i32,
    ) -> Result<Option<i64>, Error> {
        self.push("doc_version");
        Ok(Some(61))
    }

    async fn lock_current_invoice(
        &self,
        _tx: &mut Box<dyn Tx>,
        _root: i64,
    ) -> Result<Option<CurrentInvoice>, Error> {
        self.push("invoice");
        Ok(self.st().b2.pop_front().flatten())
    }

    async fn append_events(
        &self,
        _tx: &mut Box<dyn Tx>,
        events: Vec<NewEvent>,
    ) -> Result<(), Error> {
        self.push("head");
        self.st().heads.push(events);
        Ok(())
    }
}

impl NetExtraNoteSeam for Fake {
    async fn issue_net_extra(
        &self,
        _tx: &mut Box<dyn Tx>,
        req: &NetExtraNoteRequest,
    ) -> Result<i64, Error> {
        self.push("net_extra_note");
        let mut st = self.st();
        if let Some(d) = st.note_err.clone() {
            return Err(Error::new(ErrorCode::Internal, d));
        }
        st.notes.push(req.clone());
        Ok(500)
    }
}

/// Never committed: the module must not call it.
struct NoCommit;

#[async_trait::async_trait]
impl Tx for NoCommit {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "the module must not commit",
        ))
    }
}

fn tx() -> Box<dyn Tx> {
    Box::new(NoCommit)
}

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Wa, "919800000001")
}

fn bill_req(net_extra_e4: i64, fix_rate_p: i64) -> NetBillRequest {
    NetBillRequest {
        net_id: NET,
        party_id: 5,
        do_doc_id: DO_DOC,
        chain_root_id: ROOT,
        net_extra_e4,
        fix_rate_p,
        source: Source::Ui,
    }
}

fn bill(f: &Fake, r: &NetBillRequest) -> Result<NetBillOutcome, NetLinkError> {
    let mut t = tx();
    run(bill_path(f, f, &mut t, r))
}

fn link_req(net_id: i64) -> NetLinkRequest {
    NetLinkRequest {
        net_id,
        chain_root_id: ROOT,
        members: vec![TradeId::new(12), TradeId::new(11)],
        at: UtcTime::from_unix_micros(1_794_290_400_000_000),
    }
}

fn do_link(f: &Fake, r: &NetLinkRequest) -> Result<NetLinkOutcome, NetLinkError> {
    let mut t = tx();
    run(link(f, f, &mut t, &ctx(), r))
}

const WRITES: [&str; 2] = ["invoice_line", "net_extra_note"];

fn writes(f: &Fake) -> Vec<String> {
    f.ops()
        .into_iter()
        .filter(|o| WRITES.contains(&o.as_str()))
        .collect()
}

// 9. N2 golden and overflow (CR-064 `net_extra_amount_paise`, no second copy).
#[test]
fn net_invoice_link_n2_golden_half_up() {
    for (x, r, want) in [
        (1, 15_000, 2),
        (1, 14_999, 1),
        (3, 5_000, 2),
        (2000, FIX_RATE, 3_060_000),
    ] {
        let f = Fake::new();
        let got = bill(&f, &bill_req(x, r)).unwrap();
        assert!(
            matches!(got, NetBillOutcome::Line { amount_p, .. } if amount_p == want),
            "{x} x {r}: {got:?}"
        );
        let line = f.st().lines.first().copied().unwrap();
        assert_eq!(line.amount_p, want, "{x} x {r}");
    }
}

#[test]
fn net_invoice_link_n2_bounds_and_overflow() {
    let f = Fake::new();
    let got = bill(&f, &bill_req(1_000_000_000, 1_000_000_000)).unwrap();
    assert!(
        matches!(got, NetBillOutcome::Line { amount_p, .. } if amount_p == 100_000_000_000_000),
        "{got:?}"
    );
    for (x, r) in [(i64::MAX, 2), (4_000_000_000_000, 4_000_000_000_000)] {
        let f = Fake::new();
        let err = bill(&f, &bill_req(x, r)).unwrap_err();
        assert!(err.alert(), "{x} x {r}: {err:?}");
        assert_eq!(err.code(), 9001);
        assert_eq!(err.http(), Some(500));
        assert!(
            f.ops().is_empty(),
            "no statement on overflow: {:?}",
            f.ops()
        );
    }
}

// 10. Unissued: doc FU, doc_version, invoice FU, one line; no series or note.
#[test]
fn net_invoice_link_bill_unissued_writes_one_line() {
    let f = Fake::new();
    let got = bill(&f, &bill_req(2000, FIX_RATE)).unwrap();
    assert_eq!(f.ops(), ["doc", "doc_version", "invoice", "invoice_line"]);
    let lines = f.st().lines.clone();
    assert_eq!(lines.len(), 1);
    let l = lines.first().copied().unwrap();
    assert_eq!(l.invoice_id, 901);
    assert_eq!(l.net_id, Some(NET));
    assert_eq!(l.trade_id, None);
    assert_eq!(l.amount_p, 3_060_000);
    assert!(f.st().notes.is_empty());
    assert_eq!(
        got,
        NetBillOutcome::Line {
            invoice_id: 901,
            inv_no: "INV/26-27/0083".to_owned(),
            line_id: 1_000,
            amount_p: 3_060_000,
        }
    );
}

// 11. Issued (A13): 0 invoice / invoice_line writes, then the NET_EXTRA DN seam.
#[test]
fn net_invoice_link_bill_issued_writes_one_note() {
    let f = Fake::new();
    f.st().b2 = VecDeque::from([Some(invoice(true))]);
    let got = bill(&f, &bill_req(2000, FIX_RATE)).unwrap();
    assert_eq!(f.ops(), ["doc", "doc_version", "invoice", "net_extra_note"]);
    assert!(f.st().lines.is_empty());
    let note = f.st().notes.first().cloned().unwrap();
    assert_eq!(note.issuer_id, 3, "series issuer = B2 issuer_id");
    assert_eq!(note.linked_inv_no, "INV/26-27/0083");
    assert_eq!(note.net_id, NET);
    assert_eq!(note.party_id, 5);
    assert_eq!(note.amount_p, 3_060_000);
    assert_eq!(note.net_extra_e4, 2000);
    assert_eq!(note.fix_rate_p, FIX_RATE);
    assert_eq!(
        got,
        NetBillOutcome::NetExtraNote {
            inv_no: "INV/26-27/0083".to_owned(),
            note_id: 500,
            amount_p: 3_060_000,
        }
    );
}

#[test]
fn net_invoice_link_bill_line_xor_note() {
    for issued in [false, true] {
        let f = Fake::new();
        f.st().b2 = VecDeque::from([Some(invoice(issued))]);
        bill(&f, &bill_req(2000, FIX_RATE)).unwrap();
        let w = writes(&f);
        assert_eq!(
            w.len(),
            1,
            "issued={issued}: exactly one of line / note: {w:?}"
        );
        let want = if issued {
            "net_extra_note"
        } else {
            "invoice_line"
        };
        assert_eq!(w, [want]);
    }
}

// 12. R-3: B2 0 rows runs once more; twice 0 is 3004 with 0 writes.
#[test]
fn net_invoice_link_r3_retry_once_then_bills() {
    let f = Fake::new();
    f.st().b2 = VecDeque::from([None, Some(invoice(false))]);
    bill(&f, &bill_req(2000, FIX_RATE)).unwrap();
    assert_eq!(
        f.ops(),
        ["doc", "doc_version", "invoice", "invoice", "invoice_line"]
    );
}

#[test]
fn net_invoice_link_r3_twice_zero_is_busy() {
    let f = Fake::new();
    f.st().b2 = VecDeque::from([None, None, Some(invoice(false))]);
    let err = bill(&f, &bill_req(2000, FIX_RATE)).unwrap_err();
    assert_eq!(err, NetLinkError::Busy);
    assert_eq!(err.code(), 3004);
    assert_eq!(err.http(), Some(503));
    assert_eq!(f.ops(), ["doc", "doc_version", "invoice", "invoice"]);
    assert!(writes(&f).is_empty());
}

// 13. Link idempotency (M7).
#[test]
fn net_invoice_link_same_root_is_idempotent() {
    let f = Fake::new();
    f.st().link_rows = 0;
    let got = do_link(&f, &link_req(NET)).unwrap();
    assert_eq!(got, NetLinkOutcome::AlreadyLinked);
    assert_eq!(f.ops(), ["members", "net", "link_insert", "link_root"]);
}

#[test]
fn net_invoice_link_other_root_is_500() {
    for stored in [Some(ROOT + 1), None] {
        let f = Fake::new();
        f.st().link_rows = 0;
        f.st().stored_root = stored;
        let err = do_link(&f, &link_req(NET)).unwrap_err();
        assert!(err.alert(), "{stored:?}: {err:?}");
        assert_eq!(err.code(), 9001);
        assert_eq!(err.http(), Some(500));
        assert_eq!(f.ops(), ["members", "net", "link_insert", "link_root"]);
    }
}

#[test]
fn net_invoice_link_two_nets_one_root_two_links() {
    let f = Fake::new();
    f.st().net.as_mut().unwrap().status = "SETTLED".to_owned();
    do_link(&f, &link_req(41)).unwrap();
    do_link(&f, &link_req(42)).unwrap();
    assert_eq!(f.st().links, [(41, ROOT), (42, ROOT)]);
}

#[test]
fn net_invoice_link_insert_names_conflict_target() {
    let sql = toolaah_docs::net_invoice_link::LINK_INSERT_SQL;
    assert!(sql.contains("ON CONFLICT (net_id) DO NOTHING"), "{sql}");
    assert!(!sql.contains("ON CONFLICT DO"), "targetless form: {sql}");
}

// 14. Link wake.
const WAKE: [&str; 11] = [
    "members",
    "net",
    "link_insert",
    "fix_ask_read",
    "net_cas",
    "doc",
    "doc_version",
    "invoice",
    "invoice_line",
    "ask_cas",
    "head",
];

#[test]
fn net_invoice_link_wake_bills_and_answers() {
    let f = Fake::new();
    let got = do_link(&f, &link_req(NET)).unwrap();
    assert_eq!(f.ops(), WAKE);
    assert!(
        matches!(
            &got,
            NetLinkOutcome::Billed {
                events: 2,
                bill: NetBillOutcome::Line { .. }
            }
        ),
        "{got:?}"
    );
    let heads = f.st().heads.clone();
    assert_eq!(heads.len(), 1, "one head call");
    let events = heads.first().cloned().unwrap();
    assert_eq!(events.len(), 2, "K = 2 events");
    for (e, id) in events.iter().zip(["11", "12"]) {
        assert_eq!(e.action, "extra_short_settlement");
        assert_eq!(e.object_type, "trade");
        assert_eq!(e.object_id, id);
        assert_eq!(e.version, Version::new(2));
        assert_eq!(
            e.after.as_deref(),
            Some(
                "{\"kind\":\"EXTRA_BILLED\",\"net_id\":41,\"inv_no\":\"INV/26-27/0083\",\"petis_combined\":2,\"net_e4\":2000,\"rate_paise\":15300000,\"fix_p\":15300000}"
            )
        );
    }
}

#[test]
fn net_invoice_link_wake_issued_writes_note() {
    let f = Fake::new();
    f.st().b2 = VecDeque::from([Some(invoice(true))]);
    let got = do_link(&f, &link_req(NET)).unwrap();
    assert!(
        matches!(
            &got,
            NetLinkOutcome::Billed {
                bill: NetBillOutcome::NetExtraNote { .. },
                ..
            }
        ),
        "{got:?}"
    );
    assert!(f.st().lines.is_empty());
    assert_eq!(f.st().notes.len(), 1);
}

#[test]
fn net_invoice_link_cas_zero_keeps_link() {
    let f = Fake::new();
    f.st().net_cas_rows = 0;
    let got = do_link(&f, &link_req(NET)).unwrap();
    assert_eq!(got, NetLinkOutcome::LinkKept);
    assert_eq!(
        f.ops(),
        ["members", "net", "link_insert", "fix_ask_read", "net_cas"]
    );
}

#[test]
fn net_invoice_link_null_answer_links_only() {
    for ask in [
        None,
        Some(OpenFixAsk {
            ask_id: 700,
            answer: None,
        }),
    ] {
        let f = Fake::new();
        f.st().ask = ask;
        let got = do_link(&f, &link_req(NET)).unwrap();
        assert_eq!(got, NetLinkOutcome::Linked, "{ask:?}");
        assert_eq!(f.ops(), ["members", "net", "link_insert", "fix_ask_read"]);
    }
}

#[test]
fn net_invoice_link_other_status_links_only() {
    for status in [
        "SETTLED",
        "EXTRA_BILLED",
        "FULFILLED",
        "NET_ZERO",
        "CARRIED",
    ] {
        let f = Fake::new();
        f.st().net.as_mut().unwrap().status = status.to_owned();
        let got = do_link(&f, &link_req(NET)).unwrap();
        assert_eq!(got, NetLinkOutcome::Linked, "{status}");
        assert_eq!(
            f.ops(),
            ["members", "net", "link_insert"],
            "{status}: no bill"
        );
    }
}

#[test]
fn net_invoice_link_ask_cas_zero_is_2030() {
    let f = Fake::new();
    f.st().ask_cas_rows = 0;
    let err = do_link(&f, &link_req(NET)).unwrap_err();
    assert_eq!(err, NetLinkError::Refused);
    assert_eq!(err.code(), 2030);
    assert_eq!(err.http(), Some(409));
    assert!(!f.ops().contains(&"head".to_owned()));
}

// 13. The landed CR-063 0218 guard: a net EXTRA_BILLED needs an integer rate_paise > 0, a JSON-number
// net_id and no invoice_id/invoice_line_id, and its line or ISSUED NET_EXTRA note must exist before
// the event. No other key is required.
#[test]
fn net_invoice_link_after_meets_0218_net_q2() {
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let sql = std::fs::read_to_string(
        root.join("../../contracts/sql/0218_extra_short_settlement_q2_net.sql"),
    )
    .unwrap();
    for rule in [
        "IF k = 'EXTRA_BILLED' AND has_net THEN",
        "IF NOT rate_ok OR NOT net_ok OR has_invoice THEN",
        "SELECT 1 FROM invoice_line WHERE net_id = (NEW.after->>'net_id')::bigint",
        "net_kind = 'NET_EXTRA' AND status = 'ISSUED'",
    ] {
        assert!(sql.contains(rule), "0218 lacks {rule}");
    }
    for issued in [false, true] {
        let f = Fake::new();
        f.st().b2 = VecDeque::from([Some(invoice(issued))]);
        do_link(&f, &link_req(NET)).unwrap();
        let ops = f.ops();
        let head = ops.iter().position(|o| o == "head").unwrap();
        let write = ops
            .iter()
            .position(|o| o == "invoice_line" || o == "net_extra_note")
            .unwrap();
        assert!(write < head, "issued={issued}: q2 row before the events");
        let events = f.st().heads.first().cloned().unwrap();
        for e in &events {
            assert_eq!(e.object_type, "trade");
            assert!(e.object_id.bytes().all(|b| b.is_ascii_digit()));
            let a = e.after.clone().unwrap();
            assert!(
                a.contains(&format!("\"net_id\":{NET},")),
                "net_id number: {a}"
            );
            assert!(a.contains(&format!("\"rate_paise\":{FIX_RATE},")), "{a}");
            assert!(
                !a.contains("invoice_id") && !a.contains("invoice_line_id"),
                "{a}"
            );
        }
    }
}

// 15. Link lock order against contracts/sql/lock_order.txt.
fn lock_order() -> Vec<String> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let text = std::fs::read_to_string(root.join("../../contracts/sql/lock_order.txt")).unwrap();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The lock_order table of a recorded statement; `None` for a plain read with no row lock.
fn table(op: &str) -> Option<&'static str> {
    match op {
        "members" => Some("trade"),
        "net" | "link_insert" | "net_cas" => Some("delivery_net"),
        "doc" => Some("doc"),
        "doc_version" => Some("doc_version"),
        // The net line INSERT sits at the invoice slot (CR-064 NET_LINE_PLAN).
        "invoice" | "invoice_line" => Some("invoice"),
        "net_extra_note" => Some("series"),
        "ask_cas" => Some("ask"),
        "head" => Some("ledger_head"),
        _ => None,
    }
}

fn non_decreasing(ops: &[String]) -> Result<(), String> {
    let order = lock_order();
    let mut last = 0;
    for op in ops {
        let Some(t) = table(op) else { continue };
        let rank = order
            .iter()
            .position(|l| l == t)
            .ok_or_else(|| format!("{t} is not in lock_order.txt"))?;
        if rank < last {
            return Err(format!("{op} ({t}) after a later table"));
        }
        last = rank;
    }
    Ok(())
}

#[test]
fn net_invoice_link_lock_order() {
    for issued in [false, true] {
        let f = Fake::new();
        f.st().b2 = VecDeque::from([Some(invoice(issued))]);
        do_link(&f, &link_req(NET)).unwrap();
        assert_eq!(
            non_decreasing(&f.ops()),
            Ok(()),
            "issued={issued}: {:?}",
            f.ops()
        );
    }
    let mut broken: Vec<String> = WAKE.iter().map(|s| (*s).to_owned()).collect();
    broken.retain(|o| o != "link_insert");
    let at = broken.iter().position(|o| o == "invoice").unwrap() + 1;
    broken.insert(at, "link_insert".to_owned());
    assert!(non_decreasing(&broken).is_err(), "link after invoice FU");
}

// 16. Error map.
#[test]
fn net_invoice_link_error_map() {
    for index in ["ux_note_net_issued", "ux_event_net", "ux_inv_line_net"] {
        let e = map_error(InvoiceError::Port(Error::new(
            ErrorCode::Internal,
            format!("db: duplicate key value violates unique constraint \"{index}\""),
        )));
        assert!(e.alert(), "{index}");
        assert_eq!(e.code(), 9001, "{index}");
        assert_eq!(e.http(), Some(500), "{index}");
    }
    let e = map_error(InvoiceError::Port(Error::new(
        ErrorCode::Internal,
        "db: toolaah:invoice_issued",
    )));
    assert_eq!(e, NetLinkError::InvoiceIssued);
    assert_eq!(e.code(), 2024);
    let e = map_error(InvoiceError::GuardTripped {
        rule: "invoice_issued".to_owned(),
    });
    assert_eq!(e, NetLinkError::InvoiceIssued);
    let busy = Error::new(ErrorCode::Busy, "lock timeout");
    assert_eq!(
        map_error(InvoiceError::Port(busy.clone())),
        NetLinkError::Invoice(InvoiceError::Port(busy))
    );
    let other = InvoiceError::GuardTripped {
        rule: "net_immut".to_owned(),
    };
    assert_eq!(map_error(other.clone()), NetLinkError::Invoice(other));
}

#[test]
fn net_invoice_link_line_errors_map() {
    let f = Fake::new();
    f.st().line_err = Some(StoreError::Unique);
    let err = bill(&f, &bill_req(2000, FIX_RATE)).unwrap_err();
    assert!(err.alert(), "23505 on ux_inv_line_net: {err:?}");

    let f = Fake::new();
    f.st().line_err = Some(StoreError::Raise {
        rule: "invoice_issued".to_owned(),
    });
    let err = bill(&f, &bill_req(2000, FIX_RATE)).unwrap_err();
    assert_eq!(err, NetLinkError::InvoiceIssued);
    assert_eq!(err.code(), 2024);
}

#[test]
fn net_invoice_link_note_seam_23505_is_alert() {
    let f = Fake::new();
    f.st().b2 = VecDeque::from([Some(invoice(true))]);
    f.st().note_err = Some("db: unique constraint \"ux_note_net_issued\"".to_owned());
    let err = bill(&f, &bill_req(2000, FIX_RATE)).unwrap_err();
    assert!(err.alert(), "{err:?}");
}
