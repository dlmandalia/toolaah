//! CR-131 M27 `Sheet` port impl: one type over the four built operations (03-hld-modules §2 M27).
//!
//! [`SheetService`] implements `toolaah_ports::Sheet` by delegating each method to one operation:
//!
//! | port method   | operation                                          |
//! |---------------|----------------------------------------------------|
//! | `mirror`      | [`Mirror::mirror`](crate::mirror::Mirror)          |
//! | `import`      | [`HistoryImport::import`](crate::import::HistoryImport) |
//! | `shadow_diff` | [`ShadowDiff::shadow_diff`](crate::shadow_diff::ShadowDiff) |
//! | `rollback`    | [`Rollback::rollback`](crate::rollback::Rollback)  |
//!
//! It adds no behaviour: each method awaits its operation and returns the result unchanged, so
//! codes, details and seam calls are exactly the operation's own. With `'static` seam types it is
//! usable as `Arc<dyn Sheet>`. Stores for the seams that cannot be built yet are rows in
//! `evidence/CR-131/defects.md`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use async_trait::async_trait;
use toolaah_ports::{Error, Sheet, WriteCtx};

use crate::import::{HistoryImport, ImportStore, SheetSource};
use crate::mirror::{Mirror, SheetApi};
use crate::rollback::{CoreEvents, Rollback, SheetMaster};
use crate::shadow_diff::{ShadowDiff, ShadowLog, SheetReader, SystemReader};

/// The M27 `Sheet` port over its four operations (03-hld-modules §2 M27).
pub struct SheetService<A, Src: SheetSource, St: ImportStore, R, Y, L, C, M> {
    mirror: Mirror<A>,
    import: HistoryImport<Src, St>,
    shadow: ShadowDiff<R, Y, L>,
    rollback: Rollback<C, M>,
}

impl<A, Src, St, R, Y, L, C, M> SheetService<A, Src, St, R, Y, L, C, M>
where
    A: SheetApi,
    Src: SheetSource,
    St: ImportStore,
    R: SheetReader,
    Y: SystemReader,
    L: ShadowLog,
    C: CoreEvents,
    M: SheetMaster,
{
    /// Builds the port from the four built operations (03-hld-modules §2 M27).
    pub fn new(
        mirror: Mirror<A>,
        import: HistoryImport<Src, St>,
        shadow: ShadowDiff<R, Y, L>,
        rollback: Rollback<C, M>,
    ) -> SheetService<A, Src, St, R, Y, L, C, M> {
        SheetService {
            mirror,
            import,
            shadow,
            rollback,
        }
    }
}

#[async_trait]
impl<A, Src, St, R, Y, L, C, M> Sheet for SheetService<A, Src, St, R, Y, L, C, M>
where
    A: SheetApi,
    Src: SheetSource,
    St: ImportStore,
    R: SheetReader,
    Y: SystemReader,
    L: ShadowLog,
    C: CoreEvents,
    M: SheetMaster,
{
    async fn mirror(&self, payload: String) -> Result<(), Error> {
        self.mirror.mirror(payload).await
    }

    async fn import(&self, ctx: &WriteCtx) -> Result<(), Error> {
        self.import.import(ctx).await
    }

    async fn shadow_diff(&self) -> Result<u32, Error> {
        self.shadow.shadow_diff().await
    }

    async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error> {
        self.rollback.rollback(ctx).await
    }
}
