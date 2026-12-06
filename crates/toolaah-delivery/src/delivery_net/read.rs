//! Steps 1-2: the unlocked pre-read of `$cand`, `$lock_set` and `$nets`, run again under the trade
//! lock (12-delta-v061-txn.md §3 steps 1-2). All plain reads; integer e4 math, checked.

use std::collections::BTreeMap;

use toolaah_ports::{Error, ErrorCode, Param, Tx};
use toolaah_types::{AllocationId, TradeId};

use super::sql::{
    ALLOC_PACKAGE_QTY_SQL, ALLOC_TRADE_SQL, ALLOC_WEIGHT_SQL, DELIVERED_SQL, LIVE_NET_NEXT_SQL,
    NET_MEMBER_NEXT_SQL, NET_STATUS_SQL, TRADE_COMMODITY_SQL, TRADE_QTY_SQL, TRADE_SELL_PARTY_SQL,
};

/// Status of a live net (`ix_dn_live`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Live {
    /// AWAIT_PICK (SP).
    AwaitPick,
    /// CARRIED (CF).
    Carried,
    /// PRICE_DIFF_AWAIT_FIX (PD).
    PriceDiff,
}

impl Live {
    /// SP or CF: a member is credit-only (R-1 b) and the net takes credit (R-1 a).
    pub(crate) fn takes_credit(self) -> bool {
        matches!(self, Live::AwaitPick | Live::Carried)
    }
}

/// One delivery trade and this handover's totals for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TradeInfo {
    pub id: i64,
    /// `counterparty_id` of a live sell trade; `None` for buy or void.
    pub party: Option<i64>,
    pub commodity: i64,
    pub qty: i64,
    /// `trade_delivery_v.delivered_qty` before the release.
    pub delivered: i64,
    /// `added_kg_t`: bar weight of this handover's allocations of the trade.
    pub added: i64,
    /// Peti allocations of the trade in this handover.
    pub petis: i64,
    /// Sum of their `package_qty` (`w_e4 = petis × package_qty_e4`).
    pub w: i64,
    /// Sum of their `d_i = bar.weight - package_qty`.
    pub d: i64,
    /// Some `d_i <> 0` (M10).
    pub any_d: bool,
    /// Live nets the trade is a member of, ascending.
    pub live: Vec<(i64, Live)>,
}

/// What steps 1 and 2 read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// Delivery trades, ascending.
    pub trades: Vec<TradeInfo>,
    /// `$cand`, ascending.
    pub cand: Vec<i64>,
    /// `$nets` with their status, ascending.
    pub nets: Vec<(i64, Live)>,
    /// Members of each `$nets` row, ascending, in `nets` order.
    pub members: Vec<Vec<i64>>,
    /// `$lock_set`, ascending.
    pub lock_set: Vec<i64>,
}

impl Snapshot {
    /// The step 2 comparison: `$cand` and `$nets` (ids).
    pub(crate) fn same_sets(&self, other: &Snapshot) -> bool {
        self.cand == other.cand
            && self
                .nets
                .iter()
                .map(|n| n.0)
                .eq(other.nets.iter().map(|n| n.0))
    }

    pub(crate) fn trade(&self, id: i64) -> Option<&TradeInfo> {
        self.trades
            .binary_search_by_key(&id, |t| t.id)
            .ok()
            .and_then(|i| self.trades.get(i))
    }
}

/// Reads the snapshot for `ids` (ascending) and `finals` (ascending). Missing allocations are left
/// out; step 4 reports them.
pub(crate) async fn read(
    tx: &mut Box<dyn Tx>,
    ids: &[AllocationId],
    finals: &[TradeId],
) -> Result<Snapshot, Error> {
    let mut trades: BTreeMap<i64, TradeInfo> = BTreeMap::new();
    for id in ids {
        let p = [Param::I64(id.get())];
        let Some(trade) = tx.fetch_i64(ALLOC_TRADE_SQL, &p).await? else {
            continue;
        };
        let weight = must(tx, ALLOC_WEIGHT_SQL, &p).await?;
        let package_qty = tx.fetch_i64(ALLOC_PACKAGE_QTY_SQL, &p).await?;
        let t = match trades.entry(trade) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => e.insert(trade_info(tx, trade).await?),
        };
        t.added = add(t.added, weight)?;
        if let Some(pq) = package_qty {
            let d = weight.checked_sub(pq).ok_or_else(overflow)?;
            t.petis = add(t.petis, 1)?;
            t.w = add(t.w, pq)?;
            t.d = add(t.d, d)?;
            t.any_d |= d != 0;
        }
    }

    let mut cand = Vec::new();
    let mut nets: BTreeMap<i64, Live> = BTreeMap::new();
    for t in trades.values() {
        let is_final = finals.binary_search(&TradeId::new(t.id)).is_ok();
        let credit_only = t.live.iter().any(|n| n.1.takes_credit());
        if t.party.is_some() && t.petis > 0 && is_final && t.any_d && !credit_only {
            cand.push(t.id);
        }
        nets.extend(t.live.iter().copied());
    }

    let mut lock_set: Vec<i64> = trades.keys().copied().collect();
    let mut members = Vec::with_capacity(nets.len());
    for &net in nets.keys() {
        let mut list = Vec::new();
        let mut after = 0;
        while let Some(trade) = tx
            .fetch_i64(NET_MEMBER_NEXT_SQL, &[Param::I64(net), Param::I64(after)])
            .await?
        {
            list.push(trade);
            lock_set.push(trade);
            after = trade;
        }
        members.push(list);
    }
    lock_set.sort_unstable();
    lock_set.dedup();

    Ok(Snapshot {
        trades: trades.into_values().collect(),
        cand,
        nets: nets.into_iter().collect(),
        members,
        lock_set,
    })
}

/// The trade's own columns, its delivered qty and its live nets; this handover's totals start at 0.
async fn trade_info(tx: &mut Box<dyn Tx>, id: i64) -> Result<TradeInfo, Error> {
    let p = [Param::I64(id)];
    let party = tx.fetch_i64(TRADE_SELL_PARTY_SQL, &p).await?;
    let commodity = must(tx, TRADE_COMMODITY_SQL, &p).await?;
    let qty = must(tx, TRADE_QTY_SQL, &p).await?;
    let delivered = must(tx, DELIVERED_SQL, &p).await?;
    let mut live = Vec::new();
    let mut after = 0;
    while let Some(net) = tx
        .fetch_i64(LIVE_NET_NEXT_SQL, &[Param::I64(id), Param::I64(after)])
        .await?
    {
        let status = match must(tx, NET_STATUS_SQL, &[Param::I64(net)]).await? {
            1 => Live::AwaitPick,
            2 => Live::Carried,
            3 => Live::PriceDiff,
            _ => return Err(internal("live net has an unknown status")),
        };
        live.push((net, status));
        after = net;
    }
    Ok(TradeInfo {
        id,
        party,
        commodity,
        qty,
        delivered,
        added: 0,
        petis: 0,
        w: 0,
        d: 0,
        any_d: false,
        live,
    })
}

/// A value the row must have; no row is `INTERNAL`.
async fn must(tx: &mut Box<dyn Tx>, sql: &'static str, params: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, params)
        .await?
        .ok_or_else(|| internal("delivery row vanished"))
}

pub(crate) fn add(a: i64, b: i64) -> Result<i64, Error> {
    a.checked_add(b).ok_or_else(overflow)
}

pub(crate) fn overflow() -> Error {
    internal("delivery qty overflow")
}

pub(crate) fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}
