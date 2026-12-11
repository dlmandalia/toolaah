//! G2: handover-vs-cut (layout §2 M18; txn §2 steps 2-4). One settle cuts the trade under `trade
//! FOR UPDATE` (+ allocation lock), lowering qty and bumping `trade.version`, refused below the
//! delivered qty (2005). One handover reads the trade unlocked, then takes `trade FOR SHARE` (so it
//! waits on a live settle), the allocation lock, rechecks `trade.version` + delivered (2005), and
//! delivers only within the qty it read. The handover never writes the trade row.

use stateright::{Model, Property};

pub const P_DELIVERED_WITHIN_QTY: &str = "committed delivered never above the trade qty";
pub const P_NO_TRADE_WRITE: &str = "handover never writes trade";

/// Booked qty, the cut, and what the handover delivers (whole units).
pub const QTY: u8 = 2;
pub const CUT: u8 = 1;
pub const HAND: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// The handover skips the `trade.version` / delivered recheck under its locks.
    NoRecheck,
}

impl Variant {
    pub const BROKEN: [Variant; 1] = [Variant::NoRecheck];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::NoRecheck => "no-recheck",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::BROKEN.into_iter().find(|v| v.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Settle: `trade FOR UPDATE`.
    SettleLockTrade,
    /// Settle: `allocation FOR UPDATE ORDER BY id`.
    SettleLockAlloc,
    /// Settle: `cut_qty`, refused (2005) when the new qty is below delivered.
    SettleCut,
    SettleCommit,
    /// Handover: unlocked read of version, delivered and qty before its txn.
    HandRead,
    /// Handover: `trade FOR SHARE`.
    HandLockTrade,
    /// Handover: `allocation FOR UPDATE ORDER BY id` + the recheck in the same statement.
    HandLockAllocRecheck,
    /// Handover: deliver `HAND` if it fits the qty it read.
    HandDeliver,
    HandCommit,
}

const SETTLE: &[Step] = &[
    Step::SettleLockTrade,
    Step::SettleLockAlloc,
    Step::SettleCut,
    Step::SettleCommit,
];
const HAND_STEPS: &[Step] = &[
    Step::HandRead,
    Step::HandLockTrade,
    Step::HandLockAllocRecheck,
    Step::HandDeliver,
    Step::HandCommit,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Committed,
    /// 2005 RELEASED_LOCKED.
    ReleasedLocked,
    /// The handover found too little qty in what it read (its own refusal).
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    /// Committed `trade.qty`, `trade.version` and `trade_delivery_v.delivered`.
    pub qty: u8,
    pub version: u8,
    pub delivered: u8,
    /// 0 = settle, 1 = handover.
    pub pc: [u8; 2],
    pub end: [Option<End>; 2],
    pub trade_excl: bool,
    pub trade_share: bool,
    pub alloc: Option<u8>,
    /// Settle's pending (qty, version).
    pub settle_pending: Option<(u8, u8)>,
    /// Handover's pending delivered.
    pub hand_pending: Option<u8>,
    /// What the handover read: (version, delivered, qty).
    pub hand_read: Option<(u8, u8, u8)>,
    /// Ghost: the handover wrote the trade row.
    pub hand_wrote_trade: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Action(pub Step);

pub struct HandoverModel {
    pub variant: Variant,
}

impl HandoverModel {
    fn next(s: &State, actor: usize) -> Option<Step> {
        if s.end[actor].is_some() {
            return None;
        }
        let program = if actor == 0 { SETTLE } else { HAND_STEPS };
        program.get(usize::from(s.pc[actor])).copied()
    }

    fn enabled(s: &State, step: Step) -> bool {
        match step {
            Step::SettleLockTrade => !s.trade_excl && !s.trade_share,
            Step::HandLockTrade => !s.trade_excl,
            Step::SettleLockAlloc => s.alloc.is_none_or(|h| h == 0),
            Step::HandLockAllocRecheck => s.alloc.is_none_or(|h| h == 1),
            _ => true,
        }
    }
}

fn end_settle(s: &mut State, end: End) {
    s.trade_excl = false;
    if s.alloc == Some(0) {
        s.alloc = None;
    }
    s.settle_pending = None;
    s.end[0] = Some(end);
}

fn end_hand(s: &mut State, end: End) {
    s.trade_share = false;
    if s.alloc == Some(1) {
        s.alloc = None;
    }
    s.hand_pending = None;
    s.end[1] = Some(end);
}

impl Model for HandoverModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            qty: QTY,
            version: 1,
            delivered: 0,
            pc: [0; 2],
            end: [None; 2],
            trade_excl: false,
            trade_share: false,
            alloc: None,
            settle_pending: None,
            hand_pending: None,
            hand_read: None,
            hand_wrote_trade: false,
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        for actor in 0..2 {
            if let Some(step) = HandoverModel::next(s, actor)
                && HandoverModel::enabled(s, step)
            {
                actions.push(Action(step));
            }
        }
    }

    fn next_state(&self, last: &State, Action(step): Action) -> Option<State> {
        let mut s = last.clone();
        let actor = match step {
            Step::SettleLockTrade
            | Step::SettleLockAlloc
            | Step::SettleCut
            | Step::SettleCommit => 0,
            _ => 1,
        };
        s.pc[actor] += 1;
        match step {
            Step::SettleLockTrade => s.trade_excl = true,
            Step::SettleLockAlloc => s.alloc = Some(0),
            Step::SettleCut => {
                let new_qty = s.qty - CUT;
                if new_qty < s.delivered {
                    end_settle(&mut s, End::ReleasedLocked);
                } else {
                    s.settle_pending = Some((new_qty, s.version + 1));
                }
            }
            Step::SettleCommit => {
                if let Some((qty, version)) = s.settle_pending {
                    s.qty = qty;
                    s.version = version;
                }
                end_settle(&mut s, End::Committed);
            }
            Step::HandRead => s.hand_read = Some((s.version, s.delivered, s.qty)),
            Step::HandLockTrade => s.trade_share = true,
            Step::HandLockAllocRecheck => {
                s.alloc = Some(1);
                let (version, delivered, _) = s.hand_read.unwrap_or_default();
                let stale = version != s.version || delivered != s.delivered;
                if self.variant == Variant::Correct && stale {
                    end_hand(&mut s, End::ReleasedLocked);
                }
            }
            Step::HandDeliver => {
                let (_, delivered, qty) = s.hand_read.unwrap_or_default();
                if delivered + HAND <= qty {
                    s.hand_pending = Some(s.delivered + HAND);
                } else {
                    end_hand(&mut s, End::Refused);
                }
            }
            Step::HandCommit => {
                if let Some(d) = s.hand_pending {
                    s.delivered = d;
                }
                end_hand(&mut s, End::Committed);
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(P_DELIVERED_WITHIN_QTY, |_, s: &State| s.delivered <= s.qty),
            Property::always(P_NO_TRADE_WRITE, |_, s: &State| !s.hand_wrote_trade),
        ]
    }
}
