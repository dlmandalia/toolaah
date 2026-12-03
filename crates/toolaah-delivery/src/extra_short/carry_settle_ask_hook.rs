//! CR-035: open the OPEN `carry_settle` ask when an FR-56 final delivery is short
//! (04-lld/10-delta-v053-txn.md §1, §3). The OPEN ask is the durable `short_awaiting_decision` flag
//! (04-lld/10-delta-v053-data.md); the trade stays open until LKS Delivery picks carry or settle.
//! U2.56 (`carry_settle_ask`, 0210) implements the hook in SQL and posts to M22 after COMMIT.

use async_trait::async_trait;
use toolaah_ports::{Error, Tx, WriteCtx};
use toolaah_types::{Qty, TradeId};

/// Outcome of [`CarrySettleAskHook::open_ask`]; both are success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskOpen {
    /// A new OPEN ask was inserted for the trade.
    Opened,
    /// The trade already has its OPEN ask; nothing was inserted.
    AlreadyOpen,
}

/// Seam for the carry/settle ask; U2.56 implements it. Runs in the caller's transaction, after the
/// trade is locked and before COMMIT.
#[async_trait]
pub trait CarrySettleAskHook: Send + Sync {
    /// Opens the OPEN `carry_settle` ask for `trade_id` with `short_qty`, unique per trade (one OPEN
    /// ask). Never stamps `closed_short_at` and never writes a CN/DN.
    async fn open_ask(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        trade_id: TradeId,
        short_qty: Qty,
    ) -> Result<AskOpen, Error>;
}
