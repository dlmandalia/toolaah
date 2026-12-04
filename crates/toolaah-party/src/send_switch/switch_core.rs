//! `SendSwitchCore`: read, set and the fail-closed `may_send` check (02-prd-channels FR-132).
//! `set` is the only path that can make `send_on` true.

use toolaah_ports::{Error, ErrorCode, WriteCtx};
use toolaah_types::{PartyId, Version};

use super::store::{SendSwitch, SendSwitchStore};
use crate::party_service::CondWrite;

/// M05 send-switch logic over a store. It takes no party role: the rule is the same for clients
/// and suppliers.
#[derive(Debug)]
pub struct SendSwitchCore<S> {
    store: S,
}

impl<S: SendSwitchStore> SendSwitchCore<S> {
    /// Core over `store`.
    pub fn new(store: S) -> SendSwitchCore<S> {
        SendSwitchCore { store }
    }

    /// The switch of `party_id`; a party with no row is OFF at version 1. Never writes.
    pub async fn get(&self, party_id: PartyId) -> Result<SendSwitch, Error> {
        Ok(self
            .store
            .get_switch(party_id)
            .await?
            .unwrap_or(SendSwitch::default_for(party_id)))
    }

    /// `PATCH /v1/parties/{id}/send-switch {on}`: sets the switch by hand. Setting the current
    /// value writes nothing; a flip bumps the version.
    pub async fn set(
        &self,
        _ctx: &WriteCtx,
        party_id: PartyId,
        on: bool,
    ) -> Result<SendSwitch, Error> {
        let stored = self.store.get_switch(party_id).await?;
        let current = stored.unwrap_or(SendSwitch::default_for(party_id));
        if current.send_on == on {
            return Ok(current);
        }
        let flipped = SendSwitch {
            party_id,
            send_on: on,
            version: next(current.version)?,
        };
        let write = match stored {
            Some(_) => self.store.update_switch(current.version, flipped).await?,
            None => self.store.insert_switch(flipped).await?,
        };
        match write {
            CondWrite::Applied => Ok(flipped),
            CondWrite::Stale => Err(Error::new(
                ErrorCode::VersionStale,
                "send switch version is stale",
            )),
        }
    }

    /// Whether `party_id` may be sent to: only a readable row with `send_on` set. A missing row,
    /// an OFF row or a store error answer `false` (fails closed). Never writes.
    pub async fn may_send(&self, party_id: PartyId) -> bool {
        matches!(
            self.store.get_switch(party_id).await,
            Ok(Some(sw)) if sw.send_on
        )
    }
}

/// `version.next()`; overflow is a bug or corrupt data, so `INTERNAL`.
fn next(version: Version) -> Result<Version, Error> {
    version
        .next()
        .map_err(|_| Error::new(ErrorCode::Internal, "send switch version overflow"))
}
