//! ORDER: 65
//! Wires `GET /v1/reports/pending-delivery` (U2.54, CR-073; 04-lld/10-delta-v053-api.md §1, §3;
//! FR-157, FR-2).
//!
//! - **Slot.** `wire` builds the process's one [`Reports`] (`PendingDelivery` over the CR-056
//!   `PgReportStore` on the `PgDb` read pool, with [`LedgerAudit`]) from the `Deps` Postgres handle
//!   and sets the `AppState` report slot; no handle (or no `postgres` feature) leaves it unset. No
//!   I/O at wire time. The HTTP seam and the WA handler (`wire/wa.rs`) share that instance, so they
//!   share its semaphore of 2.
//! - **WA (CR-203).** With that instance set, and the `WaFlow` and `Idem` slots set (by
//!   `wire/wa_flow.rs`, ORDER 52), `wire` wraps the `WaFlow` slot in `wire::wa::ReportFlow` over
//!   the same instance, a `JidResolver` on [`LedgerAudit`], `PgReportNames` on the read pool, the
//!   slot's `Idem`, `Deps.db`, `Deps.outbox` in a `wire::wa_flow::StampOutbox` on the process-wide
//!   `STAMPS` book (so its replies get the CR-179 t5, as `InboundFlow`'s do), `Deps.clock` and
//!   the shared `StateBuilder::wa_task_limit` the wrapped `InboundFlow` also counts against (#967).
//!   Either slot unset changes nothing.
//! - **Seam.** The route hands the raw query string, header map and body bytes to a
//!   [`PendingDeliverySeam`] unchanged and maps its answer: success to `application/json`, an error
//!   to `application/problem+json` with `code` and `code_num` (2026 400, 2027 403, 3007 503). It
//!   holds no report logic. [`HttpSeam`] is the seam over `PendingDelivery::http`; its `detail` never
//!   carries report data.
//! - **Mount.** `app.rs` step 10 serves [`routes`] at [`PATH`] inside its own `edge::wrap`; an unset
//!   slot answers `edge::unset_slot()` (503 `3004`).
//! - **Audit.** [`LedgerAudit`] is the FR-2 sink for 3007 and for the resolver's 2027: one ledger
//!   event per call in its own short write transaction from `Deps.db`, never the report
//!   transaction; a failed write is one stderr line and changes no reply.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Bytes;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;
use toolaah_clock::Clock;
use toolaah_party::jid_lookup::{Denial, DenialAudit};
use toolaah_ports::{Db, Error, Ledger, NewEvent, Source};
use toolaah_read::pending_delivery::{
    Entry, PendingDelivery, ReportAudit, ReportError, ReportStore,
};
#[cfg(feature = "postgres")]
use toolaah_metrics::metrics::STAMPS;
#[cfg(feature = "postgres")]
use toolaah_ports::Outbox;
#[cfg(feature = "postgres")]
use toolaah_read::pg::PgReportStore;
use toolaah_types::Version;

use crate::state::{Deps, StateBuilder};
#[cfg(feature = "postgres")]
use crate::wire::wa::{JidResolver, PgReportNames, ReportFlow, WaReport};
#[cfg(feature = "postgres")]
use crate::wire::wa_flow::StampOutbox;

/// The route path.
pub const PATH: &str = "/v1/reports/pending-delivery";

/// The process's one report service: FR-157 over the CR-056 Postgres store, FR-2 to the ledger.
#[cfg(feature = "postgres")]
pub type Reports = PendingDelivery<PgReportStore, LedgerAudit>;
/// Without the `postgres` feature there is no report store, so the slot is never set.
#[cfg(not(feature = "postgres"))]
pub type Reports = std::convert::Infallible;

/// Sets the report slot from the `Deps` Postgres handle; unset without it. No I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        let reports = Arc::new(PendingDelivery::new(
            PgReportStore::new(pg.reads().clone()),
            LedgerAudit::new(deps),
        ));
        b.set_pending_delivery(reports.clone());
        // CR-203: WA report commands and DM text go to the same instance (module doc).
        if let (Some(inner), Some(idem)) = (b.wa_flow(), b.idem()) {
            let report = WaReport::new(
                reports,
                JidResolver::new(LedgerAudit::new(deps)),
                PgReportNames::new(pg.reads().clone()),
            );
            let outbox: Arc<dyn Outbox> = Arc::new(StampOutbox::new(
                deps.outbox.clone(),
                deps.clock.clone(),
                STAMPS.clone(),
            ));
            b.set_wa_flow(Arc::new(ReportFlow::new(
                inner,
                report,
                idem,
                deps.db.clone(),
                outbox,
                deps.clock.clone(),
                b.wa_task_limit(),
            )));
        }
    }
    #[cfg(not(feature = "postgres"))]
    let _ = (b, deps);
}

/// The report router for the slot, not edge-wrapped: [`HttpSeam`] over the shared instance, or
/// `GET` [`PATH`] answering `edge::unset_slot()` while the slot is unset.
pub fn routes(reports: Option<Arc<Reports>>) -> Router {
    match reports {
        #[cfg(feature = "postgres")]
        Some(reports) => router(Arc::new(HttpSeam::new(reports))),
        _ => Router::new().route(PATH, get(|| async { toolaah_api::edge::unset_slot() })),
    }
}

/// A failed report as problem+json fields (04-lld/00-error-codes-2.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeliveryError {
    /// HTTP status.
    pub status: u16,
    /// Problem `code`, e.g. `PENDING_DELIVERY_PARAM`.
    pub code: &'static str,
    /// Problem `code_num`, e.g. 2026.
    pub code_num: u16,
    /// Problem `detail`.
    pub detail: String,
    /// Problem `trace_id`.
    pub trace_id: String,
}

/// The report behind the route: raw request parts in, JSON body or error out.
pub trait PendingDeliverySeam: Send + Sync + 'static {
    /// The 200 JSON body for this request, or the error to send instead.
    fn report(
        &self,
        query: Option<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl Future<Output = Result<String, PendingDeliveryError>> + Send;
}

/// [`PendingDeliverySeam`] over `PendingDelivery::http`: query (empty when absent), header names
/// and body in; [`ReportError`] mapped by its own status, code and number.
pub struct HttpSeam<S, A> {
    reports: Arc<PendingDelivery<S, A>>,
}

impl<S, A> HttpSeam<S, A> {
    /// The seam over the shared `reports`.
    pub fn new(reports: Arc<PendingDelivery<S, A>>) -> HttpSeam<S, A> {
        HttpSeam { reports }
    }
}

impl<S, A> PendingDeliverySeam for HttpSeam<S, A>
where
    S: ReportStore + 'static,
    A: ReportAudit + 'static,
{
    async fn report(
        &self,
        query: Option<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<String, PendingDeliveryError> {
        let names: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        self.reports
            .http(&query.unwrap_or_default(), &names, &body)
            .await
            .map_err(problem)
    }
}

/// Per-process counter for the `trace_id` of the problems built here.
static TRACE: AtomicU64 = AtomicU64::new(1);

/// The problem fields for `e`; `detail` names at most the refused param, never report data.
fn problem(e: ReportError) -> PendingDeliveryError {
    let detail = match &e {
        ReportError::Param { name } => {
            format!("the report takes no date or party parameter: {name}")
        }
        ReportError::Actor => "this sender may not get the report".to_owned(),
        ReportError::Timeout => "the report did not finish in time; retry".to_owned(),
        ReportError::Store(_) => "the report could not be read".to_owned(),
    };
    PendingDeliveryError {
        status: e.http_status(),
        code: e.code(),
        code_num: e.code_num(),
        detail,
        trace_id: format!("pd-{}", TRACE.fetch_add(1, Ordering::Relaxed)),
    }
}

/// FR-2 sink for the report's 3007 ([`ReportAudit`]) and the resolver's 2027 ([`DenialAudit`]).
#[derive(Clone)]
pub struct LedgerAudit {
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

impl LedgerAudit {
    /// Writes through `deps.db` and `deps.ledger`, stamped on `deps.clock`.
    pub fn new(deps: &Deps) -> LedgerAudit {
        LedgerAudit {
            db: deps.db.clone(),
            ledger: deps.ledger.clone(),
            clock: deps.clock.clone(),
        }
    }

    fn event(
        &self,
        actor: &str,
        source: Source,
        action: &str,
        after: serde_json::Value,
    ) -> NewEvent {
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            actor,
            source,
            action,
            "report",
            "pending-delivery",
            Version::INITIAL,
        );
        event.after = Some(after.to_string());
        event
    }

    /// Appends `event` in its own write transaction; a failure is one stderr line with its code.
    async fn append(&self, event: NewEvent) {
        let written: Result<(), Error> = async {
            let mut tx = self.db.tx().await?;
            self.ledger.append(&mut tx, event).await?;
            tx.commit().await
        }
        .await;
        if let Err(e) = written {
            eprintln!(
                "toolaah-core-bin: pending-delivery audit not written: {}",
                e.code.as_str()
            );
        }
    }
}

impl ReportAudit for LedgerAudit {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        let (source, name) = match entry {
            Entry::Http => (Source::Ui, "http"),
            Entry::Wa => (Source::Wa, "wa"),
        };
        let after = json!({"code_num": code_num, "entry": name});
        self.append(self.event("system", source, "pending_delivery_timeout", after))
            .await;
    }
}

impl DenialAudit for LedgerAudit {
    async fn actor_denied(&self, sender_jid: &str, chat_jid: &str, denial: Denial) {
        let denial = match denial {
            Denial::NoParty => "no_party",
            Denial::ManyParties => "many_parties",
        };
        let after = json!({"code_num": 2027, "denial": denial, "chat_jid": chat_jid});
        let event = self.event(
            sender_jid,
            Source::Wa,
            "pending_delivery_actor_denied",
            after,
        );
        self.append(event).await;
    }
}

/// A router with only `GET` [`PATH`]; other methods are 405.
pub fn router<S: PendingDeliverySeam>(seam: Arc<S>) -> Router {
    Router::new().route(
        PATH,
        get(
            move |RawQuery(query): RawQuery, headers: HeaderMap, body: Bytes| async move {
                respond(seam.report(query, headers, body).await)
            },
        ),
    )
}

fn respond(result: Result<String, PendingDeliveryError>) -> Response {
    match result {
        Ok(body) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            body,
        )
            .into_response(),
        Err(e) => {
            let status =
                StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let body = json!({
                "type": format!("urn:toolaah:err:{}", e.code),
                "title": e.code,
                "status": status.as_u16(),
                "code": e.code,
                "code_num": e.code_num,
                "detail": e.detail,
                "trace_id": e.trace_id,
            });
            (
                status,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/problem+json"),
                )],
                body.to_string(),
            )
                .into_response()
        }
    }
}
