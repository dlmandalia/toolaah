//! Intent txn (txn §2, on confirm; FR-142, R2-12): one `SENDING` row with `attempt_seq = 1` and
//! `trade_day = Clock::today_ist`, plus its first outbox row, in one txn. No trade write (FR-143).
//! 23505 on the insert is NFR-17 when the `idem_key` is the same, else hold + ask (W8).

use toolaah_clock::Clock;
use toolaah_types::{AskId, OutboxId};

use super::super::{BookingPostId, BookingPostStore, BpResult, BpState, NewBookingPost, NewOutbox};

/// A confirmed booking to post (M09 save).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewIntent {
    /// NFR-17 key: f(msg_claim key | confirm id).
    pub idem_key: String,
    pub dup_key: Vec<u8>,
    /// The LKS group.
    pub chat_jid: String,
    /// The group message, valid JSON.
    pub payload: String,
    /// The `msg_claim` row the save holds; fenced `FOR SHARE` under Postgres.
    pub msg_claim_key: String,
}

/// What an intent did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntentOutcome {
    /// New row `SENDING` and outbox attempt 1 `NEW`.
    Created {
        id: BookingPostId,
        outbox_id: OutboxId,
    },
    /// Same `idem_key` again: the first result, nothing written (NFR-17).
    Replay { id: BookingPostId, state: BpState },
    /// Same `dup_key`, other `idem_key`: held with an ask, no row (W8).
    DupHeld { ask_id: AskId },
}

const SP: &str = "bp_insert";

/// Runs the intent in `tx`.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    clock: &dyn Clock,
    req: NewIntent,
) -> BpResult<IntentOutcome> {
    store.savepoint(tx, SP).await?;
    let new = NewBookingPost {
        idem_key: req.idem_key.clone(),
        dup_key: req.dup_key.clone(),
        chat_jid: req.chat_jid,
        payload: req.payload,
        trade_day: clock.today_ist(),
    };
    let Some(id) = store.insert_bp(tx, new).await? else {
        store.rollback_to(tx, SP).await?;
        store.release(tx, SP).await?;
        if let Some(first) = store.bp_by_idem(tx, &req.idem_key).await? {
            return Ok(IntentOutcome::Replay {
                id: first.id,
                state: first.state,
            });
        }
        let holder = store.bp_by_dup(tx, &req.dup_key, 0).await?.map(|b| b.id);
        let ask_id = store.insert_ask(tx, holder).await?;
        store.ledger_head(tx).await?;
        return Ok(IntentOutcome::DupHeld { ask_id });
    };
    store.release(tx, SP).await?;
    let not_before = store.txn_now(tx);
    let outbox_id = store
        .insert_outbox(
            tx,
            NewOutbox {
                booking_post_id: id,
                attempt_no: 1,
                idem_key: req.idem_key,
                not_before,
            },
        )
        .await?;
    store.ledger_head(tx).await?;
    Ok(IntentOutcome::Created { id, outbox_id })
}

/// The intent in SQL (F8: `msg_claim < booking_post < ask | outbox < ledger_head`).
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_clock::IstDate;
    use toolaah_types::{AskId, OutboxId};

    use super::super::super::{BookingPostId, BpResult};
    use super::super::{db, is_unique, ist, state};
    use super::{IntentOutcome, NewIntent};

    /// Runs the intent in `tx` with the confirm's `trade_day`.
    pub async fn run(
        tx: &mut Transaction<'_, Postgres>,
        req: &NewIntent,
        trade_day: IstDate,
    ) -> BpResult<IntentOutcome> {
        sqlx::query("SELECT key FROM msg_claim WHERE key = $1 FOR SHARE")
            .bind(&req.msg_claim_key)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query("SAVEPOINT bp_insert")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let inserted: Result<(i64,), sqlx::Error> = sqlx::query_as(
            "INSERT INTO booking_post (idem_key, dup_key, state, attempt_seq, chat_jid, \
             trade_day, payload, payload_sha256) VALUES ($1, $2, 'SENDING', 1, $3, $4::date, \
             $5::jsonb, sha256(convert_to($5, 'UTF8'))) RETURNING id",
        )
        .bind(&req.idem_key)
        .bind(&req.dup_key)
        .bind(&req.chat_jid)
        .bind(ist(trade_day))
        .bind(&req.payload)
        .fetch_one(&mut **tx)
        .await;
        match inserted {
            Ok((id,)) => {
                sqlx::query("RELEASE SAVEPOINT bp_insert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                let (outbox_id,): (i64,) = sqlx::query_as(
                    "INSERT INTO outbox (kind, payload, booking_post_id, attempt_no, idem_key, \
                     state) VALUES ('booking_post', $1::jsonb, $2, 1, $3, 'NEW') RETURNING id",
                )
                .bind(&req.payload)
                .bind(id)
                .bind(&req.idem_key)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                ledger(tx).await?;
                Ok(IntentOutcome::Created {
                    id: BookingPostId::new(id),
                    outbox_id: OutboxId::new(outbox_id),
                })
            }
            Err(e) if is_unique(&e) => {
                sqlx::query("ROLLBACK TO SAVEPOINT bp_insert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                let first: Option<(i64, String)> =
                    sqlx::query_as("SELECT id, state FROM booking_post WHERE idem_key = $1")
                        .bind(&req.idem_key)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(db)?;
                if let Some((id, cur)) = first {
                    return Ok(IntentOutcome::Replay {
                        id: BookingPostId::new(id),
                        state: state(&cur)?,
                    });
                }
                let (ask_id,): (i64,) = sqlx::query_as(
                    "INSERT INTO ask (q_no, kind, chat_jid, payload, state) \
                     VALUES ('bp-' || $1, 'dup', $2, $3::jsonb, 'OPEN') RETURNING id",
                )
                .bind(&req.idem_key)
                .bind(&req.chat_jid)
                .bind(&req.payload)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                ledger(tx).await?;
                Ok(IntentOutcome::DupHeld {
                    ask_id: AskId::new(ask_id),
                })
            }
            Err(e) => Err(db(e)),
        }
    }

    /// The `ledger_head` slot; the FR-2 event is appended under it by the ledger writer.
    async fn ledger(tx: &mut Transaction<'_, Postgres>) -> BpResult<()> {
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(())
    }
}
