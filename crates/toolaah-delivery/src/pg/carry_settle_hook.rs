//! `PgCarrySettleAskHook`: the carry/settle ask hook with the LKS Delivery JID and the issuer read
//! from `Settings` on every call (FR-56; 04-lld/10-delta-v053-txn.md §3).

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, FieldErr, Param, Settings, Tx, WriteCtx};
use toolaah_types::{Qty, TradeId};

use crate::carry_settle_ask::{
    ASK_INSERT_SQL, ASK_OPEN_EXISTS_SQL, ASK_OUTBOX_SQL, ASK_SERIES_BUMP_SQL,
    ASK_SERIES_UPSERT_SQL, format_q_no,
};
use crate::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};

/// Settings key of the LKS Delivery group JID, a JSON string.
pub const FR60_DELIVERY_JID_KEY: &str = "fr60_delivery_jid";
/// Settings key of the issuer whose ASK series numbers the ask (as `toolaah-do`).
pub const DEFAULT_ISSUER_KEY: &str = "default_issuer";

/// `ASK_SERIES_LOCK_SQL` with `next_no::bigint`: `series.next_no` is `int` and `Tx::fetch_i64`
/// decodes only `bigint` (evidence/CR-069/defects.md (c)).
pub const ASK_SERIES_LOCK_BIGINT_SQL: &str = "SELECT next_no::bigint FROM series WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY') FOR UPDATE";

/// The carry/settle ask hook in SQL, fed by `Settings`. Nothing is cached: a missing or bad key fails
/// only the call that needs it, and a changed key applies on the next call.
pub struct PgCarrySettleAskHook {
    settings: Arc<dyn Settings>,
}

impl PgCarrySettleAskHook {
    /// Builds the hook over the M04 settings snapshot.
    pub fn new(settings: Arc<dyn Settings>) -> PgCarrySettleAskHook {
        PgCarrySettleAskHook { settings }
    }
}

#[async_trait]
impl CarrySettleAskHook for PgCarrySettleAskHook {
    /// The `SqlCarrySettleAskHook::open_ask` sequence (txn.md §3): series upsert and lock, OPEN-ask
    /// check, series bump, ask insert, outbox insert. A short qty <= 0, or a missing or bad setting,
    /// is `VALIDATION` with no statement run.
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
        let chat_jid = delivery_jid(self.settings.as_ref())?;
        let issuer = [Param::I64(issuer(self.settings.as_ref())?)];
        let trade_text = Param::Text(trade_id.get().to_string().into());
        tx.execute(ASK_SERIES_UPSERT_SQL, &issuer).await?;
        let next = tx
            .fetch_i64(ASK_SERIES_LOCK_BIGINT_SQL, &issuer)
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
        let jid = Param::Text(chat_jid.into());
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

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// The Settings `fr60_delivery_jid`: a non-blank JSON string, quotes stripped and trimmed.
fn delivery_jid(settings: &dyn Settings) -> Result<String, Error> {
    let unset = || validation("fr60_delivery_jid is not set");
    let text = match settings.get(FR60_DELIVERY_JID_KEY) {
        Ok(s) => s.value,
        Err(e) if e.code == ErrorCode::NotFound => return Err(unset()),
        Err(e) => return Err(e),
    };
    let jid = text
        .trim()
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .map(str::trim)
        .filter(|j| !j.is_empty())
        .ok_or_else(unset)?;
    Ok(jid.to_owned())
}

/// The Settings `default_issuer`: a JSON integer or a JSON string of digits, > 0 (local copy of
/// `toolaah_do::pg::series::issuer`).
fn issuer(settings: &dyn Settings) -> Result<i64, Error> {
    let text = match settings.get(DEFAULT_ISSUER_KEY) {
        Ok(s) => s.value,
        Err(e) if e.code == ErrorCode::NotFound => {
            return Err(validation("default_issuer is not set"));
        }
        Err(e) => return Err(e),
    };
    let text = text.trim();
    let raw = match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(inner) => inner,
        None => text,
    };
    raw.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .ok_or_else(|| validation("default_issuer is not an issuer id"))
}
