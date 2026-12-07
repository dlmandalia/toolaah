//! U1.35 M16 `issue` tests: `DoIssuer` against hand-written fakes (AT-FR-25-a, AT-FR-94-a, AT-FR-99-a, AT-FR-100-a;
//! CR-094 pack re-checks; CR-095 replay and DO number digits).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_100;
mod at_fr_25;
mod at_fr_94;
mod at_fr_99;
mod cr094;
mod cr095;
mod errors;
mod port;
mod snapshot;

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_do::checks::{Allotment, DoFacts, LinkedInvoice, LogisticsFirmId, Totals, TradeFacts};
use toolaah_do::issue::{
    DO_NUMBER_DEFAULT_FORMAT_KEY, DoIssuer, DoStore, IssuedDo, NewDo, NumberState, PackTxn,
    Reissue, TradeTerms,
};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DocRef, DocState, Error, ErrorCode,
    Setting, Settings, Source, WriteCtx,
};
use toolaah_types::{BarId, DocId, IssuerId, Money, PartyId, Qty, TradeId, VaultId, Version};

/// Runs a future that never waits; the fakes are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const VAULT: VaultId = VaultId::new(5);

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

pub fn t(id: i64) -> TradeId {
    TradeId::new(id)
}

/// A pack request for `ids` with a matching collector and authority letter, so rule 9 passes.
pub fn body(ids: Vec<TradeId>) -> DoCreate {
    DoCreate::new(ids, VAULT).with_collector(
        Some(Collector::new(
            "Ramesh Kumar".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
        )),
        Some(AuthorityLetter::new(
            "Ramesh Kumar".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
            "AL-1".to_owned(),
        )),
    )
}

/// One stored `doc_version` row.
#[derive(Clone, Debug)]
pub struct Ver {
    pub snapshot: String,
    pub state: DocState,
    pub supersedes: Option<i32>,
}

/// One stored DO `doc` row with its versions.
#[derive(Clone, Debug)]
pub struct Doc {
    pub id: DocId,
    pub trades: Vec<TradeId>,
    pub base: String,
    pub revision: u32,
    pub number: String,
    pub versions: Vec<Ver>,
}

#[derive(Default)]
pub struct State {
    pub terms: HashMap<TradeId, TradeTerms>,
    /// Invoice number keyed by the first trade id the logic passes.
    pub invoices: HashMap<TradeId, String>,
    pub numbers: HashMap<String, NumberState>,
    pub docs: Vec<Doc>,
    /// What `PackTxn::facts` returns; `None` gives facts that pass every check (see `facts`).
    pub facts: Option<DoFacts>,
    /// What `PackTxn::replay` returns (CR-095).
    pub replay: Option<DocRef>,
    pub calls: Vec<&'static str>,
    pub writes: usize,
    /// The next call to this operation fails with this error.
    pub fail: Option<(&'static str, Error)>,
}

/// In-memory store: records every call, counts writes, terms can be changed.
#[derive(Clone, Default)]
pub struct FakeStore {
    pub state: Arc<Mutex<State>>,
}

impl FakeStore {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn enter(&self, op: &'static str) -> Result<MutexGuard<'_, State>, Error> {
        let mut s = self.lock();
        s.calls.push(op);
        if s.fail.as_ref().is_some_and(|(o, _)| *o == op) {
            return Err(s.fail.take().unwrap().1);
        }
        Ok(s)
    }

    pub fn terms(id: i64, tag: &str) -> TradeTerms {
        TradeTerms {
            rates: format!("rates-{id}-{tag}"),
            formula: format!("formula-{id}-{tag}"),
            tax_config: format!("tax-{id}-{tag}"),
        }
    }

    /// Adds a trade with terms tagged `v1` and its linked invoice number.
    pub fn trade(&self, id: i64, invoice: &str) {
        let mut s = self.lock();
        s.terms.insert(t(id), FakeStore::terms(id, "v1"));
        s.invoices.insert(t(id), invoice.to_string());
    }

    pub fn doc(&self, id: DocId) -> Doc {
        self.lock()
            .docs
            .iter()
            .find(|d| d.id == id)
            .unwrap()
            .clone()
    }

    pub fn writes(&self) -> usize {
        self.lock().writes
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.lock().calls.clone()
    }

    pub fn number(&self, n: &str) -> Option<NumberState> {
        self.lock().numbers.get(n).copied()
    }

    /// Clears the call log and write count.
    pub fn reset(&self) {
        let mut s = self.lock();
        s.calls.clear();
        s.writes = 0;
    }
}

/// Facts that pass every check: one fact per requested trade that has terms, one allotted bar,
/// and a linked invoice with that bar when the first trade has an invoice number.
fn passing_facts(s: &State, trade_ids: &[TradeId]) -> DoFacts {
    let trades = trade_ids
        .iter()
        .filter(|id| s.terms.contains_key(id))
        .map(|id| {
            TradeFacts::new(
                *id,
                true,
                IssuerId::new(1),
                PartyId::new(1),
                LogisticsFirmId::new(1),
            )
        })
        .collect();
    let bars = vec![BarId::new(1)];
    let qty = Qty::from_e4(1);
    let invoice = trade_ids
        .first()
        .filter(|id| s.invoices.contains_key(id))
        .map(|_| {
            LinkedInvoice::new(
                "linked".to_owned(),
                bars.clone(),
                Totals::new(qty, Money::from_paise(0)),
            )
        });
    DoFacts::new(
        trades,
        Some(Allotment::new(bars, qty, None)),
        invoice,
        None,
        None,
    )
}

/// The fake pack txn: records its calls in the store's log; `insert` is the one write.
pub struct FakePack {
    store: FakeStore,
}

impl PackTxn for FakePack {
    async fn facts(&mut self, trade_ids: &[TradeId], _vault_id: VaultId) -> Result<DoFacts, Error> {
        let s = self.store.enter("facts")?;
        Ok(s.facts
            .clone()
            .unwrap_or_else(|| passing_facts(&s, trade_ids)))
    }

    async fn replay(&mut self, _trade_ids: &[TradeId]) -> Result<Option<DocRef>, Error> {
        let s = self.store.enter("replay")?;
        Ok(s.replay)
    }

    async fn invoice_no(&mut self, trade_ids: &[TradeId]) -> Result<Option<String>, Error> {
        let s = self.store.enter("invoice_no")?;
        Ok(trade_ids.first().and_then(|id| s.invoices.get(id).cloned()))
    }

    async fn trade_terms(&mut self, trade_id: TradeId) -> Result<Option<TradeTerms>, Error> {
        let s = self.store.enter("trade_terms")?;
        Ok(s.terms.get(&trade_id).cloned())
    }

    async fn number_state(&mut self, number: &str) -> Result<Option<NumberState>, Error> {
        let s = self.store.enter("number_state")?;
        Ok(s.numbers.get(number).copied())
    }

    async fn insert(self, _ctx: &WriteCtx, new: NewDo) -> Result<DocRef, Error> {
        let mut s = self.store.enter("insert")?;
        Ok(record_insert(&mut s, new))
    }
}

/// Stores `new` as a DO at version 1 with its number ISSUED.
fn record_insert(s: &mut State, new: NewDo) -> DocRef {
    assert_eq!(new.vault_id, VAULT);
    s.writes += 1;
    let id = DocId::new(i64::try_from(s.docs.len()).unwrap() + 1);
    s.numbers.insert(new.number.clone(), NumberState::Issued);
    s.docs.push(Doc {
        id,
        trades: new.trade_ids,
        base: new.base_number,
        revision: 0,
        number: new.number,
        versions: vec![Ver {
            snapshot: new.snapshot,
            state: DocState::Issued,
            supersedes: None,
        }],
    });
    DocRef::new(id, Version::INITIAL)
}

fn current_ver(d: &Doc) -> Version {
    Version::new(i32::try_from(d.versions.len()).unwrap())
}

impl DoStore for FakeStore {
    type Pack = FakePack;

    async fn open_pack(&self, _trade_ids: &[TradeId]) -> Result<FakePack, Error> {
        drop(self.enter("open_pack")?);
        Ok(FakePack {
            store: self.clone(),
        })
    }

    async fn trade_terms(&self, trade_id: TradeId) -> Result<Option<TradeTerms>, Error> {
        let s = self.enter("trade_terms")?;
        Ok(s.terms.get(&trade_id).cloned())
    }

    async fn invoice_no(&self, trade_ids: &[TradeId]) -> Result<Option<String>, Error> {
        let s = self.enter("invoice_no")?;
        Ok(trade_ids.first().and_then(|id| s.invoices.get(id).cloned()))
    }

    async fn number_state(&self, _doc: DocId, number: &str) -> Result<Option<NumberState>, Error> {
        let s = self.enter("number_state")?;
        Ok(s.numbers.get(number).copied())
    }

    async fn current_do(&self, id: DocId) -> Result<Option<IssuedDo>, Error> {
        let s = self.enter("current_do")?;
        Ok(s.docs.iter().find(|d| d.id == id).map(|d| IssuedDo {
            doc: DocRef::new(d.id, current_ver(d)),
            base_number: d.base.clone(),
            revision: d.revision,
            snapshot: d.versions.last().unwrap().snapshot.clone(),
        }))
    }

    async fn issued_do_for_trade(&self, trade_id: TradeId) -> Result<Option<DocRef>, Error> {
        let s = self.enter("issued_do_for_trade")?;
        Ok(s.docs
            .iter()
            .find(|d| d.trades.contains(&trade_id))
            .map(|d| DocRef::new(d.id, current_ver(d))))
    }

    async fn insert_do(&self, _ctx: &WriteCtx, new: NewDo) -> Result<DocRef, Error> {
        let mut s = self.enter("insert_do")?;
        Ok(record_insert(&mut s, new))
    }

    async fn reissue_do(&self, _ctx: &WriteCtx, re: Reissue) -> Result<DocRef, Error> {
        let mut s = self.enter("reissue_do")?;
        s.writes += 1;
        s.numbers.insert(re.burned, NumberState::Burned);
        s.numbers.insert(re.number.clone(), NumberState::Issued);
        let d = s.docs.iter_mut().find(|d| d.id == re.doc.id).unwrap();
        assert_eq!(d.base, re.base_number);
        let old = current_ver(d).get();
        d.versions.last_mut().unwrap().state = DocState::Superseded;
        d.versions.push(Ver {
            snapshot: re.snapshot,
            state: DocState::Issued,
            supersedes: Some(old),
        });
        d.revision = re.revision;
        d.number = re.number;
        Ok(DocRef::new(d.id, current_ver(d)))
    }
}

#[derive(Default)]
pub struct SettingsState {
    pub values: HashMap<String, String>,
    pub gets: Vec<String>,
    /// Every `get` fails with this error while set.
    pub fail: Option<Error>,
}

/// Settings whose values can be changed; records every key read.
#[derive(Clone, Default)]
pub struct FakeSettings {
    pub state: Arc<Mutex<SettingsState>>,
}

impl FakeSettings {
    pub fn lock(&self) -> MutexGuard<'_, SettingsState> {
        self.state.lock().unwrap()
    }

    /// Stores `value` as the JSON text of one string.
    pub fn put(&self, key: &str, value: &str) {
        block_on(self.set(&ctx(), key, Version::INITIAL, format!("\"{value}\""))).unwrap();
    }

    pub fn gets(&self) -> Vec<String> {
        self.lock().gets.clone()
    }
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        let mut s = self.lock();
        s.gets.push(key.to_string());
        if let Some(e) = &s.fail {
            return Err(e.clone());
        }
        s.values
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, v.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, key.to_string()))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        self.lock().values.insert(key.to_string(), value.clone());
        Ok(Setting::new(key, expected.next().unwrap(), value))
    }
}

pub type Issuer = DoIssuer<FakeStore, FakeSettings>;

/// A logic type over empty fakes, with the default format seeded as `{inv_no}`.
pub fn world() -> (Issuer, FakeStore, FakeSettings) {
    let store = FakeStore::default();
    let settings = FakeSettings::default();
    settings.put(DO_NUMBER_DEFAULT_FORMAT_KEY, "{inv_no}");
    let issuer = DoIssuer::new(store.clone(), settings.clone());
    (issuer, store, settings)
}

/// Asserts `err` has `code` and the store recorded no write.
pub fn assert_zero(store: &FakeStore, err: &Error, code: ErrorCode) {
    assert_eq!(err.code, code, "{err:?}");
    assert_eq!(store.writes(), 0, "{err:?}");
}
