//! `HandoverStore` seam and the allocation rows it reads and writes (sql/0003 `allocation`).

use async_trait::async_trait;
use toolaah_ports::{Error, IstDate, Tx, WriteCtx};
use toolaah_types::{AllocationId, TradeId, Version};

/// `allocation.state` (sql/0003 check list; ADR-004).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AllocState {
    /// `PREVIEW`: planned, not booked.
    Preview,
    /// `COMMITTED`: booked, DO sent.
    Committed,
    /// `BILLED`: invoiced.
    Billed,
    /// `RELEASED`: physically handed over (sell side).
    Released,
    /// `RECEIVED`: physically received (buy side; ADR-010).
    Received,
    /// `REVERSED`: undone.
    Reversed,
}

/// One allocation row as locked `FOR UPDATE` (sql/0003 `allocation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoverRow {
    /// `allocation.id`.
    pub id: AllocationId,
    /// `allocation.trade_id`.
    pub trade_id: TradeId,
    /// `allocation.state`.
    pub state: AllocState,
    /// `allocation.delivery_date` as stored (the DO/planned date before handover).
    pub delivery_date: IstDate,
    /// `allocation.version`.
    pub version: Version,
}

/// One row to set `RELEASED` (sql/0003 `allocation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// `allocation.id`.
    pub id: AllocationId,
    /// New `allocation.delivery_date`: the physical handover date (FR-79).
    pub delivery_date: IstDate,
    /// `allocation.version` the row was locked at.
    pub expected_version: Version,
}

/// Allocation storage for the handover; U2.06 implements it in SQL (03-hld-modules §2 M18).
#[async_trait]
pub trait HandoverStore: Send + Sync {
    /// Locks the rows `FOR UPDATE` in `tx`. `ids` are ascending and distinct; missing ids are left out.
    async fn lock(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<Vec<HandoverRow>, Error>;

    /// Sets each row `RELEASED` with its `delivery_date` and bumps `version` in `tx`, then appends
    /// the M02 ledger event from `ctx` last (ADR-017). `VERSION_STALE` when a version moved.
    async fn release(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        rows: &[Release],
    ) -> Result<(), Error>;
}
