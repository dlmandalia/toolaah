//! dup_key race (NFR-25): two messages with the same dup_key (party+qty+prem+day)
//! and different msg_ids are processed concurrently. Exactly one may write a trade;
//! the other is held as a possible duplicate with an ask and writes nothing.

use stateright::{Model, Property};

use crate::check::{Described, Expectations};

/// dup_key = party + qty + prem + day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DupKey {
    pub party: u8,
    pub qty: u8,
    pub prem: u8,
    pub day: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsgPhase {
    New,
    /// Pre-check `SELECT` for an open trade with this dup_key; `seen` = found one.
    Checked {
        seen: bool,
    },
    Written,
    /// Possible duplicate: held, no write.
    Held,
    /// Held and the ask is queued.
    Asked,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Msg {
    pub msg_id: u8,
    pub key: DupKey,
    pub phase: MsgPhase,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Trade {
    pub msg_id: u8,
    pub key: DupKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub msgs: Vec<Msg>,
    pub trades: Vec<Trade>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Check(u8),
    /// INSERT the trade; the unique dup_key guard turns a conflict into a hold.
    Insert(u8),
    Hold(u8),
    Ask(u8),
}

/// The one broken variant: no unique dup_key guard on INSERT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DupBroken {
    NoUniqueGuard,
}

#[derive(Clone, Debug)]
pub struct DupKeyModel {
    pub msgs: u8,
    pub broken: Option<DupBroken>,
}

pub const AT_MOST_ONE_TRADE: &str = "at_most_one_trade: at most one trade row per dup_key";
pub const HELD_WRITES_NOTHING: &str = "held_writes_nothing: a held message wrote no trade";
pub const HOLD_AND_ASK: &str = "witness: one trade written, the other message held and asked";

impl DupKeyModel {
    pub fn new() -> Self {
        DupKeyModel {
            msgs: 2,
            broken: None,
        }
    }

    pub fn broken(mut self) -> Self {
        self.broken = Some(DupBroken::NoUniqueGuard);
        self
    }

    fn conflict(s: &State, m: &Msg) -> bool {
        s.trades
            .iter()
            .any(|t| t.key == m.key && t.msg_id != m.msg_id)
    }
}

impl Default for DupKeyModel {
    fn default() -> Self {
        Self::new()
    }
}

impl Described for DupKeyModel {
    fn label(&self) -> String {
        let broken = match self.broken {
            Some(DupBroken::NoUniqueGuard) => " BROKEN(no-unique-dup-key-guard)",
            None => "",
        };
        format!(
            "dupkey msgs={} (same dup_key, distinct msg_id){broken}",
            self.msgs
        )
    }

    fn threads(&self) -> usize {
        1
    }
}

impl Expectations for DupKeyModel {
    fn expected_witnesses(&self) -> Vec<&'static str> {
        match self.broken {
            Some(_) => Vec::new(),
            None => vec![HOLD_AND_ASK],
        }
    }

    fn stop_on(&self) -> Vec<&'static str> {
        match self.broken {
            Some(_) => vec![AT_MOST_ONE_TRADE],
            None => Vec::new(),
        }
    }
}

impl Model for DupKeyModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let key = DupKey {
            party: 7,
            qty: 10,
            prem: 3,
            day: 1,
        };
        vec![State {
            msgs: (0..self.msgs)
                .map(|i| Msg {
                    msg_id: 100 + i,
                    key,
                    phase: MsgPhase::New,
                })
                .collect(),
            trades: Vec::new(),
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        for (i, m) in s.msgs.iter().enumerate() {
            let i = i as u8;
            match m.phase {
                MsgPhase::New => actions.push(Action::Check(i)),
                MsgPhase::Checked { seen: false } => actions.push(Action::Insert(i)),
                MsgPhase::Checked { seen: true } => actions.push(Action::Hold(i)),
                MsgPhase::Held => actions.push(Action::Ask(i)),
                MsgPhase::Written | MsgPhase::Asked => {}
            }
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::Check(i) => {
                let seen = Self::conflict(&s, &s.msgs[usize::from(i)]);
                s.msgs[usize::from(i)].phase = MsgPhase::Checked { seen };
            }
            Action::Insert(i) => {
                let m = s.msgs[usize::from(i)].clone();
                if Self::conflict(&s, &m) && self.broken.is_none() {
                    // Unique violation on dup_key: hold instead of writing.
                    s.msgs[usize::from(i)].phase = MsgPhase::Held;
                } else {
                    s.trades.push(Trade {
                        msg_id: m.msg_id,
                        key: m.key,
                    });
                    s.msgs[usize::from(i)].phase = MsgPhase::Written;
                }
            }
            Action::Hold(i) => s.msgs[usize::from(i)].phase = MsgPhase::Held,
            Action::Ask(i) => s.msgs[usize::from(i)].phase = MsgPhase::Asked,
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(AT_MOST_ONE_TRADE, |_, s: &State| {
                s.trades
                    .iter()
                    .all(|t| s.trades.iter().filter(|u| u.key == t.key).count() <= 1)
            }),
            Property::always(HELD_WRITES_NOTHING, |_, s: &State| {
                s.msgs.iter().all(|m| {
                    !matches!(m.phase, MsgPhase::Held | MsgPhase::Asked)
                        || s.trades.iter().all(|t| t.msg_id != m.msg_id)
                })
            }),
            Property::sometimes(HOLD_AND_ASK, |_, s: &State| {
                s.msgs.iter().any(|m| m.phase == MsgPhase::Written)
                    && s.msgs.iter().any(|m| m.phase == MsgPhase::Asked)
                    && s.trades.len() == 1
            }),
        ]
    }
}
