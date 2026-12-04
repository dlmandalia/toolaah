//! `PgTrade`: the shared, cloneable handle the stores and the adapter are built from.

use std::sync::Arc;

use sqlx::PgPool;
use toolaah_ports::{Clock, Idem, Ledger, WriteCtx};

use super::stores::{PgCreateStore, PgFixCancelStore, PgTotalMoreStore};
use super::write::Writer;

/// Pool and ports every M09 write needs. Stores are built per request with its `WriteCtx`,
/// so each ledger event carries the request's actor, source and message id.
#[derive(Clone)]
pub struct PgTrade {
    pub(super) pool: PgPool,
    pub(super) ledger: Arc<dyn Ledger>,
    pub(super) idem: Arc<dyn Idem>,
    pub(super) clock: Arc<dyn Clock>,
}

impl PgTrade {
    /// Handle over `pool`; `idem` gives the dup key, `clock` the trade day and event time.
    pub fn new(
        pool: PgPool,
        ledger: Arc<dyn Ledger>,
        idem: Arc<dyn Idem>,
        clock: Arc<dyn Clock>,
    ) -> PgTrade {
        PgTrade {
            pool,
            ledger,
            idem,
            clock,
        }
    }

    /// `CreateStore` writing events as `ctx`.
    pub fn create_store(&self, ctx: &WriteCtx) -> PgCreateStore {
        PgCreateStore {
            w: self.writer(ctx),
        }
    }

    /// `TotalMoreStore` writing events as `ctx`.
    pub fn total_more_store(&self, ctx: &WriteCtx) -> PgTotalMoreStore {
        PgTotalMoreStore {
            w: self.writer(ctx),
        }
    }

    /// `FixCancelStore` writing events as `ctx`.
    pub fn fix_cancel_store(&self, ctx: &WriteCtx) -> PgFixCancelStore {
        PgFixCancelStore {
            w: self.writer(ctx),
        }
    }

    pub(super) fn writer(&self, ctx: &WriteCtx) -> Writer {
        Writer {
            h: self.clone(),
            ctx: ctx.clone(),
        }
    }
}
