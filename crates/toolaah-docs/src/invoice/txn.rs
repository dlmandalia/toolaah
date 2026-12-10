//! The invoice txns (09-delta-v048-txn.md §1-§3, §6; api.md §1). Each runs inside the caller's
//! txn in its plan's order ([`super::PLANS`]) and never commits, opens a txn or retries. Any error
//! is returned at once; the caller rolls the txn back.

use toolaah_ports::{Clock, Error, ErrorCode, IstDate, Tx};

use super::error::{InvoiceError, StoreError};
use super::store::{
    AdjustInput, IngestRequest, InvoiceAdjust, InvoiceEvent, InvoiceHead, InvoiceStatus,
    InvoiceStore, LksNotice, TokenSource,
};

/// Ingest result (api.md §1: 201 `{id, status: RECEIVED}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingested {
    pub id: i64,
    pub status: InvoiceStatus,
}

/// First-CURRENT result (api.md §1: 200 `{id, status: CURRENT, chain_root_id = id}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstCurrent {
    pub id: i64,
    pub status: InvoiceStatus,
    pub chain_root_id: i64,
}

/// Which confirm (txn.md §3): UI starts at `invoice`; WA starts at `msg_claim FOR UPDATE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmChannel {
    Ui,
    Wa { msg_claim_key: String },
}

/// Confirm request (api.md §1 `POST /v1/invoices/confirm`, `/v1/wa/invoices/confirm`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmRequest {
    pub channel: ConfirmChannel,
    pub old_invoice_id: i64,
    pub new_invoice_id: i64,
    pub bind_token: Option<String>,
    pub expected_old_version: i32,
    pub expected_new_version: i32,
    pub actor: String,
}

/// Confirm result (api.md §1: 200 `{old: SUPERSEDED, new: CURRENT, adjust_id?}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub old: InvoiceStatus,
    pub new: InvoiceStatus,
    pub adjust_id: Option<i64>,
}

/// FR-156 prompt result (api.md §1: 201 `{token, prompt: "Inv N replaces M?"}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindPrompt {
    pub token: String,
    pub prompt: String,
}

/// Indian financial year label of `date`, `"YYYY-YY"` (1 April to 31 March): 31-Mar-2027 is
/// `"2026-27"`, 1-Apr-2027 is `"2027-28"`.
pub fn fy_label(date: IstDate) -> Result<String, InvoiceError> {
    let bad = || InvoiceError::Check("fy out of range");
    let start = if date.month >= 4 {
        date.year
    } else {
        date.year.checked_sub(1).ok_or_else(bad)?
    };
    let end = start
        .checked_add(1)
        .and_then(|y| y.checked_rem_euclid(100))
        .ok_or_else(bad)?;
    Ok(format!("{start}-{end:02}"))
}

fn event(
    action: &'static str,
    object_type: &'static str,
    id: impl ToString,
    actor: &str,
) -> InvoiceEvent {
    InvoiceEvent {
        action,
        object_type,
        object_id: id.to_string(),
        actor: actor.to_owned(),
    }
}

fn not_found(what: &'static str) -> InvoiceError {
    InvoiceError::Port(Error::new(ErrorCode::NotFound, what))
}

/// Distinct linked bookings of `heads`, ascending.
fn bookings(heads: &[InvoiceHead]) -> Vec<i64> {
    let mut ids: Vec<i64> = heads.iter().filter_map(|h| h.booking_id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// txn.md §1 ingest: [`super::INGEST_PLAN`]. `trade FOR SHARE` only when `booking_id` is given,
/// then the RECEIVED INSERT (`version = 1`), the payload bars into `invoice_bar` (CR-082), then
/// `ledger_head`. A `(issuer_id, invoice_no, fy)` clash is 2019; a duplicate `bar_no` is 2020.
pub async fn ingest<S: InvoiceStore, C: Clock + ?Sized>(
    store: &S,
    clock: &C,
    tx: &mut Box<dyn Tx>,
    req: &IngestRequest,
) -> Result<Ingested, InvoiceError> {
    let fy = match &req.fy {
        Some(fy) => fy.clone(),
        None => fy_label(req.document_date.unwrap_or_else(|| clock.today_ist()))?,
    };
    if let Some(booking) = req.booking_id {
        store.lock_trades(tx, &[booking]).await?;
    }
    let id = store.insert_received(tx, req, &fy).await?;
    // The invoice id is fresh, so the only unique key the bars INSERT can hit is its PK.
    store
        .insert_bars(tx, id, &req.payload)
        .await
        .map_err(|e| match e {
            StoreError::Unique => InvoiceError::Check("duplicate bar_no"),
            e => InvoiceError::from_store(e),
        })?;
    store
        .append_events(tx, &[event("invoice.received", "invoice", id, &req.actor)])
        .await?;
    Ok(Ingested {
        id,
        status: InvoiceStatus::Received,
    })
}

/// txn.md §2 first-CURRENT: [`super::FIRST_CURRENT_PLAN`]. On 23505 from the CAS it rolls back
/// to `first_current` (the row lock is kept), enqueues the FR-156 notice, takes `ledger_head` and
/// returns 2019; the row stays RECEIVED. A 0-row CAS is 2019 and a CHECK is 2020.
pub async fn first_current<S: InvoiceStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    id: i64,
    expected_version: i32,
    actor: &str,
) -> Result<FirstCurrent, InvoiceError> {
    let heads = store.read_invoices(tx, &[id]).await?;
    if heads.is_empty() {
        return Err(not_found("invoice not found"));
    }
    let trades = bookings(&heads);
    if !trades.is_empty() {
        store.lock_trades(tx, &trades).await?;
    }
    if store.lock_received(tx, id).await?.is_none() {
        return Err(InvoiceError::State("invoice is not RECEIVED"));
    }
    store.savepoint_first_current(tx).await?;
    match store.cas_first_current(tx, id, expected_version).await {
        Ok(1) => {
            store
                .append_events(tx, &[event("invoice.current", "invoice", id, actor)])
                .await?;
            Ok(FirstCurrent {
                id,
                status: InvoiceStatus::Current,
                chain_root_id: id,
            })
        }
        Ok(_) => Err(InvoiceError::State("first-CURRENT CAS hit 0 rows")),
        Err(StoreError::Unique) => {
            store.rollback_first_current(tx).await?;
            store
                .enqueue_lks(tx, &LksNotice::BindNeeded { invoice_id: id })
                .await?;
            store.append_events(tx, &[]).await?;
            Err(InvoiceError::State(
                "another CURRENT invoice holds the live key",
            ))
        }
        Err(e) => Err(e.into()),
    }
}

/// txn.md §3 confirm, UI and WA: [`super::CONFIRM_UI_PLAN`], [`super::CONFIRM_WA_PLAN`].
///
/// WA locks the live `msg_claim` first (none: 2025, zero writes). Both invoice rows are locked in
/// one `ORDER BY id` statement, then the token must name exactly this pair (else 2023 with zero
/// writes). A repeat of a finished confirm returns the first result with zero writes (NFR-17).
/// CR-104 (ADR-031 §2 option A), after that replay check and only when the locked old row has a
/// `do_id`: an unlocked read of the DO's current revision ([`super::sql::DO_CURRENT_REV`]); still
/// rev 0, or no row, is 2019 (block until the DO is reissued), and once it is `-R1` or later a new
/// row on another DO is 1001 `VALIDATION` (no `do_id` inherits the old one, CR-082). Both return
/// before any write; an old row with no DO skips them. Then old CURRENT -> SUPERSEDED, then new
/// RECEIVED -> CURRENT; a 0-row CAS is 2019 before any settlement, adjust or outbox step.
pub async fn confirm<S: InvoiceStore, A: InvoiceAdjust>(
    store: &S,
    adjust: &A,
    tx: &mut Box<dyn Tx>,
    req: &ConfirmRequest,
) -> Result<Confirmed, InvoiceError> {
    let (old_id, new_id) = (req.old_invoice_id, req.new_invoice_id);
    if old_id == new_id {
        return Err(InvoiceError::Check("old and new invoice are the same"));
    }
    if let ConfirmChannel::Wa { msg_claim_key } = &req.channel
        && !store.lock_msg_claim(tx, msg_claim_key).await?
    {
        return Err(InvoiceError::MsgClaimRequired);
    }
    let heads = store.read_invoices(tx, &[old_id, new_id]).await?;
    if heads.len() != 2 {
        return Err(not_found("invoice not found"));
    }
    let trades = bookings(&heads);
    if !trades.is_empty() {
        store.lock_trades(tx, &trades).await?;
    }
    let rows = store
        .lock_pair(tx, old_id.min(new_id), old_id.max(new_id))
        .await?;
    let (Some(old), Some(new)) = (
        rows.iter().find(|r| r.id == old_id),
        rows.iter().find(|r| r.id == new_id),
    ) else {
        return Err(not_found("invoice not found"));
    };
    let Some(token) = &req.bind_token else {
        return Err(InvoiceError::BindTokenStale);
    };
    if store.share_bind_prompt(tx, token).await? != Some((old_id, new_id)) {
        return Err(InvoiceError::BindTokenStale);
    }
    if old.status == InvoiceStatus::Superseded
        && new.status == InvoiceStatus::Current
        && new.supersedes_id == Some(old_id)
    {
        return Ok(Confirmed {
            old: InvoiceStatus::Superseded,
            new: InvoiceStatus::Current,
            adjust_id: adjust.existing(tx, old_id, new_id).await?,
        });
    }
    if let Some(do_id) = old.do_id {
        if store
            .do_current_rev(tx, do_id)
            .await?
            .is_none_or(|rev| rev < 1)
        {
            return Err(InvoiceError::State(
                "the old invoice's DO is not reissued (-R1) yet",
            ));
        }
        if new.do_id.is_some_and(|id| id != do_id) {
            return Err(InvoiceError::Port(Error::new(
                ErrorCode::Validation,
                format!("the new invoice is on another DO than the old invoice's do_id {do_id}"),
            )));
        }
    }
    let chain_root_id = old
        .chain_root_id
        .ok_or(InvoiceError::State("old invoice is not CURRENT"))?;
    if store
        .cas_supersede_old(tx, old_id, new_id, req.expected_old_version)
        .await?
        != 1
    {
        return Err(InvoiceError::State("supersede CAS hit 0 rows"));
    }
    if store
        .cas_current_new(tx, new_id, old_id, chain_root_id, req.expected_new_version)
        .await?
        != 1
    {
        return Err(InvoiceError::State("current CAS hit 0 rows"));
    }
    store.share_settlements(tx, &trades).await?;
    let adjust_id = adjust
        .adjust(
            tx,
            &AdjustInput {
                old_invoice_id: old_id,
                new_invoice_id: new_id,
                old_net_paise: old.net_paise,
                new_net_paise: new.net_paise,
                actor: req.actor.clone(),
            },
        )
        .await?;
    store
        .enqueue_lks(
            tx,
            &LksNotice::Superseded {
                old_invoice_id: old_id,
                new_invoice_id: new_id,
            },
        )
        .await?;
    if old.sheet_posted {
        store
            .enqueue_sheet_mirror(tx, &format!("{old_id}:{new_id}"), old_id, new_id)
            .await?;
    }
    store
        .append_events(
            tx,
            &[
                event("invoice.superseded", "invoice", old_id, &req.actor),
                event("invoice.current", "invoice", new_id, &req.actor),
                event("invoice.adjust", "invoice_adjust", adjust_id, &req.actor),
            ],
        )
        .await?;
    Ok(Confirmed {
        old: InvoiceStatus::Superseded,
        new: InvoiceStatus::Current,
        adjust_id: Some(adjust_id),
    })
}

/// txn.md §6 FR-156 prompt: [`super::BIND_PROMPT_PLAN`]. The new RECEIVED row `FOR SHARE` (no
/// CAS, no invoice UPDATE), then the token row. A repeat for the pair returns the first token and
/// writes nothing else (NFR-17). The prompt never changes an invoice's status.
pub async fn bind_prompt<S: InvoiceStore, T: TokenSource>(
    store: &S,
    tokens: &T,
    tx: &mut Box<dyn Tx>,
    old_invoice_id: i64,
    new_invoice_id: i64,
    actor: &str,
) -> Result<BindPrompt, InvoiceError> {
    if old_invoice_id == new_invoice_id {
        return Err(InvoiceError::Check("old and new invoice are the same"));
    }
    let heads = store
        .read_invoices(tx, &[old_invoice_id, new_invoice_id])
        .await?;
    let no = |id: i64| {
        heads
            .iter()
            .find(|h| h.id == id)
            .map(|h| h.invoice_no.clone())
    };
    let (Some(old_no), Some(new_no)) = (no(old_invoice_id), no(new_invoice_id)) else {
        return Err(not_found("invoice not found"));
    };
    if store.share_received(tx, new_invoice_id).await?.is_none() {
        return Err(InvoiceError::State("new invoice is not RECEIVED"));
    }
    let prompt = format!("Inv {new_no} replaces {old_no}?");
    let fresh = tokens.token();
    match store
        .insert_bind_prompt(tx, &fresh, old_invoice_id, new_invoice_id)
        .await?
    {
        Some(token) => {
            store
                .enqueue_lks(
                    tx,
                    &LksNotice::Prompt {
                        token: token.clone(),
                        old_invoice_id,
                        new_invoice_id,
                        text: prompt.clone(),
                    },
                )
                .await?;
            store
                .append_events(
                    tx,
                    &[event(
                        "invoice.bind_prompt",
                        "invoice_bind_prompt",
                        &token,
                        actor,
                    )],
                )
                .await?;
            Ok(BindPrompt { token, prompt })
        }
        None => {
            let token = store
                .read_bind_token(tx, old_invoice_id, new_invoice_id)
                .await?
                .ok_or(InvoiceError::State("bind prompt token missing"))?;
            Ok(BindPrompt { token, prompt })
        }
    }
}
