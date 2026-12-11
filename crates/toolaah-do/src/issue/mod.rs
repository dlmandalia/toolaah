#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
//! U1.35 M16 DO issue: issue a DO, freeze its terms, number it and burn on edit
//! (03-hld-modules §2 M16; 02-prd FR-25, FR-94, FR-99, FR-100).
//!
//! `DoIssuer::pack` has the `DoService::pack` shape, so the integrator's `impl DoService` delegates in
//! one line. `DoIssuer::reissue` is the edit, and `DoIssuer::ensure_issued_do` is the "this delivery
//! has a DO" check. Approval (U1.36) is not called from here.
//!
//! **Pack re-checks** (CR-094, ADR-030). `pack` opens one [`PackTxn`] through
//! [`DoStore::open_pack`], which locks the DO's trades first. On that txn it reads the DO check
//! facts, sets the collectors from the request (`checks::set_request_collectors`) and runs the same
//! `checks::evaluate` as `DoService::checks`: a failing rule returns that `BLOCKED_DO` unchanged and
//! nothing is written. A warning does not block. Only then does it read the invoice number and every
//! trade's terms on the same txn, build the snapshot, check the number is free and call the
//! consuming [`PackTxn::insert`]. So no fact the checks or the snapshot use is read outside the
//! trade lock.
//!
//! **Replay** (CR-095, ADR-030). After the checks pass and before the invoice number is read,
//! `pack` asks [`PackTxn::replay`] for the issued DO already covering exactly these trades through
//! the linked invoice's `do_id`. When there is one, `pack` returns its `DocRef` and drops the txn:
//! no new number, no write, no event and no conflict alert. A different DO on the invoice still
//! takes the conflict path of `invoice_no`.
//!
//! **Numbers.** By default the DO number comes from the linked invoice number. The format is read at
//! each `pack` through `Settings::get`: the custom key [`DO_NUMBER_FORMAT_KEY`] first, then the
//! default key [`DO_NUMBER_DEFAULT_FORMAT_KEY`] (seeded with [`DEFAULT_DO_NUMBER_FORMAT`]); there is
//! no hard-coded fallback. The value is one JSON string. In it, `{inv_no}` is the value of the
//! trailing run of ASCII digits of the invoice number, leading zeros stripped (CR-095:
//! `GST/26-27/77` -> `77`, `INV/0045` -> `45`), `{inv}` is the whole invoice number, and all other
//! text is literal. Under `{inv_no}`, an invoice number with no trailing digit, an all-zero run or a
//! value above `i32::MAX` is `VALIDATION` on field `invoice.no` (rule `invoice_no_digits`) and
//! nothing is written. The snapshot keeps the raw invoice number. An edit burns the current number
//! and gives the base plus the next suffix (`77` -> `77-R1` -> `77-R2`). The suffix only goes up;
//! burned numbers and the base are never handed out again. A number already issued or burned is
//! `SeriesConflict`; another number is never picked instead.
//!
//! **Snapshot.** At issue the rates, formula and tax config of every trade are copied by value into
//! compact JSON text with a fixed key order, trades sorted by id. Later config changes do not touch
//! it, and an edit copies it byte-for-byte. The number is not in the snapshot.
//!
//! **Store.** Facts and writes go through the injected [`DoStore`]. The integrator wires it to
//! Postgres with one txn per write, locking doc -> doc_version -> series in the F8 order of
//! `04-lld/01-budgets-common.md`. Every check and read runs before the one write call, so an error
//! writes nothing.
//!
//! **Collector** (CR-086, ADR-026). `pack` copies the request's `authority_letter` into
//! [`NewDo::collector`] unchanged; the store writes it as the DO's one `do_collector` row in the
//! same txn. Rule 9 runs inside pack with the other checks (above). The snapshot never holds the
//! collector. [`DoCollector`] is the read shape, shown only as the name, `****` and the last 4.
//!
//! **Missing contracts**, recorded for `defects.md` (written by the sweep unit, not here): the DO's
//! linked invoice number, the
//! `do_number` table with its burned state (`03-hld-channels.md` §4, ADR-016), and the DO number
//! Settings keys in `contracts/schemas/settings.schema.json`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, DoCreate, DocRef, Error, ErrorCode, FieldErr, Settings, WriteCtx,
};
use toolaah_types::{DocId, TradeId, VaultId, Version};

use crate::checks::{DoFacts, evaluate, set_request_collectors};

/// Settings key of the custom DO number format (FR-100).
pub const DO_NUMBER_FORMAT_KEY: &str = "do.number.format";
/// Settings key of the default DO number format (FR-100).
pub const DO_NUMBER_DEFAULT_FORMAT_KEY: &str = "do.number.default_format";
/// The value the Settings seed writes under [`DO_NUMBER_DEFAULT_FORMAT_KEY`] (FR-100).
pub const DEFAULT_DO_NUMBER_FORMAT: &str = "{inv_no}";

/// The rates, formula and tax config that apply to a trade, as opaque text copied by value (FR-94).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeTerms {
    /// Rates text.
    pub rates: String,
    /// Formula text.
    pub formula: String,
    /// Tax config text.
    pub tax_config: String,
}

/// State of a DO number in its series (FR-99).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberState {
    /// On a live DO version.
    Issued,
    /// Replaced by an edit; never reused.
    Burned,
}

/// A DO's current issued version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedDo {
    /// The doc and its current version.
    pub doc: DocRef,
    /// Number given at issue, before any suffix.
    pub base_number: String,
    /// 0 for the base number, k for `{base}-Rk`.
    pub revision: u32,
    /// Snapshot of the current version.
    pub snapshot: String,
}

/// A DO to insert: `doc` kind DO, version 1 ISSUED.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDo {
    /// Vault the DO goes to.
    pub vault_id: VaultId,
    /// Trades on the DO, ascending.
    pub trade_ids: Vec<TradeId>,
    /// Number from the invoice number and format.
    pub base_number: String,
    /// Number recorded ISSUED; equals `base_number` at revision 0.
    pub number: String,
    /// Frozen terms.
    pub snapshot: String,
    /// The request's authority letter, stored as the DO's collector (CR-086).
    pub collector: Option<AuthorityLetter>,
}

/// A DO's stored collector (CR-086): holds only the last 4 Aadhaar digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoCollector {
    /// Collector name from the authority letter.
    pub name: String,
    /// Last 4 Aadhaar digits.
    pub aadhaar_last4: AadhaarLast4,
    /// The authority letter's reference.
    pub letter_ref: String,
}

impl DoCollector {
    /// `<name> ****<last4>`, the only form a DO shows.
    pub fn display(&self) -> String {
        format!("{} {}", self.name, self.aadhaar_last4.masked())
    }
}

/// An edit to write: supersede the current version and burn its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reissue {
    /// The doc and the version being superseded.
    pub doc: DocRef,
    /// The replaced number, recorded BURNED.
    pub burned: String,
    /// Number given at issue, before any suffix.
    pub base_number: String,
    /// The new revision.
    pub revision: u32,
    /// The new number `{base}-R{revision}`, recorded ISSUED and set on `doc.number`.
    pub number: String,
    /// Snapshot of the new version, copied from the current one.
    pub snapshot: String,
}

/// The pack txn (CR-094): opened by [`DoStore::open_pack`] with the DO's trades already locked.
/// Every read runs on that txn; [`PackTxn::insert`] writes, appends the `do_packed` event and
/// commits it. Dropping it without `insert` writes nothing. Implementations may write each method
/// as a plain `async fn`.
pub trait PackTxn: Send {
    /// The DO check facts for `trade_ids` (request order) delivered from `vault_id`.
    fn facts(
        &mut self,
        trade_ids: &[TradeId],
        vault_id: VaultId,
    ) -> impl Future<Output = Result<DoFacts, Error>> + Send;
    /// The issued DO that the linked invoice's `do_id` names when it covers exactly `trade_ids`
    /// (CR-095 replay); `None` otherwise. Reads only, no row locks.
    fn replay(
        &mut self,
        trade_ids: &[TradeId],
    ) -> impl Future<Output = Result<Option<DocRef>, Error>> + Send;
    /// The linked invoice number for the DO's trades.
    fn invoice_no(
        &mut self,
        trade_ids: &[TradeId],
    ) -> impl Future<Output = Result<Option<String>, Error>> + Send;
    /// The rates, formula and tax config that apply to the trade now.
    fn trade_terms(
        &mut self,
        trade_id: TradeId,
    ) -> impl Future<Output = Result<Option<TradeTerms>, Error>> + Send;
    /// Whether a number is already issued or burned in the new DO's series: the series of the
    /// locked trades' linked invoice issuer and the FY of the pack day (CR-103).
    fn number_state(
        &mut self,
        number: &str,
    ) -> impl Future<Output = Result<Option<NumberState>, Error>> + Send;
    /// Creates the DO as [`DoStore::insert_do`] does, appends one `do_packed` event carrying `ctx`
    /// and commits, all on this txn.
    fn insert(
        self,
        ctx: &WriteCtx,
        new: NewDo,
    ) -> impl Future<Output = Result<DocRef, Error>> + Send;
}

/// Facts and writes for DO issue; the integrator implements it over Postgres.
///
/// A real store maps a unique-key clash on a number to `SeriesConflict`. Number uniqueness is
/// checked within the DO's series (issuer/FY, `03-hld-channels.md` §4): the linked invoice's issuer
/// and the pack day's FY, kept by every `-Rk` reissue (CR-103).
/// There is no operation that un-burns, deletes or reuses a number. Implementations may write
/// each method as a plain `async fn`.
pub trait DoStore: Send + Sync {
    /// The pack txn type.
    type Pack: PackTxn;
    /// Opens the pack txn and locks the DO's trades (ascending, distinct) before anything else.
    fn open_pack(
        &self,
        trade_ids: &[TradeId],
    ) -> impl Future<Output = Result<Self::Pack, Error>> + Send;
    /// The rates, formula and tax config that apply to the trade now.
    fn trade_terms(
        &self,
        trade_id: TradeId,
    ) -> impl Future<Output = Result<Option<TradeTerms>, Error>> + Send;
    /// The linked invoice number for the DO's trades.
    fn invoice_no(
        &self,
        trade_ids: &[TradeId],
    ) -> impl Future<Output = Result<Option<String>, Error>> + Send;
    /// Whether a number is already issued or burned in the series of `doc`'s current issued
    /// number (CR-103); `None` when `doc` has none.
    fn number_state(
        &self,
        doc: DocId,
        number: &str,
    ) -> impl Future<Output = Result<Option<NumberState>, Error>> + Send;
    /// The DO's current issued version.
    fn current_do(&self, id: DocId)
    -> impl Future<Output = Result<Option<IssuedDo>, Error>> + Send;
    /// The issued DO that covers a trade.
    fn issued_do_for_trade(
        &self,
        trade_id: TradeId,
    ) -> impl Future<Output = Result<Option<DocRef>, Error>> + Send;
    /// Atomically creates the DO, version 1 ISSUED with the snapshot, and records the number ISSUED.
    /// The bare write: it runs no check and appends no event; `pack` goes through [`PackTxn`].
    fn insert_do(
        &self,
        ctx: &WriteCtx,
        new: NewDo,
    ) -> impl Future<Output = Result<DocRef, Error>> + Send;
    /// Atomically marks the current version SUPERSEDED, records `burned` BURNED, inserts version N+1
    /// ISSUED with the snapshot and `supersedes_ver`, records `number` ISSUED and sets `doc.number`,
    /// and appends one `do_reissued` event carrying `ctx` in the same txn (CR-094).
    fn reissue_do(
        &self,
        ctx: &WriteCtx,
        re: Reissue,
    ) -> impl Future<Output = Result<DocRef, Error>> + Send;
}

/// DO issue logic over a store and Settings.
pub struct DoIssuer<S, C> {
    store: S,
    settings: C,
}

impl<S: DoStore, C: Settings> DoIssuer<S, C> {
    /// Builds the logic over an injected store and Settings.
    pub fn new(store: S, settings: C) -> DoIssuer<S, C> {
        DoIssuer { store, settings }
    }

    /// Issues a DO: re-runs the DO checks on the pack txn after the trade lock (CR-094), returns
    /// the issued DO a repeat of the same trades already made (CR-095), else numbers it from the
    /// invoice number and freezes its terms in the snapshot (FR-94, FR-100).
    pub async fn pack(&self, ctx: &WriteCtx, body: DoCreate) -> Result<DocRef, Error> {
        let mut trade_ids = body.trade_ids.clone();
        if trade_ids.is_empty() {
            return Err(validation("trade_ids is empty"));
        }
        trade_ids.sort_unstable();
        let count = trade_ids.len();
        trade_ids.dedup();
        if trade_ids.len() != count {
            return Err(validation("trade_ids has a duplicate"));
        }
        let format = self.format()?;
        let mut txn = self.store.open_pack(&trade_ids).await?;
        let mut facts = txn.facts(&body.trade_ids, body.vault_id).await?;
        set_request_collectors(&mut facts, &body);
        evaluate(&body, &facts)?;
        if let Some(doc) = txn.replay(&trade_ids).await? {
            return Ok(doc);
        }
        let invoice = txn
            .invoice_no(&trade_ids)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::BlockedDo, "DO has no linked invoice number"))?;
        let base = apply_format(&format, &invoice)?;
        let mut terms = Vec::with_capacity(trade_ids.len());
        for id in &trade_ids {
            let t = txn.trade_terms(*id).await?.ok_or_else(|| {
                Error::new(ErrorCode::NotFound, format!("trade {} not found", id.get()))
            })?;
            terms.push((*id, t));
        }
        let snapshot = snapshot(body.vault_id, &invoice, &terms);
        if txn.number_state(&base).await?.is_some() {
            return Err(used(&base));
        }
        let new = NewDo {
            vault_id: body.vault_id,
            trade_ids,
            number: base.clone(),
            base_number: base,
            snapshot,
            collector: body.authority_letter,
        };
        txn.insert(ctx, new).await
    }

    /// Edits a DO: burns its number and gives the next `-Rk` suffix; the snapshot is copied (FR-99).
    pub async fn reissue(
        &self,
        ctx: &WriteCtx,
        id: DocId,
        expected: Version,
    ) -> Result<DocRef, Error> {
        let cur =
            self.store.current_do(id).await?.ok_or_else(|| {
                Error::new(ErrorCode::NotFound, format!("DO {} not found", id.get()))
            })?;
        if cur.doc.version != expected {
            return Err(Error::new(
                ErrorCode::VersionStale,
                format!(
                    "DO {} is at version {}, not {}",
                    id.get(),
                    cur.doc.version.get(),
                    expected.get()
                ),
            ));
        }
        let revision = cur
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "DO revision overflow"))?;
        let burned = if cur.revision == 0 {
            cur.base_number.clone()
        } else {
            format!("{}-R{}", cur.base_number, cur.revision)
        };
        let number = format!("{}-R{revision}", cur.base_number);
        self.check_free(cur.doc.id, &number).await?;
        let re = Reissue {
            doc: cur.doc,
            burned,
            base_number: cur.base_number,
            revision,
            number,
            snapshot: cur.snapshot,
        };
        self.store.reissue_do(ctx, re).await
    }

    /// The issued DO covering a trade, or `BlockedDo` (FR-25).
    pub async fn ensure_issued_do(&self, trade_id: TradeId) -> Result<DocRef, Error> {
        self.store
            .issued_do_for_trade(trade_id)
            .await?
            .ok_or_else(|| {
                Error::new(
                    ErrorCode::BlockedDo,
                    format!("trade {} has no issued DO", trade_id.get()),
                )
            })
    }

    /// The format text: custom key, else default key; never a hard-coded value.
    fn format(&self) -> Result<String, Error> {
        let setting = match self.settings.get(DO_NUMBER_FORMAT_KEY) {
            Ok(s) => s,
            Err(e) if e.code == ErrorCode::NotFound => {
                self.settings.get(DO_NUMBER_DEFAULT_FORMAT_KEY)?
            }
            Err(e) => return Err(e),
        };
        let inner = setting
            .value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .filter(|v| !v.contains(['"', '\\']))
            .ok_or_else(|| validation("DO number format is not one plain JSON string"))?;
        Ok(inner.to_string())
    }

    /// `SeriesConflict` if the number is already issued or burned in `doc`'s series.
    async fn check_free(&self, doc: DocId, number: &str) -> Result<(), Error> {
        match self.store.number_state(doc, number).await? {
            Some(_) => Err(used(number)),
            None => Ok(()),
        }
    }
}

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// `SeriesConflict`: the number is already issued or burned.
fn used(number: &str) -> Error {
    Error::new(
        ErrorCode::SeriesConflict,
        format!("DO number {number} is already used"),
    )
}

/// Field path and rule of an invoice number that gives no DO number under `{inv_no}` (CR-095).
const INVOICE_NO_PATH: &str = "invoice.no";
const INVOICE_NO_DIGITS: &str = "invoice_no_digits";

/// `VALIDATION` on field `invoice.no`, rule `invoice_no_digits`.
fn invoice_no_error(detail: &'static str) -> Error {
    let mut e = validation(detail);
    e.fields
        .push(FieldErr::new(INVOICE_NO_PATH, INVOICE_NO_DIGITS));
    e
}

/// `{inv_no}`: the trailing ASCII digits of the invoice number as a value, leading zeros
/// stripped; it must be 1..=`i32::MAX`.
fn inv_no(invoice: &str) -> Result<i32, Error> {
    let digits = invoice
        .get(invoice.trim_end_matches(|c: char| c.is_ascii_digit()).len()..)
        .unwrap_or_default();
    if digits.is_empty() {
        return Err(invoice_no_error("invoice number does not end in a digit"));
    }
    let value = digits.trim_start_matches('0');
    if value.is_empty() {
        return Err(invoice_no_error(
            "invoice number's trailing digits are zero",
        ));
    }
    value
        .parse::<i32>()
        .map_err(|_| invoice_no_error("invoice number's trailing digits do not fit a DO number"))
}

/// Applies a format to an invoice number: `{inv_no}` trailing digits as a value, `{inv}` whole,
/// rest literal.
fn apply_format(format: &str, invoice: &str) -> Result<String, Error> {
    let bad = || validation("DO number format is invalid");
    let mut out = String::new();
    let mut placeholder = false;
    let mut rest = format;
    while let Some((lit, tail)) = rest.split_once('{') {
        if lit.contains('}') {
            return Err(bad());
        }
        out.push_str(lit);
        let (token, after) = tail.split_once('}').ok_or_else(bad)?;
        match token {
            "inv_no" => out.push_str(&inv_no(invoice)?.to_string()),
            "inv" => out.push_str(invoice),
            _ => return Err(bad()),
        }
        placeholder = true;
        rest = after;
    }
    if !placeholder || rest.contains('}') {
        return Err(bad());
    }
    out.push_str(rest);
    if out.is_empty() {
        return Err(validation("DO number is empty"));
    }
    Ok(out)
}

/// Compact JSON snapshot with a fixed key order; `terms` is sorted by trade id (FR-94).
fn snapshot(vault_id: VaultId, invoice: &str, terms: &[(TradeId, TradeTerms)]) -> String {
    let mut s = String::from("{\"kind\":\"DO\",\"vault_id\":");
    s.push_str(&vault_id.get().to_string());
    s.push_str(",\"invoice_no\":");
    push_json_str(&mut s, invoice);
    s.push_str(",\"trades\":[");
    for (i, (id, t)) in terms.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"trade_id\":");
        s.push_str(&id.get().to_string());
        s.push_str(",\"rates\":");
        push_json_str(&mut s, &t.rates);
        s.push_str(",\"formula\":");
        push_json_str(&mut s, &t.formula);
        s.push_str(",\"tax_config\":");
        push_json_str(&mut s, &t.tax_config);
        s.push('}');
    }
    s.push_str("]}");
    s
}

/// Appends `v` as a JSON string, escaping `"`, `\` and control characters below U+0020.
fn push_json_str(out: &mut String, v: &str) {
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}
