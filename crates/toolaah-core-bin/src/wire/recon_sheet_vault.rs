//! ORDER: 96
//! Wires the `Sheet` (M27), `Recon` (M19) and `VaultDelivery` (M17) slots. Owned by CR-212
//! (ADR-051 rulings 3-5, 8).
//!
//! - **`Sheet`** is [`DisabledSheet`] when Settings `features.sheet` is the JSON string
//!   `"disabled"`, with or without a `PgDb`. Otherwise the slot stays unset.
//! - **`Recon`** is [`NightlyRecon`] over `toolaah_recon::pg::PgNightlyStore` on the `PgDb` reads
//!   pool and that same `DisabledSheet`, only when `features.sheet` and `features.recon_eod` are
//!   both `"disabled"` and, in a `postgres` build, `Deps.pg` is present. Otherwise it stays unset.
//! - **`VaultDelivery`** is the real `PgVaultDelivery` on the reads pool, with
//!   `VaultSender::email(DisabledMail)` and the whatsapp and manual senders over `Deps.db` and
//!   `Deps.outbox`, whenever a `postgres` build has `Deps.pg`. Otherwise it stays unset.
//!
//! Nothing is marked mock, so a slot left unset still makes prod exit 4 naming it. Wiring reads
//! only the Settings snapshot and opens no connection.
//!
//! [`NightlyRecon`]: `nightly` is `toolaah_recon::nightly::Nightly` (bars/lots, excess, then the
//! Sheet mirror diff) over a private Sheet wrapper: when `shadow_diff` is the Sheet not-enabled
//! error, the wrapper writes `nightly recon: sheet mirror check skipped (Sheet disabled)` to stderr
//! and hands `Nightly` a 0, so the step adds no flag; the 0 never leaves the wrapper. Every other
//! `shadow_diff` result, `BUSY` included, passes through unchanged. `eod` is the
//! `features.recon_eod` not-enabled error and never reads the file: no EOD layout is defined.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use toolaah_ports::{Recon, ReconFlag, Sheet, WriteCtx};
use toolaah_recon::nightly::{Nightly, NightlyStore};

use crate::features_disabled::{
    DisabledSheet, EOD_DETAIL, RECON_EOD, SHEET, disabled, is_not_enabled, not_enabled,
};
use crate::state::{BoxFut, Deps, StateBuilder};

/// Sets the three slots from the Settings snapshot and `d.pg`; no I/O.
pub fn wire(b: &mut StateBuilder, d: &Deps) {
    let sheet: Option<Arc<dyn Sheet>> =
        disabled(&*d.settings, SHEET).then(|| Arc::new(DisabledSheet) as Arc<dyn Sheet>);
    if let Some(sheet) = &sheet {
        b.set_sheet(sheet.clone());
    }
    #[cfg(feature = "postgres")]
    if let Some(pg) = &d.pg {
        use toolaah_recon::pg::PgNightlyStore;
        use toolaah_vault::pg::PgVaultDelivery;
        use toolaah_vault::senders::VaultSender;

        use crate::features_disabled::DisabledMail;

        if let Some(sheet) = sheet.filter(|_| disabled(&*d.settings, RECON_EOD)) {
            let store = PgNightlyStore::new(pg.reads().clone());
            b.set_recon(Arc::new(NightlyRecon::new(store, sheet)));
        }
        b.set_vault_delivery(Arc::new(PgVaultDelivery::new(
            pg.reads().clone(),
            VaultSender::email(DisabledMail),
            VaultSender::whatsapp(d.db.clone(), d.outbox.clone()),
            VaultSender::manual(d.db.clone(), d.outbox.clone()),
        )));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = sheet;
}

/// `Recon` with the real nightly checks and the EOD upload disabled (module doc).
pub struct NightlyRecon<S: NightlyStore> {
    nightly: Nightly<S>,
}

impl<S: NightlyStore> NightlyRecon<S> {
    /// The nightly checks over `store`, and the mirror diff through `sheet`.
    pub fn new(store: S, sheet: Arc<dyn Sheet>) -> NightlyRecon<S> {
        NightlyRecon {
            nightly: Nightly::new(store, Arc::new(SkipDisabled(sheet))),
        }
    }
}

// Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
impl<S: NightlyStore> Recon for NightlyRecon<S> {
    fn eod<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 WriteCtx,
        _file: Vec<u8>,
    ) -> BoxFut<'async_trait, Vec<ReconFlag>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Err(not_enabled(RECON_EOD, EOD_DETAIL)) })
    }

    fn nightly<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, Vec<ReconFlag>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.nightly.nightly())
    }
}

/// The Sheet `Nightly` sees: `shadow_diff`'s Sheet not-enabled error becomes a logged skip (0).
struct SkipDisabled(Arc<dyn Sheet>);

impl Sheet for SkipDisabled {
    fn mirror<'life0, 'async_trait>(&'life0 self, payload: String) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.0.mirror(payload)
    }

    fn import<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
    ) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.0.import(ctx)
    }

    fn shadow_diff<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, u32>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.0.shadow_diff().await {
                Err(e) if is_not_enabled(&e, SHEET) => {
                    eprintln!("nightly recon: sheet mirror check skipped (Sheet disabled)");
                    Ok(0)
                }
                other => other,
            }
        })
    }

    fn rollback<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
    ) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.0.rollback(ctx)
    }
}
