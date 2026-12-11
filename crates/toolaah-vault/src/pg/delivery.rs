//! `PgVaultDelivery`: `toolaah_ports::VaultDelivery` over [`Delivery`] and [`PgVaultLookup`].

use std::future::Future;
use std::pin::Pin;

use sqlx::PgPool;
use toolaah_ports::{Error, VaultDelivery, VaultPack, VaultReceipt};

use super::lookup::PgVaultLookup;
use crate::delivery::{Delivery, PackSender};

/// The port adapter: all routing and validation stay in [`Delivery::deliver`].
#[derive(Debug)]
pub struct PgVaultDelivery<S>(Delivery<PgVaultLookup, S>);

impl<S: PackSender> PgVaultDelivery<S> {
    /// Builds the delivery from the pool and one sender per method.
    pub fn new(pool: PgPool, email: S, whatsapp: S, manual: S) -> PgVaultDelivery<S> {
        PgVaultDelivery(Delivery::new(
            PgVaultLookup::new(pool),
            email,
            whatsapp,
            manual,
        ))
    }
}

// Hand-expanded `#[async_trait]` signature: the crate has `async-trait` only as a dev-dependency.
impl<S: PackSender> VaultDelivery for PgVaultDelivery<S> {
    fn deliver<'life0, 'async_trait>(
        &'life0 self,
        pack: VaultPack,
    ) -> Pin<Box<dyn Future<Output = Result<VaultReceipt, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.0.deliver(pack))
    }
}
