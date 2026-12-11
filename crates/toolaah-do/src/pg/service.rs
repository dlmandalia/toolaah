//! `PgDoService`: the one `impl DoService`, delegating to `DoChecks`, `DoIssuer` and `DoApprove`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use sqlx::PgPool;
use toolaah_ports::{
    Asks, Clock, Db, DoCreate, DoService, DoWarning, DocRef, Error, Ledger, Setting, Settings,
    WriteCtx,
};
use toolaah_types::{DocId, Version};

use super::{PgApproveStore, PgDoFactsLookup, PgDoStore};
use crate::approve::DoApprove;
use crate::checks::DoChecks;
use crate::issue::DoIssuer;

/// `Settings` over `Arc<dyn Settings>` (the port has no blanket impl for it); delegates both methods.
struct SharedSettings(Arc<dyn Settings>);

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency of this crate.
impl Settings for SharedSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.0.get(key)
    }

    fn set<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        key: &'life2 str,
        expected: Version,
        value: String,
    ) -> Pin<Box<dyn Future<Output = Result<Setting, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        self.0.set(ctx, key, expected, value)
    }
}

/// M16 `DoService` over Postgres: checks, pack and approve join the existing logic only.
pub struct PgDoService {
    checks: DoChecks<PgDoFactsLookup>,
    issuer: DoIssuer<PgDoStore, SharedSettings>,
    approve: DoApprove<PgApproveStore>,
}

impl PgDoService {
    /// The service over `pool` (checks and pack) and the `Db`/`Ledger`/`Asks`/`Clock` ports (approve,
    /// and the pack's CR-082 conflict alert).
    pub fn new(
        pool: PgPool,
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        asks: Arc<dyn Asks>,
        clock: Arc<dyn Clock>,
        settings: Arc<dyn Settings>,
    ) -> PgDoService {
        let store = PgDoStore::new(
            pool.clone(),
            settings.clone(),
            clock.clone(),
            db.clone(),
            ledger.clone(),
        );
        PgDoService {
            checks: DoChecks::new(PgDoFactsLookup::new(pool)),
            issuer: DoIssuer::new(store, SharedSettings(settings)),
            approve: DoApprove::new(PgApproveStore::new(), db, ledger, asks, clock),
        }
    }
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency of this crate.
impl DoService for PgDoService {
    fn checks<'life0, 'life1, 'async_trait>(
        &'life0 self,
        body: &'life1 DoCreate,
    ) -> Pin<Box<dyn Future<Output = Result<Option<DoWarning>, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.checks.checks(body))
    }

    fn pack<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        body: DoCreate,
    ) -> Pin<Box<dyn Future<Output = Result<DocRef, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.issuer.pack(ctx, body))
    }

    fn approve<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: DocId,
    ) -> Pin<Box<dyn Future<Output = Result<DocRef, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.approve.approve(ctx, id))
    }
}
