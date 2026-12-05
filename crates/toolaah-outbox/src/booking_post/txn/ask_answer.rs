//! Ask-answer txn (txn §5 L3; -table.md §1 R3-3b; M20 reads the ask unlocked, then calls this):
//! `booking_post` first, then trade, ask, outbox, `ledger_head` (txn §1 case (d)). "same" revalidates
//! F6 + `dup_key`, then POSTED + trade or stays ACKED with a new ask. "distinct" bumps `dup_seq + 1`
//! (the only `dup_seq` change), then follows "same". An expired or stale ask, or a second F6 change,
//! stays ACKED with a new ask: never a silent post, drop or resend.

use toolaah_types::{AskId, TradeId};

use super::super::{
    BookingPost, BookingPostError, BookingPostId, BookingPostStore, BpPatch, BpResult, BpState,
};
use super::ack_post::{self, AckOutcome};

/// The clerk's answer to a `booking_post_f6` ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Same booking as the trade it collided with.
    Same,
    /// A distinct booking: takes the next `dup_seq`.
    Distinct,
}

/// One answered ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskAnswer {
    pub id: BookingPostId,
    pub ask_id: AskId,
    pub answer: Answer,
}

const SP: &str = "post_trade";

/// Answers the ask in `tx`.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    req: AskAnswer,
) -> BpResult<AckOutcome> {
    let mut bp = store
        .lock_bp(tx, req.id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))?;
    if bp.state.is_final() {
        return ack_post::replay(store, tx, &bp).await;
    }
    if bp.state != BpState::Acked {
        return Err(BookingPostError::State { cur: bp.state });
    }
    if store.open_ask(tx, bp.id).await? != Some(req.ask_id) {
        return reask(store, tx, &bp).await;
    }
    if req.answer == Answer::Distinct {
        let mut patch = BpPatch::to(BpState::Acked);
        patch.dup_seq = Some(bp.dup_seq + 1);
        bp = store
            .cas(tx, bp.id, &[BpState::Acked], bp.version, patch)
            .await?
            .ok_or(BookingPostError::State { cur: bp.state })?;
    }
    if store.conflict(tx, &bp).await? {
        return reask(store, tx, &bp).await;
    }
    store.savepoint(tx, SP).await?;
    let mut patch = BpPatch::to(BpState::Posted);
    patch.posted_at = Some(store.clock_timestamp());
    let posted = store
        .cas(tx, bp.id, &[BpState::Acked], bp.version, patch)
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    let Some(trade_id) = store.insert_trade(tx, &posted).await? else {
        store.rollback_to(tx, SP).await?;
        store.release(tx, SP).await?;
        return reask(store, tx, &bp).await;
    };
    store.release(tx, SP).await?;
    store.answer_ask(tx, req.ask_id).await?;
    finish(store, tx, &bp, trade_id).await
}

async fn finish<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: &BookingPost,
    trade_id: TradeId,
) -> BpResult<AckOutcome> {
    store.retire_live(tx, &bp.idem_key, None).await?;
    store.ledger_head(tx).await?;
    Ok(AckOutcome::Posted {
        id: bp.id,
        trade_id,
    })
}

/// Stays ACKED: `version + 1`, old ask EXPIRED, new ask.
async fn reask<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: &BookingPost,
) -> BpResult<AckOutcome> {
    let out = ack_post::park(store, tx, bp, None).await?;
    store.retire_live(tx, &bp.idem_key, None).await?;
    store.ledger_head(tx).await?;
    Ok(out)
}

/// Ask-answer in SQL: `booking_post < trade < ask < outbox < ledger_head` (case (d)).
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_types::TradeId;

    use super::super::super::{BookingPostError, BpResult, BpState};
    use super::super::ack_post::AckOutcome;
    use super::super::{db, is_unique, state};
    use super::{Answer, AskAnswer};

    /// Answers the ask in `tx`.
    pub async fn run(tx: &mut Transaction<'_, Postgres>, req: AskAnswer) -> BpResult<AckOutcome> {
        let row: Option<(String, i32, String)> = sqlx::query_as(
            "SELECT state, version, idem_key FROM booking_post WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(req.id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((cur, mut version, idem_key)) = row else {
            return Err(BookingPostError::Guard("bp_missing"));
        };
        let cur = state(&cur)?;
        if cur.is_final() {
            let trade: Option<(i64,)> =
                sqlx::query_as("SELECT id FROM trade WHERE booking_post_id = $1")
                    .bind(req.id.get())
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(db)?;
            return Ok(AckOutcome::Replay {
                id: req.id,
                state: cur,
                trade_id: trade.map(|(t,)| TradeId::new(t)),
            });
        }
        if cur != BpState::Acked {
            return Err(BookingPostError::State { cur });
        }
        let (open,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM ask WHERE id = $1 AND claim_key = $2 AND state = 'OPEN')",
        )
        .bind(req.ask_id.get())
        .bind(&idem_key)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if !open {
            return reask(tx, req, version, &idem_key).await;
        }
        if req.answer == Answer::Distinct {
            let (next,): (i32,) = sqlx::query_as(
                "UPDATE booking_post SET dup_seq = dup_seq + 1, version = version + 1 \
                 WHERE id = $1 AND version = $2 AND state = 'ACKED' RETURNING version",
            )
            .bind(req.id.get())
            .bind(version)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            version = next;
        }
        let (conflict,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM trade t JOIN booking_post b ON b.id = $1 \
             WHERE t.dup_key = b.dup_key AND t.dup_ord = b.dup_seq AND NOT t.void \
             AND t.booking_post_id IS DISTINCT FROM b.id)",
        )
        .bind(req.id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if conflict {
            return reask(tx, req, version, &idem_key).await;
        }
        sqlx::query("SAVEPOINT post_trade")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "UPDATE booking_post SET state = 'POSTED', posted_at = clock_timestamp(), \
             version = version + 1 WHERE id = $1 AND version = $2 AND state = 'ACKED'",
        )
        .bind(req.id.get())
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let trade: Result<(i64,), sqlx::Error> = sqlx::query_as(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, \
             qty, tax_profile, price_state, serial, ref, source, trade_day, dup_key, dup_ord, \
             booking_post_id) SELECT r.side, r.trade_type, r.pricing_type, r.counterparty_id, \
             r.commodity_id, r.qty, r.tax_profile, r.price_state, r.serial, r.ref, 'wa', \
             b.trade_day, b.dup_key, b.dup_seq, b.id \
             FROM booking_post b, jsonb_populate_record(NULL::trade, b.payload -> 'trade') r \
             WHERE b.id = $1 RETURNING id",
        )
        .bind(req.id.get())
        .fetch_one(&mut **tx)
        .await;
        let trade_id = match trade {
            Ok((t,)) => {
                sqlx::query("RELEASE SAVEPOINT post_trade")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                t
            }
            Err(e) if is_unique(&e) => {
                sqlx::query("ROLLBACK TO SAVEPOINT post_trade")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                return reask(tx, req, version, &idem_key).await;
            }
            Err(e) => {
                return Err(db(e));
            }
        };
        sqlx::query(
            "UPDATE ask SET state = 'ANSWERED', version = version + 1, \
             updated_at = clock_timestamp() WHERE id = $1 AND state = 'OPEN'",
        )
        .bind(req.ask_id.get())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        tail(tx, &idem_key).await?;
        Ok(AckOutcome::Posted {
            id: req.id,
            trade_id: TradeId::new(trade_id),
        })
    }

    /// Stays ACKED with a new ask.
    async fn reask(
        tx: &mut Transaction<'_, Postgres>,
        req: AskAnswer,
        version: i32,
        idem_key: &str,
    ) -> BpResult<AckOutcome> {
        sqlx::query(
            "UPDATE booking_post SET version = version + 1 \
             WHERE id = $1 AND version = $2 AND state = 'ACKED'",
        )
        .bind(req.id.get())
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE ask SET state = 'EXPIRED', version = version + 1, \
             updated_at = clock_timestamp() WHERE claim_key = $1 AND state = 'OPEN'",
        )
        .bind(idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let (ask_id,): (i64,) = sqlx::query_as(
            "INSERT INTO ask (q_no, kind, chat_jid, payload, state, claim_key) \
             SELECT 'bp-' || b.id || '-' || b.version, 'dup', b.chat_jid, b.payload, 'OPEN', \
             b.idem_key FROM booking_post b WHERE b.id = $1 RETURNING id",
        )
        .bind(req.id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        tail(tx, idem_key).await?;
        Ok(AckOutcome::F6Conflict {
            id: req.id,
            ask_id: toolaah_types::AskId::new(ask_id),
        })
    }

    /// Outbox, then `ledger_head`.
    async fn tail(tx: &mut Transaction<'_, Postgres>, idem_key: &str) -> BpResult<()> {
        sqlx::query(
            "UPDATE outbox SET state = 'RETIRED', claim_until = NULL WHERE idem_key = $1 \
             AND kind = 'booking_post' AND state IN ('NEW', 'CLAIMED')",
        )
        .bind(idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(())
    }
}
