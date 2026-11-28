//! `DoApprove`: the FR-5 DO ask and approve (02-prd FR-5; 04-lld/01-budgets-core M16).

use std::sync::Arc;

use toolaah_ports::{
    AskKind, AskOpen, AskRef, Asks, Clock, Db, DocKind, DocRef, DocState, Error, ErrorCode, Ledger,
    NewEvent, Tx, WriteCtx,
};
use toolaah_types::DocId;

use super::store::{ApproveStore, DoRow};

/// M16 approve logic over a store and the existing ports. FR-5: any group member or UI user may
/// approve, so `ctx` is only checked for a non-empty sender.
pub struct DoApprove<S> {
    store: S,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    asks: Arc<dyn Asks>,
    clock: Arc<dyn Clock>,
}

impl<S: ApproveStore> DoApprove<S> {
    /// Approve logic over `store` and the ports.
    pub fn new(
        store: S,
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        asks: Arc<dyn Asks>,
        clock: Arc<dyn Clock>,
    ) -> DoApprove<S> {
        DoApprove {
            store,
            db,
            ledger,
            asks,
            clock,
        }
    }

    /// Opens a `do` ask in `chat_jid` for draft DO `id`. Writes nothing: the read txn is dropped
    /// uncommitted and `Asks::open` runs its own txn.
    pub async fn ask(&self, id: DocId, chat_jid: &str) -> Result<AskRef, Error> {
        if chat_jid.trim().is_empty() {
            return Err(Error::new(ErrorCode::Validation, "ask needs a chat_jid"));
        }
        let mut tx = self.db.tx().await?;
        let row = self.read_do(&mut tx, id).await?;
        drop(tx);
        if row.state != DocState::Draft {
            return Err(Error::new(
                ErrorCode::BlockedDo,
                "only a draft DO can be asked",
            ));
        }
        let payload = format!("{{\"doc_id\":{},\"ver\":{}}}", id.get(), row.current_ver);
        self.asks
            .open(AskOpen::new(AskKind::Do, chat_jid, payload))
            .await
    }

    /// `POST /dos/{id}/approve`: moves draft DO `id` to `ISSUED` and audits the sender in the same txn.
    /// An `ISSUED` or `SENT` DO returns its stored ref with no write.
    pub async fn approve(&self, ctx: &WriteCtx, id: DocId) -> Result<DocRef, Error> {
        if ctx.actor.trim().is_empty() {
            return Err(Error::new(
                ErrorCode::Validation,
                "approve needs the sender",
            ));
        }
        let mut tx = self.db.tx().await?;
        let row = self.read_do(&mut tx, id).await?;
        match row.state {
            DocState::Draft => {}
            DocState::Issued | DocState::Sent => return Ok(DocRef::new(id, row.version)),
            _ => {
                return Err(Error::new(
                    ErrorCode::BlockedDo,
                    "a superseded DO cannot be approved",
                ));
            }
        }
        let version = self.store.mark_issued(&mut tx, id, row.version).await?;
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            ctx.actor.clone(),
            ctx.source,
            "do.approve",
            "doc",
            id.get().to_string(),
            version,
        );
        event.before = Some(r#"{"state":"DRAFT"}"#.into());
        event.after = Some(r#"{"state":"ISSUED"}"#.into());
        event.msg_id = ctx.msg_id.clone();
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;
        Ok(DocRef::new(id, version))
    }

    /// Locks and reads DO `id`; `NOT_FOUND` when there is no doc or it is not a DO.
    async fn read_do(&self, tx: &mut Box<dyn Tx>, id: DocId) -> Result<DoRow, Error> {
        match self.store.lock_and_read(tx, id).await? {
            Some(row) if row.kind == DocKind::Do => Ok(row),
            _ => Err(Error::new(ErrorCode::NotFound, "no DO with this id")),
        }
    }
}
