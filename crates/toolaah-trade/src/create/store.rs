//! Store seam for `TradeCreator`: one insert into `trade` (contracts/sql/0003_trade_stock_alloc.sql).
//! The Postgres impl belongs to the wave integrator.

use async_trait::async_trait;
use toolaah_ports::{Error, PriceState, ReallotState, Source, TradeCreate};
use toolaah_types::{TradeId, Version};

/// A validated trade to insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTrade {
    /// The request, with `trade_type` already resolved (`INCOMPLETE` when a rate is missing).
    pub body: TradeCreate,
    /// `trade.price_state`.
    pub price_state: PriceState,
    /// `trade.source`, from `WriteCtx::source`; only `Wa` or `Ui`.
    pub source: Source,
    /// `trade.src_msg_id`, from `WriteCtx::msg_id`.
    pub src_msg_id: Option<String>,
}

/// What the store assigns on insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedRow {
    /// `trade.id`.
    pub id: TradeId,
    /// `trade.ref`.
    pub r#ref: String,
    /// `trade.version`.
    pub version: Version,
    /// Re-allot state after the save.
    pub reallot_state: ReallotState,
}

/// Storage the M09 create core writes through.
#[async_trait]
pub trait CreateStore: Send + Sync {
    /// Inserts `row` in one transaction (serial / ref, tax snapshot, dup key, ledger event, commit).
    async fn insert(&self, row: NewTrade) -> Result<CreatedRow, Error>;
}
