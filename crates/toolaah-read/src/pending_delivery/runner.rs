//! The M26 report service: one semaphore shared by the HTTP and WA entries, one READ ONLY RR
//! transaction per report, 3007 on any timeout, never a partial body (api.md §1-3; data.md §5).

use std::future::Future;
use std::time::Duration;

use tokio::sync::Semaphore;

use super::error::ReportError;
use super::grammar::{forbidden_param, is_report_command};
use super::report::Report;
use super::store::{ReportStore, ReportTx, StoreError};

/// Concurrent reports per process (C-053-2: one core process serves M26).
pub const REPORT_PERMITS: usize = 2;

/// Longest wait for a permit before 3007.
pub const ACQUIRE_WAIT: Duration = Duration::from_secs(2);

/// The statement timeout the adapter sets (`STATEMENT_TIMEOUT_SQL`); hitting it is 3007.
pub const STATEMENT_TIMEOUT: Duration = Duration::from_secs(2);

/// Which entry point asked for the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// `GET /v1/reports/pending-delivery` (dashboard / staff UI).
    Http,
    /// An accepted WA command.
    Wa,
}

/// Whose trades the report covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// `counterparty_id = $1`.
    Party(i64),
    /// No party filter.
    AllParties,
}

/// FR-2 audit sink for a 3007. Called after the read-only transaction is abandoned; the ledger
/// writer belongs to a later unit.
pub trait ReportAudit: Send + Sync {
    /// Records one failed report.
    fn report_failed(&self, entry: Entry, code_num: u16) -> impl Future<Output = ()> + Send;
}

/// Maps a WA sender and chat to a [`Scope`] by reading through the report transaction `tx` it is
/// handed (m2); it never opens its own. The adapter over `toolaah_party::jid_lookup::resolve_actor`
/// audits its own 2027 once and returns [`ReportError::Actor`]; a 57014 on its reads is
/// [`ReportError::Timeout`].
pub trait ActorResolver<T: ReportTx>: Send + Sync {
    /// The scope for `sender_jid` in `chat_jid`.
    fn resolve(
        &self,
        tx: &mut T,
        sender_jid: &str,
        chat_jid: &str,
    ) -> impl Future<Output = Result<Scope, ReportError>> + Send;
}

/// What a WA text gets back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaReply {
    /// Not one of the accepted tokens: help text (M22, U2.55); no query ran.
    Help,
    /// The report for the resolved scope.
    Report(Report),
}

/// Staff / dashboard: every party, no reads.
struct Staff;

impl<T: ReportTx> ActorResolver<T> for Staff {
    async fn resolve(&self, _: &mut T, _: &str, _: &str) -> Result<Scope, ReportError> {
        Ok(Scope::AllParties)
    }
}

/// The FR-157 report service over a [`ReportStore`].
pub struct PendingDelivery<S, A> {
    store: S,
    audit: A,
    permits: Semaphore,
    acquire_wait: Duration,
}

impl<S: ReportStore, A: ReportAudit> PendingDelivery<S, A> {
    /// [`REPORT_PERMITS`] permits and an [`ACQUIRE_WAIT`] cap.
    pub fn new(store: S, audit: A) -> PendingDelivery<S, A> {
        PendingDelivery::with_acquire_wait(store, audit, ACQUIRE_WAIT)
    }

    /// As [`PendingDelivery::new`] with another acquire cap (tests).
    pub fn with_acquire_wait(store: S, audit: A, acquire_wait: Duration) -> PendingDelivery<S, A> {
        PendingDelivery {
            store,
            audit,
            permits: Semaphore::new(REPORT_PERMITS),
            acquire_wait,
        }
    }

    /// The permit wait cap.
    pub fn acquire_wait(&self) -> Duration {
        self.acquire_wait
    }

    /// Permits free right now.
    pub fn available_permits(&self) -> usize {
        self.permits.available_permits()
    }

    /// The HTTP entry: 400 2026 if a date or party param appears in `query` keys, `header_names`
    /// or `body` keys, before any permit or transaction; else the all-party report as JSON.
    pub async fn http(
        &self,
        query: &str,
        header_names: &[&str],
        body: &[u8],
    ) -> Result<String, ReportError> {
        if let Some(name) = forbidden_param(query, header_names, body) {
            return Err(ReportError::Param {
                name: name.to_string(),
            });
        }
        let report = self.run(Entry::Http, &Staff, "", "").await?;
        Ok(report.to_json())
    }

    /// The WA entry: help (no query, no error) unless `text` is an accepted token; else the report
    /// for the scope `resolver` reads in the same transaction. The party never comes from `text`.
    pub async fn wa<R: ActorResolver<S::Tx>>(
        &self,
        resolver: &R,
        text: &str,
        sender_jid: &str,
        chat_jid: &str,
    ) -> Result<WaReply, ReportError> {
        if !is_report_command(text) {
            return Ok(WaReply::Help);
        }
        let report = self.run(Entry::Wa, resolver, sender_jid, chat_jid).await?;
        Ok(WaReply::Report(report))
    }

    /// Permit, `begin`, resolve, query, commit; rows are returned only after the commit. Any
    /// error drops the transaction uncommitted.
    async fn run<R: ActorResolver<S::Tx>>(
        &self,
        entry: Entry,
        resolver: &R,
        sender_jid: &str,
        chat_jid: &str,
    ) -> Result<Report, ReportError> {
        let acquired = tokio::time::timeout(self.acquire_wait, self.permits.acquire()).await;
        let Ok(Ok(_permit)) = acquired else {
            // Elapsed; the semaphore is never closed.
            return Err(self.timed_out(entry).await);
        };
        let result = async {
            let mut tx = self.store.begin().await.map_err(from_store)?;
            let party = match resolver.resolve(&mut tx, sender_jid, chat_jid).await? {
                Scope::Party(id) => Some(id),
                Scope::AllParties => None,
            };
            let rows = tx.report_rows(party).await.map_err(from_store)?;
            tx.commit().await.map_err(from_store)?;
            Ok(Report::from_rows(rows))
        }
        .await;
        match result {
            Err(ReportError::Timeout) => Err(self.timed_out(entry).await),
            other => other,
        }
    }

    async fn timed_out(&self, entry: Entry) -> ReportError {
        self.audit.report_failed(entry, 3007).await;
        ReportError::Timeout
    }
}

fn from_store(e: StoreError) -> ReportError {
    match e {
        StoreError::StatementTimeout => ReportError::Timeout,
        StoreError::Other(e) => ReportError::Store(e),
    }
}
