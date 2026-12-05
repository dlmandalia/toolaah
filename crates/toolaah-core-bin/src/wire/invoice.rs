//! ORDER: 92
//! Wires the M25 invoice routes (U2.53). Red stub: types and seam only, no routes yet.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use toolaah_clock::IstDate;
use toolaah_docs::invoice::{Confirmed, FirstCurrent, Ingested, InvoiceError};

/// Boxed `Send` future of an [`InvoiceApi`] call.
pub type InvFut<T> = Pin<Box<dyn Future<Output = Result<T, InvoiceError>> + Send>>;

/// A declared FR-2 actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    Ui { user: String, device_id: String },
    Wa { wa_jid: String },
}

/// `POST /invoices` body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingest {
    pub issuer_id: i64,
    pub invoice_no: String,
    pub fy: Option<String>,
    pub document_date: Option<IstDate>,
    pub party_id: Option<i64>,
    pub booking_id: Option<i64>,
    pub do_id: Option<i64>,
    pub payload: String,
    pub actor: Actor,
}

/// An FR-156 prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompted {
    pub token: String,
    pub prompt: String,
    pub created: bool,
}

/// Which confirm route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Channel {
    Ui,
    Wa { msg_claim_id: i64 },
}

/// A confirm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub channel: Channel,
    pub old_invoice_id: i64,
    pub new_invoice_id: i64,
    pub bind_token: String,
    pub expected_old: i32,
    pub expected_new: i32,
    pub actor: Actor,
}

/// The U2.52 logic behind the routes.
pub trait InvoiceApi: Send + Sync {
    fn ingest(&self, req: Ingest) -> InvFut<Ingested>;
    fn first_current(&self, id: i64, expected_version: i32, actor: Actor) -> InvFut<FirstCurrent>;
    fn bind_prompt(&self, old_invoice_id: i64, new_invoice_id: i64, actor: Actor)
    -> InvFut<Prompted>;
    fn token_pair(&self, token: String) -> InvFut<Option<(i64, i64)>>;
    fn confirm(&self, req: Confirm) -> InvFut<Confirmed>;
}

/// Routes relative to `/v1`.
pub fn router(api: Arc<dyn InvoiceApi>) -> Router {
    let _ = api;
    Router::new()
}
