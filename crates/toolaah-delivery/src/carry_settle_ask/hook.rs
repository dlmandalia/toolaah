//! The SQL `CarrySettleAskHook` and the filling-delivery expiry (FR-56, FR-158, FR-159;
//! 04-lld/10-delta-v053-txn.md §3; F8 `trade → series → ask → outbox`). Never stamps, never writes
//! a note or an event, never commits.

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, FieldErr, Param, Tx, WriteCtx};
use toolaah_types::{IssuerId, Qty, TradeId};

use crate::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};

/// Upserts the ASK series row of `$1` (issuer) for the current IST FY, labelled `YY-YY` like the
/// CN/DN series (FY from 1 Apr). ADR-020 §1 upsert; the next statement locks it.
pub const ASK_SERIES_UPSERT_SQL: &str = "INSERT INTO series (issuer_id, kind, fy, next_no) VALUES ($1, 'ASK', to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY'), 1) ON CONFLICT (issuer_id, kind, fy) DO NOTHING";

/// Locks the ASK series row of `$1` and reads `next_no` (F8 `series` slot).
pub const ASK_SERIES_LOCK_SQL: &str = "SELECT next_no FROM series WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY') FOR UPDATE";

/// Plain read: the OPEN `carry_settle` ask of trade `$1` (text), if any. Under the caller's trade
/// lock no other writer can open one in between.
pub const ASK_OPEN_EXISTS_SQL: &str = "SELECT id FROM ask WHERE kind = 'carry_settle' AND state = 'OPEN' AND payload->>'trade_id' = $1";

/// Moves the locked ASK series of `$1` on by one; run only when the ask will be inserted.
pub const ASK_SERIES_BUMP_SQL: &str = "UPDATE series SET next_no = next_no + 1, version = version + 1, updated_at = now() WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY')";

/// Inserts the OPEN ask: `$1` q_no, `$2` LKS Delivery chat_jid, `$3` trade id, `$4` short qty e4.
/// 0 rows when the trade already has its OPEN ask (0210 unique index).
pub const ASK_INSERT_SQL: &str = "INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ($1, 'carry_settle', $2, jsonb_build_object('trade_id', $3::bigint, 'short_qty_e4', $4::bigint), 'OPEN') ON CONFLICT ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN' DO NOTHING";

/// The M22 `wa_reply` row for a newly inserted ask: `$1` chat_jid, `$2` q_no, `$3` trade id, `$4`
/// short qty e4. The text equals `toolaah_notify::carry_settle_ask::carry_settle_ask_text` for the
/// trade's ref and its commodity's base unit; the qty is trimmed with `numeric`, never a float.
pub const ASK_OUTBOX_SQL: &str = "INSERT INTO outbox (kind, payload) SELECT 'wa_reply', jsonb_build_object('chat_jid', $1::text, 'reply_to', NULL, 'text', $2::text || ' Short on ' || btrim(t.ref) || ': ' || trim_scale($4::bigint / 10000.0)::text || ' ' || btrim(c.base_unit) || '. Reply \"' || $2::text || ' carry\" or \"' || $2::text || ' settle\".') FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $3";

/// The filling-delivery EXPIRED write (txn.md §3): `$1` is the trade id as text. The only EXPIRED
/// writer for `carry_settle`; the delivery path runs it at the `ask` slot when `pending <= 0`.
pub const EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL: &str = "UPDATE ask SET state = 'EXPIRED', version = version + 1, updated_at = now() WHERE kind = 'carry_settle' AND payload->>'trade_id' = $1 AND state = 'OPEN'";

/// Required on every other ask-expiry statement (txn.md §3 M2; CR-063): neither a `carry_settle`
/// nor a `net_fix` ask expires by age. A `carry_settle` ask expires only by
/// [`expire_carry_settle_ask_on_fill`] or the net fill writer (`NET_ASK_EXPIRE_SQL`).
pub const ASK_EXPIRY_EXCLUDE_CARRY_SETTLE: &str = "AND kind NOT IN ('carry_settle','net_fix')";

/// `Q-` + at least 3 zero-padded digits, as `toolaah_asks::format_q_no`.
pub fn format_q_no(n: u64) -> String {
    format!("Q-{n:03}")
}

/// The OPEN `carry_settle` ask hook in SQL, posting to the LKS Delivery chat. `q_no` comes from the
/// ASK series of `issuer_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlCarrySettleAskHook {
    chat_jid: String,
    issuer_id: IssuerId,
}

impl SqlCarrySettleAskHook {
    /// Hook posting to `chat_jid` (the LKS Delivery group) with q_no from the ASK series of
    /// `issuer_id`.
    pub fn new(chat_jid: impl Into<String>, issuer_id: IssuerId) -> SqlCarrySettleAskHook {
        SqlCarrySettleAskHook {
            chat_jid: chat_jid.into(),
            issuer_id,
        }
    }
}

#[async_trait]
impl CarrySettleAskHook for SqlCarrySettleAskHook {
    /// In the caller's transaction, after its trade lock: series upsert and lock, OPEN-ask check,
    /// series bump, ask insert, outbox insert (txn.md §3). `AlreadyOpen` writes no ask, no outbox
    /// row and does not move the series. If the insert still hits the unique index (it cannot under
    /// the trade lock), the number is skipped, never reused. A short qty <= 0 is `VALIDATION` with no
    /// statement run.
    async fn open_ask(
        &self,
        tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        trade_id: TradeId,
        short_qty: Qty,
    ) -> Result<AskOpen, Error> {
        if short_qty.e4() <= 0 {
            let mut e = Error::new(
                ErrorCode::Validation,
                "carry/settle ask needs a short above 0",
            );
            e.fields.push(FieldErr::new("short_qty", "positive"));
            return Err(e);
        }
        let issuer = [Param::I64(self.issuer_id.get())];
        let trade_text = Param::Text(trade_id.get().to_string().into());
        tx.execute(ASK_SERIES_UPSERT_SQL, &issuer).await?;
        let next = tx
            .fetch_i64(ASK_SERIES_LOCK_SQL, &issuer)
            .await?
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "ASK series has no next number"))?;
        if tx
            .fetch_i64(ASK_OPEN_EXISTS_SQL, std::slice::from_ref(&trade_text))
            .await?
            .is_some()
        {
            return Ok(AskOpen::AlreadyOpen);
        }
        tx.execute(ASK_SERIES_BUMP_SQL, &issuer).await?;
        let q_no = Param::Text(format_q_no(next).into());
        let jid = Param::Text(self.chat_jid.clone().into());
        let trade = Param::I64(trade_id.get());
        let qty = Param::I64(short_qty.e4());
        let inserted = tx
            .execute(
                ASK_INSERT_SQL,
                &[q_no.clone(), jid.clone(), trade.clone(), qty.clone()],
            )
            .await?;
        if inserted != 1 {
            return Ok(AskOpen::AlreadyOpen);
        }
        tx.execute(ASK_OUTBOX_SQL, &[jid, q_no, trade, qty]).await?;
        Ok(AskOpen::Opened)
    }
}

/// Expires the OPEN `carry_settle` ask of `trade_id` in the caller's filling-delivery transaction
/// (txn.md §3), at the `ask` slot, when the delivery leaves `pending <= 0`. Returns the rows
/// expired (0 or 1). Never commits.
pub async fn expire_carry_settle_ask_on_fill(
    tx: &mut Box<dyn Tx>,
    trade_id: TradeId,
) -> Result<u64, Error> {
    tx.execute(
        EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL,
        &[Param::Text(trade_id.get().to_string().into())],
    )
    .await
}
