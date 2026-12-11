//! Test support: std-only `block_on`, a `StubTx` that records `commit`, a fixed `Clock`, a fixed
//! token source, and recording in-memory fakes of `InvoiceStore`, `InvoiceLineStore`,
//! `InvoiceAdjust` and `TriggerCatalog`. The fakes log each step as `(table, mode)` by classifying
//! the `sql` constant the real store would run, so the log compares directly with a plan path.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_docs::invoice::{
    AdjustInput, INVOICE_BAR_CAP_RULE, IngestRequest, InvoiceAdjust, InvoiceError, InvoiceEvent,
    InvoiceHead, InvoiceLineInsert, InvoiceLineStore, InvoiceRow, InvoiceStatus, InvoiceStore,
    LksNotice, StoreError, TokenSource, TriggerCatalog, TxnPlan, sql,
};
use toolaah_ports::{Clock, Error, IstDate, Mono, Tx, UtcTime};

use crate::lint::{Mode, classify};

/// Drives a future to completion on the current thread with a no-op waker.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// Stub `Tx` that records whether `commit` was called; it does no IO.
pub struct StubTx {
    pub committed: Arc<AtomicBool>,
}

#[async_trait]
impl Tx for StubTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.committed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// A boxed stub `Tx` plus its commit flag.
pub fn stub_tx() -> (Box<dyn Tx>, Arc<AtomicBool>) {
    let committed = Arc::new(AtomicBool::new(false));
    let tx: Box<dyn Tx> = Box::new(StubTx {
        committed: Arc::clone(&committed),
    });
    (tx, committed)
}

/// Clock fixed at one IST date.
pub struct FixedClock(pub IstDate);

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        self.0
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(std::time::Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

pub fn date(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

/// Tokens `tok-1`, `tok-2`, ... in order.
#[derive(Default)]
pub struct SeqTokens(AtomicUsize);

impl TokenSource for SeqTokens {
    fn token(&self) -> String {
        format!("tok-{}", self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

/// `issued_at` of every seeded CURRENT row (issued before the test txn).
pub const ISSUED_BEFORE: i64 = 1_000;

/// One fake `invoice` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inv {
    pub id: i64,
    pub issuer_id: i64,
    pub invoice_no: String,
    pub fy: String,
    pub status: InvoiceStatus,
    pub is_current: bool,
    pub version: i32,
    pub party_id: Option<i64>,
    pub booking_id: Option<i64>,
    pub do_id: Option<i64>,
    pub chain_root_id: Option<i64>,
    pub supersedes_id: Option<i64>,
    pub superseded_by_id: Option<i64>,
    pub net_paise: i64,
    pub sheet_posted: bool,
    /// `invoice.issued_at` as the fake clock's tick; `None` until the R-6 issue CAS stamps it.
    pub issued_at: Option<i64>,
}

impl Inv {
    /// A RECEIVED row on party 7, booking 41.
    pub fn received(id: i64, no: &str) -> Inv {
        Inv {
            id,
            issuer_id: 1,
            invoice_no: no.to_owned(),
            fy: "2026-27".to_owned(),
            status: InvoiceStatus::Received,
            is_current: false,
            version: 1,
            party_id: Some(7),
            booking_id: Some(41),
            do_id: None,
            chain_root_id: None,
            supersedes_id: None,
            superseded_by_id: None,
            net_paise: 0,
            sheet_posted: false,
            issued_at: None,
        }
    }

    /// A CURRENT chain root on party 7, booking 41, version 2.
    pub fn current(id: i64, no: &str) -> Inv {
        Inv {
            status: InvoiceStatus::Current,
            is_current: true,
            version: 2,
            chain_root_id: Some(id),
            issued_at: Some(ISSUED_BEFORE),
            ..Inv::received(id, no)
        }
    }

    fn row(&self) -> InvoiceRow {
        InvoiceRow {
            id: self.id,
            status: self.status,
            version: self.version,
            invoice_no: self.invoice_no.clone(),
            booking_id: self.booking_id,
            chain_root_id: self.chain_root_id,
            supersedes_id: self.supersedes_id,
            net_paise: self.net_paise,
            sheet_posted: self.sheet_posted,
            do_id: self.do_id,
        }
    }
}

/// One fake `outbox` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxRow {
    pub kind: &'static str,
    pub idem_key: Option<String>,
    pub notice: Option<LksNotice>,
}

#[derive(Default)]
pub struct State {
    pub invoices: BTreeMap<i64, Inv>,
    pub next_id: i64,
    pub live_claims: HashSet<String>,
    pub locked_trades: Vec<i64>,
    /// `invoice_bind_prompt` rows `(token, old, new)`.
    pub prompts: Vec<(String, i64, i64)>,
    pub outbox: Vec<OutboxRow>,
    pub events: Vec<InvoiceEvent>,
    /// `invoice_adjust` rows `(id, old, new, delta)`, written by [`FakeAdjust`].
    pub adjusts: Vec<(i64, i64, i64, i64)>,
    pub adjust_inputs: Vec<AdjustInput>,
    /// `invoice_line` rows `(id, values)`.
    pub lines: Vec<(i64, InvoiceLineInsert)>,
    /// `invoice_bar` rows `(invoice_id, bar_no, weight)` (CR-082).
    pub bars: Vec<(i64, String, String)>,
    /// The fake `clock_timestamp()`: each issue CAS takes the next tick.
    pub clock: i64,
    /// The current ISSUED `do_number.rev` of each DO (`doc.id`), as `DO_CURRENT_REV` reads it
    /// (CR-104); a DO not in the map has no row.
    pub do_revs: BTreeMap<i64, i16>,
    /// Every statement run, in order.
    pub sql: Vec<&'static str>,
}

/// In-memory invoice tables with the DB rules the txns rely on: `UNIQUE(issuer_id, invoice_no,
/// fy)`, the live-key unique indexes on CURRENT rows (`uq_inv_live_do` on `do_id` alone, CR-082),
/// the R3-1 CHECK, the CAS guards (including the R-6 `issued_at IS NULL`), the `UNIQUE(old, new)` on
/// bind prompts and sheet-mirror rows, `ux_inv_line_net` (one line per `net_id`), and the
/// `invoice_bar` PK, issued guard and 128-row cap. Forced failures are injectable.
#[derive(Default)]
pub struct FakeStore {
    pub state: Mutex<State>,
    pub fail_first_cas: Option<StoreError>,
    pub fail_new_cas: Option<StoreError>,
}

impl FakeStore {
    pub fn seeded(rows: &[Inv]) -> FakeStore {
        let store = FakeStore::default();
        {
            let mut st = store.state();
            for r in rows {
                st.invoices.insert(r.id, r.clone());
                st.next_id = st.next_id.max(r.id);
            }
        }
        store
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn inv(&self, id: i64) -> Inv {
        self.state().invoices[&id].clone()
    }

    pub fn update_inv(&self, id: i64, f: impl FnOnce(&mut Inv)) {
        f(self.state().invoices.get_mut(&id).unwrap());
    }

    pub fn add_claim(&self, key: &str) {
        self.state().live_claims.insert(key.to_owned());
    }

    pub fn add_prompt(&self, token: &str, old: i64, new: i64) {
        self.state().prompts.push((token.to_owned(), old, new));
    }

    /// DO `do_id` issued at revision 0 (CR-104).
    pub fn seed_do(&self, do_id: i64) {
        self.state().do_revs.insert(do_id, 0);
    }

    /// A `-Rk` reissue of DO `do_id`: its current revision goes up by one (CR-104).
    pub fn reissue_do(&self, do_id: i64) {
        *self.state().do_revs.get_mut(&do_id).unwrap() += 1;
    }

    /// The `(table, mode)` log.
    pub fn log(&self) -> Vec<(String, Mode)> {
        self.state()
            .sql
            .iter()
            .filter_map(|s| classify(s).unwrap())
            .collect()
    }

    /// Insert and Update steps in the log.
    pub fn writes(&self) -> usize {
        self.log()
            .iter()
            .filter(|(_, m)| matches!(m, Mode::Insert | Mode::Update))
            .count()
    }

    pub fn outbox(&self) -> Vec<OutboxRow> {
        self.state().outbox.clone()
    }

    pub fn events(&self) -> Vec<InvoiceEvent> {
        self.state().events.clone()
    }

    pub fn lines(&self) -> Vec<(i64, InvoiceLineInsert)> {
        self.state().lines.clone()
    }

    pub fn bars(&self) -> Vec<(i64, String, String)> {
        self.state().bars.clone()
    }

    fn run(&self, sql: &'static str) {
        self.state().sql.push(sql);
    }

    fn head(st: &State, id: i64) -> Option<InvoiceHead> {
        st.invoices.get(&id).map(|r| InvoiceHead {
            id: r.id,
            booking_id: r.booking_id,
            invoice_no: r.invoice_no.clone(),
        })
    }

    /// Unique live keys and the R3-1 CHECK for `cand` becoming CURRENT.
    fn current_ok(st: &State, cand: &Inv) -> Result<(), StoreError> {
        if cand.party_id.is_none() || (cand.booking_id.is_none() && cand.do_id.is_none()) {
            return Err(StoreError::Check);
        }
        let clash = st.invoices.values().any(|o| {
            o.id != cand.id
                && o.is_current
                && ((o.party_id == cand.party_id
                    && ((cand.booking_id.is_some() && o.booking_id == cand.booking_id)
                        || o.chain_root_id == cand.chain_root_id))
                    || (cand.do_id.is_some() && o.do_id == cand.do_id))
        });
        if clash {
            return Err(StoreError::Unique);
        }
        Ok(())
    }
}

/// The plan path for `arm` as `(table, mode)`, without the unlocked reads; `linked = false`
/// drops the `trade` step (the txn takes it only when a booking is linked).
pub fn expected(plan: &TxnPlan, arm: &str, linked: bool) -> Vec<(String, Mode)> {
    plan.path(arm)
        .unwrap()
        .into_iter()
        .filter(|s| linked || *s != sql::TRADE_SHARE)
        .filter_map(|s| classify(s).unwrap())
        .collect()
}

pub fn step(table: &str, mode: Mode) -> (String, Mode) {
    (table.to_owned(), mode)
}

/// The `(bar_no, weight)` string pairs of a test payload's `bars`, in order. Test-only scan of the
/// fixed fixture shape `{"bar_no":"..","weight":".."}`; the real store casts in SQL.
fn payload_bars(payload: &str) -> Vec<(String, String)> {
    let field = |obj: &str, key: &str| {
        let tag = format!("\"{key}\":\"");
        obj.split_once(&tag)
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(v, _)| v.to_owned())
            .unwrap_or_default()
    };
    payload
        .split('{')
        .filter(|o| o.contains("\"bar_no\""))
        .map(|o| (field(o, "bar_no"), field(o, "weight")))
        .collect()
}

impl InvoiceStore for FakeStore {
    async fn read_invoices(
        &self,
        _tx: &mut Box<dyn Tx>,
        ids: &[i64],
    ) -> Result<Vec<InvoiceHead>, StoreError> {
        self.run(sql::INVOICE_READ);
        let st = self.state();
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        Ok(ids
            .iter()
            .filter_map(|id| FakeStore::head(&st, *id))
            .collect())
    }

    async fn lock_trades(&self, _tx: &mut Box<dyn Tx>, ids: &[i64]) -> Result<(), StoreError> {
        self.run(sql::TRADE_SHARE);
        self.state().locked_trades.extend_from_slice(ids);
        Ok(())
    }

    async fn insert_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        req: &IngestRequest,
        fy: &str,
    ) -> Result<i64, StoreError> {
        self.run(sql::INVOICE_INSERT);
        let mut st = self.state();
        if st
            .invoices
            .values()
            .any(|r| r.issuer_id == req.issuer_id && r.invoice_no == req.invoice_no && r.fy == fy)
        {
            return Err(StoreError::Unique);
        }
        st.next_id += 1;
        let id = st.next_id;
        st.invoices.insert(
            id,
            Inv {
                issuer_id: req.issuer_id,
                fy: fy.to_owned(),
                party_id: req.party_id,
                booking_id: req.booking_id,
                do_id: req.do_id,
                ..Inv::received(id, &req.invoice_no)
            },
        );
        Ok(id)
    }

    async fn insert_bars(
        &self,
        _tx: &mut Box<dyn Tx>,
        invoice_id: i64,
        payload: &str,
    ) -> Result<u64, StoreError> {
        self.run(sql::INVOICE_BAR_INSERT);
        let mut st = self.state();
        let mut rows = st.bars.clone();
        let mut added = 0;
        for (bar_no, weight) in payload_bars(payload) {
            if st
                .invoices
                .get(&invoice_id)
                .is_none_or(|r| r.issued_at.is_some())
            {
                return Err(StoreError::Raise {
                    rule: "invoice_issued".to_owned(),
                });
            }
            if rows.iter().filter(|r| r.0 == invoice_id).count() >= 128 {
                return Err(StoreError::Raise {
                    rule: INVOICE_BAR_CAP_RULE.to_owned(),
                });
            }
            if rows.iter().any(|r| r.0 == invoice_id && r.1 == bar_no) {
                return Err(StoreError::Unique);
            }
            rows.push((invoice_id, bar_no, weight));
            added += 1;
        }
        st.bars = rows;
        Ok(added)
    }

    async fn lock_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> Result<Option<InvoiceRow>, StoreError> {
        self.run(sql::INVOICE_LOCK_RECEIVED);
        let st = self.state();
        Ok(st
            .invoices
            .get(&id)
            .filter(|r| r.status == InvoiceStatus::Received)
            .map(Inv::row))
    }

    async fn savepoint_first_current(&self, _tx: &mut Box<dyn Tx>) -> Result<(), StoreError> {
        self.run(sql::SAVEPOINT_FIRST_CURRENT);
        Ok(())
    }

    async fn cas_first_current(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        self.run(sql::INVOICE_FIRST_CURRENT_CAS);
        if let Some(e) = &self.fail_first_cas {
            return Err(e.clone());
        }
        let mut st = self.state();
        let Some(row) = st.invoices.get(&id).cloned() else {
            return Ok(0);
        };
        if row.status != InvoiceStatus::Received
            || row.version != expected_version
            || row.issued_at.is_some()
        {
            return Ok(0);
        }
        st.clock += 1;
        let cand = Inv {
            status: InvoiceStatus::Current,
            is_current: true,
            chain_root_id: Some(id),
            version: row.version + 1,
            issued_at: Some(st.clock),
            ..row
        };
        FakeStore::current_ok(&st, &cand)?;
        st.invoices.insert(id, cand);
        Ok(1)
    }

    async fn rollback_first_current(&self, _tx: &mut Box<dyn Tx>) -> Result<(), StoreError> {
        self.run(sql::ROLLBACK_FIRST_CURRENT);
        Ok(())
    }

    async fn enqueue_lks(
        &self,
        _tx: &mut Box<dyn Tx>,
        notice: &LksNotice,
    ) -> Result<(), StoreError> {
        self.run(sql::OUTBOX_NOTIFY_LKS);
        self.state().outbox.push(OutboxRow {
            kind: "wa_reply",
            idem_key: None,
            notice: Some(notice.clone()),
        });
        Ok(())
    }

    async fn append_events(
        &self,
        _tx: &mut Box<dyn Tx>,
        events: &[InvoiceEvent],
    ) -> Result<(), StoreError> {
        self.run(sql::LEDGER_HEAD);
        self.state().events.extend_from_slice(events);
        Ok(())
    }

    async fn lock_msg_claim(&self, _tx: &mut Box<dyn Tx>, key: &str) -> Result<bool, StoreError> {
        self.run(sql::MSG_CLAIM_LOCK);
        Ok(self.state().live_claims.contains(key))
    }

    async fn lock_pair(
        &self,
        _tx: &mut Box<dyn Tx>,
        low: i64,
        high: i64,
    ) -> Result<Vec<InvoiceRow>, StoreError> {
        assert!(low < high, "lock_pair takes ids ascending");
        self.run(sql::INVOICE_LOCK_PAIR);
        let st = self.state();
        Ok([low, high]
            .iter()
            .filter_map(|id| st.invoices.get(id).map(Inv::row))
            .collect())
    }

    async fn do_current_rev(
        &self,
        _tx: &mut Box<dyn Tx>,
        do_id: i64,
    ) -> Result<Option<i16>, StoreError> {
        self.run(sql::DO_CURRENT_REV);
        Ok(self.state().do_revs.get(&do_id).copied())
    }

    async fn share_bind_prompt(
        &self,
        _tx: &mut Box<dyn Tx>,
        token: &str,
    ) -> Result<Option<(i64, i64)>, StoreError> {
        self.run(sql::BIND_PROMPT_SHARE);
        Ok(self
            .state()
            .prompts
            .iter()
            .find(|(t, _, _)| t == token)
            .map(|(_, o, n)| (*o, *n)))
    }

    async fn cas_supersede_old(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        self.run(sql::INVOICE_SUPERSEDE_OLD_CAS);
        let mut st = self.state();
        let Some(row) = st.invoices.get_mut(&old_id) else {
            return Ok(0);
        };
        if row.status != InvoiceStatus::Current || row.version != expected_version {
            return Ok(0);
        }
        row.status = InvoiceStatus::Superseded;
        row.is_current = false;
        row.superseded_by_id = Some(new_id);
        row.version += 1;
        Ok(1)
    }

    async fn cas_current_new(
        &self,
        _tx: &mut Box<dyn Tx>,
        new_id: i64,
        old_id: i64,
        chain_root_id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        self.run(sql::INVOICE_CURRENT_NEW_CAS);
        if let Some(e) = &self.fail_new_cas {
            return Err(e.clone());
        }
        let mut st = self.state();
        let Some(row) = st.invoices.get(&new_id).cloned() else {
            return Ok(0);
        };
        if row.status != InvoiceStatus::Received
            || row.version != expected_version
            || row.issued_at.is_some()
        {
            return Ok(0);
        }
        st.clock += 1;
        // CR-082: the new row inherits the old row's do_id (COALESCE in the CAS).
        let do_id = st.invoices.get(&old_id).and_then(|o| o.do_id).or(row.do_id);
        // T1 set-once: a do_id already on the new row never changes.
        if row.do_id.is_some() && do_id != row.do_id {
            return Err(StoreError::Raise {
                rule: "inv_transition".to_owned(),
            });
        }
        let cand = Inv {
            status: InvoiceStatus::Current,
            is_current: true,
            supersedes_id: Some(old_id),
            do_id,
            chain_root_id: Some(chain_root_id),
            version: row.version + 1,
            issued_at: Some(st.clock),
            ..row
        };
        FakeStore::current_ok(&st, &cand)?;
        st.invoices.insert(new_id, cand);
        Ok(1)
    }

    async fn share_settlements(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade_ids: &[i64],
    ) -> Result<(), StoreError> {
        self.run(sql::SETTLEMENT_SHARE);
        Ok(())
    }

    async fn enqueue_sheet_mirror(
        &self,
        _tx: &mut Box<dyn Tx>,
        idem_key: &str,
        _old_id: i64,
        _new_id: i64,
    ) -> Result<(), StoreError> {
        self.run(sql::OUTBOX_SHEET_MIRROR);
        let mut st = self.state();
        let dup = st
            .outbox
            .iter()
            .any(|r| r.kind == "invoice_sheet_mirror" && r.idem_key.as_deref() == Some(idem_key));
        if !dup {
            st.outbox.push(OutboxRow {
                kind: "invoice_sheet_mirror",
                idem_key: Some(idem_key.to_owned()),
                notice: None,
            });
        }
        Ok(())
    }

    async fn share_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> Result<Option<InvoiceRow>, StoreError> {
        self.run(sql::INVOICE_SHARE_RECEIVED);
        Ok(self
            .state()
            .invoices
            .get(&id)
            .filter(|r| r.status == InvoiceStatus::Received)
            .map(Inv::row))
    }

    async fn insert_bind_prompt(
        &self,
        _tx: &mut Box<dyn Tx>,
        token: &str,
        old_id: i64,
        new_id: i64,
    ) -> Result<Option<String>, StoreError> {
        self.run(sql::BIND_PROMPT_INSERT);
        let mut st = self.state();
        if st
            .prompts
            .iter()
            .any(|(_, o, n)| *o == old_id && *n == new_id)
        {
            return Ok(None);
        }
        st.prompts.push((token.to_owned(), old_id, new_id));
        Ok(Some(token.to_owned()))
    }

    async fn read_bind_token(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
    ) -> Result<Option<String>, StoreError> {
        self.run(sql::BIND_PROMPT_READ_TOKEN);
        Ok(self
            .state()
            .prompts
            .iter()
            .find(|(_, o, n)| *o == old_id && *n == new_id)
            .map(|(t, _, _)| t.clone()))
    }
}

impl InvoiceLineStore for FakeStore {
    async fn insert_invoice_line(
        &self,
        _tx: &mut Box<dyn Tx>,
        line: &InvoiceLineInsert,
    ) -> Result<i64, StoreError> {
        self.run(sql::INVOICE_LINE_INSERT);
        let mut st = self.state();
        if line.net_id.is_some() && st.lines.iter().any(|(_, l)| l.net_id == line.net_id) {
            return Err(StoreError::Unique);
        }
        let id = 9_000 + i64::try_from(st.lines.len()).unwrap() + 1;
        st.lines.push((id, *line));
        Ok(id)
    }
}

/// Fake DN adjust step: logs its statements into the store's log and keeps `invoice_adjust` rows
/// in the store's state (the toolaah-notes step itself is tested in that crate).
pub struct FakeAdjust<'a>(pub &'a FakeStore);

impl InvoiceAdjust for FakeAdjust<'_> {
    async fn adjust(
        &self,
        _tx: &mut Box<dyn Tx>,
        input: &AdjustInput,
    ) -> Result<i64, InvoiceError> {
        let store = self.0;
        store.run(sql::ADJUST_READ);
        let mut st = store.state();
        st.adjust_inputs.push(input.clone());
        let key = (input.old_invoice_id, input.new_invoice_id);
        if let Some(row) = st.adjusts.iter().find(|r| (r.1, r.2) == key) {
            return Ok(row.0);
        }
        st.sql
            .extend([sql::NOTE_LOCK_BY_REF, sql::NOTE_ADJUST, sql::ADJUST_INSERT]);
        let id = 900 + i64::try_from(st.adjusts.len()).unwrap();
        let delta = input.new_net_paise - input.old_net_paise;
        st.adjusts.push((id, key.0, key.1, delta));
        Ok(id)
    }

    async fn existing(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> Result<Option<i64>, InvoiceError> {
        let store = self.0;
        store.run(sql::ADJUST_READ);
        Ok(store
            .state()
            .adjusts
            .iter()
            .find(|r| (r.1, r.2) == (old_invoice_id, new_invoice_id))
            .map(|r| r.0))
    }
}

/// Fake `pg_trigger` rows.
pub struct FakeCatalog(pub Vec<(String, char)>);

impl TriggerCatalog for FakeCatalog {
    async fn triggers(
        &self,
        _tx: &mut Box<dyn Tx>,
        names: &[&'static str],
    ) -> Result<Vec<(String, char)>, StoreError> {
        Ok(self
            .0
            .iter()
            .filter(|(n, _)| names.contains(&n.as_str()))
            .cloned()
            .collect())
    }
}
