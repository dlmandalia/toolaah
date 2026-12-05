//! `HandoffStore` on `MemQeStore`: the handoff and the kind rule share one in-memory table, lock
//! log and txn model.

use async_trait::async_trait;
use toolaah_ports::{Error, Tx};
use toolaah_types::OutboxId;

use super::store::{DestJidRow, HandoffStore};
use crate::query_escalate::{ClaimStamp, DestClass, MemQeStore, QeRow, QeState};

#[async_trait]
impl HandoffStore for MemQeStore {
    async fn read_row(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<Option<QeRow>, Error> {
        self.read(&**tx, id)
    }

    async fn lock_row_skip_locked(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<QeRow>, Error> {
        self.lock_skip(&**tx, id)
    }

    async fn dest_jids(
        &self,
        tx: &mut Box<dyn Tx>,
        class: DestClass,
    ) -> Result<Vec<DestJidRow>, Error> {
        Ok(self
            .dest_jids_share(&**tx, class)?
            .into_iter()
            .map(|(jid, allowlist_version)| DestJidRow {
                jid,
                allowlist_version,
            })
            .collect())
    }

    async fn update_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        state: QeState,
        stamp: Option<ClaimStamp>,
    ) -> Result<(), Error> {
        self.update(&**tx, id, state, stamp)
    }
}
