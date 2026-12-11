//! Ack/post txn (txn §3; L2, L8, L9, R2-1, R2-6; FR-143, FR-146). Reads the outbox row unlocked (it
//! must exist, terminal `UNKNOWN` included), locks `booking_post`, replays POSTED/DROPPED (NFR-17),
//! else revalidates F6 + `dup_key` excluding its own trade. Conflict: ACKED + a new ask. Else, in
//! `SAVEPOINT post_trade`, CAS POSTED then one trade; a 0-row CAS is NFR-17 with no trade, a 23505
//! rolls back to the savepoint and parks ACKED + ask without re-locking. Both branches then set the
//! acked outbox row DONE (`UNKNOWN -> DONE` too), retire other live rows of the `idem_key`, and run
//! the `ledger_head` step. Clerk mark-sent and ask-answer reuse the locked half.

use toolaah_clock::Clock;
use toolaah_types::{AskId, OutboxId, TradeId};

use super::super::{
    ACKABLE, AckInfo, AckKind, BookingPost, BookingPostError, BookingPostId, BookingPostStore,
    BpPatch, BpResult, BpState, OutboxState,
};

/// `POST /v1/wa/outbox/{id}/ack` (-api.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceAck {
    pub outbox_id: OutboxId,
}

/// What an ack, mark-sent or ask answer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AckOutcome {
    /// POSTED with its one trade.
    Posted {
        id: BookingPostId,
        trade_id: TradeId,
    },
    /// F6 or `dup_key` conflict: ACKED with a new OPEN ask; Ok-side (200).
    F6Conflict { id: BookingPostId, ask_id: AskId },
    /// Already POSTED/DROPPED, or the CAS lost: the first result, nothing written (NFR-17, L2).
    Replay {
        id: BookingPostId,
        state: BpState,
        trade_id: Option<TradeId>,
    },
    /// No booking outbox row with that id: audit only, `posted: false`.
    Unlinked,
}

const SP: &str = "post_trade";

/// Device ack in `tx`; `ack_at` is `clock.now_utc()`.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    clock: &dyn Clock,
    ack: DeviceAck,
) -> BpResult<AckOutcome> {
    let Some(row) = store.outbox_row(tx, ack.outbox_id).await? else {
        return Ok(AckOutcome::Unlinked);
    };
    let bp = store
        .lock_bp(tx, row.booking_post_id)
        .await?
        .ok_or(BookingPostError::Guard("bp_missing"))?;
    if bp.state.is_final() {
        return replay(store, tx, &bp).await;
    }
    let info = AckInfo {
        kind: AckKind::Device,
        outbox_id: Some(row.id),
        acked_by: None,
        at: clock.now_utc(),
        seen_in_group: None,
    };
    post_locked(store, tx, bp, Some(info), Some(row.id)).await
}

/// The NFR-17 first result of a row already past its last edge.
pub async fn replay<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: &BookingPost,
) -> BpResult<AckOutcome> {
    Ok(AckOutcome::Replay {
        id: bp.id,
        state: bp.state,
        trade_id: store.trade_of(tx, bp.id).await?,
    })
}

/// After the `booking_post` lock: revalidate, then POSTED + trade or ACKED + ask, then the outbox
/// step (`done` to DONE, other live rows RETIRED) and `ledger_head`. `ack` is `None` when the ack
/// columns are already set (ask answer).
pub async fn post_locked<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: BookingPost,
    ack: Option<AckInfo>,
    done: Option<OutboxId>,
) -> BpResult<AckOutcome> {
    let out = if store.conflict(tx, &bp).await? {
        park(store, tx, &bp, ack).await?
    } else {
        store.savepoint(tx, SP).await?;
        let mut patch = BpPatch::to(BpState::Posted);
        patch.posted_at = Some(ack.as_ref().map_or(store.txn_now(tx), |a| a.at));
        patch.ack = ack.clone();
        match store.cas(tx, bp.id, &ACKABLE, bp.version, patch).await? {
            None => {
                store.release(tx, SP).await?;
                return replay(store, tx, &bp).await;
            }
            Some(posted) => match store.insert_trade(tx, &posted).await? {
                Some(trade_id) => {
                    store.release(tx, SP).await?;
                    store.allocate(tx, trade_id).await?;
                    AckOutcome::Posted {
                        id: bp.id,
                        trade_id,
                    }
                }
                None => {
                    store.rollback_to(tx, SP).await?;
                    store.release(tx, SP).await?;
                    park(store, tx, &bp, ack).await?
                }
            },
        }
    };
    if let Some(id) = done {
        store
            .set_outbox(
                tx,
                id,
                &[OutboxState::Claimed, OutboxState::Unknown],
                OutboxState::Done,
                None,
            )
            .await?;
    }
    store.retire_live(tx, &bp.idem_key, done).await?;
    store.ledger_head(tx).await?;
    Ok(out)
}

/// CAS to ACKED, then the old OPEN ask to EXPIRED and a new ask (C-2).
pub async fn park<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: &BookingPost,
    ack: Option<AckInfo>,
) -> BpResult<AckOutcome> {
    let mut patch = BpPatch::to(BpState::Acked);
    patch.ack = ack;
    store
        .cas(tx, bp.id, &ACKABLE, bp.version, patch)
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    if let Some(old) = store.open_ask(tx, bp.id).await? {
        store.expire_ask(tx, old).await?;
    }
    let ask_id = store.insert_ask(tx, Some(bp.id)).await?;
    Ok(AckOutcome::F6Conflict { id: bp.id, ask_id })
}

/// The ack/post txn in SQL. POSTED path: `booking_post < trade < allocation < series < outbox <
/// ledger_head`; ACKED path: `booking_post < ask < outbox < ledger_head` (txn §1 case (a)).
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};
    use toolaah_clock::UtcTime;
    use toolaah_types::{AskId, OutboxId, TradeId};

    use super::super::super::{
        AckInfo, AckKind, BookingPostError, BookingPostId, BpResult, BpState,
    };
    use super::super::{db, is_unique, state};
    use super::{AckOutcome, DeviceAck};

    /// The locked row as the txn needs it.
    #[derive(Clone, Debug)]
    pub struct Locked {
        pub id: BookingPostId,
        pub state: BpState,
        pub version: i32,
        pub idem_key: String,
    }

    /// Device ack in `tx`.
    pub async fn run(
        tx: &mut Transaction<'_, Postgres>,
        ack: DeviceAck,
        at: UtcTime,
    ) -> BpResult<AckOutcome> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT booking_post_id FROM outbox WHERE id = $1 AND kind = 'booking_post'",
        )
        .bind(ack.outbox_id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((bp_id,)) = row else {
            return Ok(AckOutcome::Unlinked);
        };
        let bp = lock(tx, BookingPostId::new(bp_id)).await?;
        if bp.state.is_final() {
            return replay(tx, &bp).await;
        }
        let info = AckInfo {
            kind: AckKind::Device,
            outbox_id: Some(ack.outbox_id),
            acked_by: None,
            at,
            seen_in_group: None,
        };
        post_locked(tx, &bp, Some(info), Some(ack.outbox_id)).await
    }

    /// `booking_post FOR NO KEY UPDATE` (L9).
    pub async fn lock(tx: &mut Transaction<'_, Postgres>, id: BookingPostId) -> BpResult<Locked> {
        let row: Option<(String, i32, String)> = sqlx::query_as(
            "SELECT state, version, idem_key FROM booking_post WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(id.get())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some((cur, version, idem_key)) = row else {
            return Err(BookingPostError::Guard("bp_missing"));
        };
        Ok(Locked {
            id,
            state: state(&cur)?,
            version,
            idem_key,
        })
    }

    /// The NFR-17 first result.
    pub async fn replay(tx: &mut Transaction<'_, Postgres>, bp: &Locked) -> BpResult<AckOutcome> {
        let trade: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM trade WHERE booking_post_id = $1")
                .bind(bp.id.get())
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        Ok(AckOutcome::Replay {
            id: bp.id,
            state: bp.state,
            trade_id: trade.map(|(t,)| TradeId::new(t)),
        })
    }

    /// After the lock: revalidate, POSTED + trade or ACKED + ask, then outbox and `ledger_head`.
    pub async fn post_locked(
        tx: &mut Transaction<'_, Postgres>,
        bp: &Locked,
        ack: Option<AckInfo>,
        done: Option<OutboxId>,
    ) -> BpResult<AckOutcome> {
        let (conflict,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM trade t JOIN booking_post b ON b.id = $1 \
             WHERE t.dup_key = b.dup_key AND t.dup_ord = b.dup_seq AND NOT t.void \
             AND t.booking_post_id IS DISTINCT FROM b.id) \
             OR NOT EXISTS (SELECT 1 FROM booking_post b WHERE b.id = $1 \
             AND b.payload_sha256 = sha256(convert_to(b.payload::text, 'UTF8')))",
        )
        .bind(bp.id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        let out = if conflict {
            park(tx, bp, ack.as_ref()).await?
        } else {
            sqlx::query("SAVEPOINT post_trade")
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            let cas: Option<(i32,)> = sqlx::query_as(
                "UPDATE booking_post SET state = 'POSTED', version = version + 1, \
                 posted_at = clock_timestamp(), \
                 ack_kind = COALESCE($3, ack_kind), ack_outbox_id = COALESCE($4, ack_outbox_id), \
                 acked_by = COALESCE($5, acked_by), seen_in_group = COALESCE($6, seen_in_group), \
                 ack_at = COALESCE(to_timestamp($7::double precision / 1000000), ack_at) \
                 WHERE id = $1 AND version = $2 \
                 AND state IN ('SENDING', 'SEND_UNKNOWN', 'HELD_UNPOSTED', 'ACKED') RETURNING version",
            )
            .bind(bp.id.get())
            .bind(bp.version)
            .bind(ack.as_ref().map(|a| kind(a.kind)))
            .bind(ack.as_ref().and_then(|a| a.outbox_id).map(OutboxId::get))
            .bind(ack.as_ref().and_then(|a| a.acked_by.clone()))
            .bind(ack.as_ref().and_then(|a| a.seen_in_group))
            .bind(ack.as_ref().map(|a| a.at.unix_micros()))
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            match cas {
                None => {
                    sqlx::query("RELEASE SAVEPOINT post_trade")
                        .execute(&mut **tx)
                        .await
                        .map_err(db)?;
                    return replay(tx, bp).await;
                }
                Some(_) => {
                    let trade: Result<(i64,), sqlx::Error> = sqlx::query_as(
                        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, \
                         commodity_id, qty, tax_profile, price_state, serial, ref, source, \
                         trade_day, dup_key, dup_ord, booking_post_id) \
                         SELECT r.side, r.trade_type, r.pricing_type, r.counterparty_id, \
                         r.commodity_id, r.qty, r.tax_profile, r.price_state, r.serial, r.ref, \
                         'wa', b.trade_day, b.dup_key, b.dup_seq, b.id \
                         FROM booking_post b, jsonb_populate_record(NULL::trade, b.payload -> 'trade') r \
                         WHERE b.id = $1 RETURNING id",
                    )
                    .bind(bp.id.get())
                    .fetch_one(&mut **tx)
                    .await;
                    match trade {
                        Ok((trade_id,)) => {
                            sqlx::query("RELEASE SAVEPOINT post_trade")
                                .execute(&mut **tx)
                                .await
                                .map_err(db)?;
                            allocate(tx, trade_id).await?;
                            AckOutcome::Posted {
                                id: bp.id,
                                trade_id: TradeId::new(trade_id),
                            }
                        }
                        Err(e) if is_unique(&e) => {
                            sqlx::query("ROLLBACK TO SAVEPOINT post_trade")
                                .execute(&mut **tx)
                                .await
                                .map_err(db)?;
                            park(tx, bp, ack.as_ref()).await?
                        }
                        Err(e) => {
                            return Err(db(e));
                        }
                    }
                }
            }
        };
        finish(tx, bp, done).await?;
        Ok(out)
    }

    /// CAS ACKED, old OPEN ask EXPIRED, new ask.
    pub async fn park(
        tx: &mut Transaction<'_, Postgres>,
        bp: &Locked,
        ack: Option<&AckInfo>,
    ) -> BpResult<AckOutcome> {
        let cas: Option<(i32,)> = sqlx::query_as(
            "UPDATE booking_post SET state = 'ACKED', version = version + 1, \
             ack_kind = COALESCE($3, ack_kind), ack_outbox_id = COALESCE($4, ack_outbox_id), \
             acked_by = COALESCE($5, acked_by), seen_in_group = COALESCE($6, seen_in_group), \
             ack_at = COALESCE(to_timestamp($7::double precision / 1000000), ack_at) \
             WHERE id = $1 AND version = $2 \
             AND state IN ('SENDING', 'SEND_UNKNOWN', 'HELD_UNPOSTED', 'ACKED') RETURNING version",
        )
        .bind(bp.id.get())
        .bind(bp.version)
        .bind(ack.map(|a| kind(a.kind)))
        .bind(ack.and_then(|a| a.outbox_id).map(OutboxId::get))
        .bind(ack.and_then(|a| a.acked_by.clone()))
        .bind(ack.and_then(|a| a.seen_in_group))
        .bind(ack.map(|a| a.at.unix_micros()))
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if cas.is_none() {
            return Err(BookingPostError::State { cur: bp.state });
        }
        sqlx::query(
            "UPDATE ask SET state = 'EXPIRED', version = version + 1, updated_at = clock_timestamp() \
             WHERE claim_key = $1 AND state = 'OPEN'",
        )
        .bind(&bp.idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let (ask_id,): (i64,) = sqlx::query_as(
            "INSERT INTO ask (q_no, kind, chat_jid, payload, state, claim_key) \
             SELECT 'bp-' || b.id || '-' || b.version, 'dup', b.chat_jid, b.payload, 'OPEN', \
             b.idem_key FROM booking_post b WHERE b.id = $1 RETURNING id",
        )
        .bind(bp.id.get())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        Ok(AckOutcome::F6Conflict {
            id: bp.id,
            ask_id: AskId::new(ask_id),
        })
    }

    /// The allocation and series slots of the new trade (F8); re-allot runs after COMMIT (F7).
    async fn allocate(tx: &mut Transaction<'_, Postgres>, trade_id: i64) -> BpResult<()> {
        sqlx::query("SELECT id FROM allocation WHERE trade_id = $1 ORDER BY id FOR UPDATE")
            .bind(trade_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query("SELECT id FROM series WHERE kind = 'trade' ORDER BY id FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(())
    }

    /// Outbox at its slot in both branches (L8), then `ledger_head`.
    async fn finish(
        tx: &mut Transaction<'_, Postgres>,
        bp: &Locked,
        done: Option<OutboxId>,
    ) -> BpResult<()> {
        sqlx::query(
            "SELECT id FROM outbox WHERE idem_key = $1 AND kind = 'booking_post' \
             ORDER BY id FOR UPDATE",
        )
        .bind(&bp.idem_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE outbox SET state = 'DONE', claim_until = NULL \
             WHERE id = $1 AND state IN ('CLAIMED', 'UNKNOWN')",
        )
        .bind(done.map(OutboxId::get))
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE outbox SET state = 'RETIRED', claim_until = NULL WHERE idem_key = $1 \
             AND kind = 'booking_post' AND state IN ('NEW', 'CLAIMED') AND id IS DISTINCT FROM $2",
        )
        .bind(&bp.idem_key)
        .bind(done.map(OutboxId::get))
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(())
    }

    fn kind(k: AckKind) -> &'static str {
        match k {
            AckKind::Device => "device",
            AckKind::Clerk => "clerk",
        }
    }
}
