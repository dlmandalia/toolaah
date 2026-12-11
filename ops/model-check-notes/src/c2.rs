//! G1: the C-2 new-ask txn (txn §4). Two answer workers have both passed the settle txn on the same
//! old ask (fence live, ask OPEN, F6 mismatch, settle rolled back) and now run the C-2 txn. A third
//! txn takes the Q series then the old ask row in canonical order (txn §1), as any `series -> ask`
//! path does. Correct order: fence -> `series` FOR UPDATE -> CAS `ask OPEN->EXPIRED` (0 rows: 2010,
//! rollback, no new ask) -> insert the new ask -> COMMIT.

use stateright::{Model, Property};

pub const P_OLD_EXPIRED: &str = "old ask never OPEN once a new ask exists";
pub const P_ONE_NEW_ASK: &str = "at most one new ask per old ask";
pub const P_SERIES_BEFORE_ASK: &str = "series locked before ask";
pub const P_NO_DEADLOCK: &str = "no lock-wait deadlock";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// The C-2 txn inserts the new ask without the EXPIRED CAS: the old ask stays OPEN.
    OldOpen,
    /// The C-2 txn CASes (locks) the old ask before it locks the Q series.
    AskBeforeSeries,
}

impl Variant {
    pub const BROKEN: [Variant; 2] = [Variant::OldOpen, Variant::AskBeforeSeries];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::OldOpen => "old-open",
            Variant::AskBeforeSeries => "ask-before-series",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::BROKEN.into_iter().find(|v| v.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// `msg_claim FOR UPDATE` + `attempt_id` of the worker's own answer claim (always live here).
    Fence,
    /// Q `series` FOR UPDATE.
    LockSeries,
    /// Old ask row lock + `UPDATE .. SET state='EXPIRED' WHERE state='OPEN'`.
    Cas,
    /// Old ask row FOR UPDATE, no write (the third txn).
    LockAsk,
    /// INSERT the new `settle_prem` ask with `q_no` from the locked series.
    Insert,
    Commit,
}

const CORRECT: &[Step] = &[
    Step::Fence,
    Step::LockSeries,
    Step::Cas,
    Step::Insert,
    Step::Commit,
];
const OLD_OPEN: &[Step] = &[Step::Fence, Step::LockSeries, Step::Insert, Step::Commit];
const ASK_FIRST: &[Step] = &[
    Step::Fence,
    Step::Cas,
    Step::LockSeries,
    Step::Insert,
    Step::Commit,
];
const SERIES_THEN_ASK: &[Step] = &[Step::LockSeries, Step::LockAsk, Step::Commit];

/// Actors 0 and 1 are the C-2 workers, 2 is the `series -> ask` txn.
pub const ACTORS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Committed,
    /// 2010 ASK_CAS_FAILED: rollback, no new ask.
    AskCasFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AskState {
    Open,
    Expired,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pending {
    expire: bool,
    insert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub pc: [u8; ACTORS],
    pub end: [Option<End>; ACTORS],
    /// Holder of the Q series row lock.
    pub series: Option<u8>,
    /// Holder of the old ask row lock.
    pub ask: Option<u8>,
    /// Committed state of the old ask.
    pub old: AskState,
    /// Committed new asks.
    pub new_asks: u8,
    pub pending: [Pending; ACTORS],
    /// Ghost: some txn locked the series while it held the ask.
    pub order_violation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Action {
    pub actor: u8,
    pub step: Step,
}

pub struct C2Model {
    pub variant: Variant,
}

impl C2Model {
    fn program(&self, actor: usize) -> &'static [Step] {
        if actor == 2 {
            return SERIES_THEN_ASK;
        }
        match self.variant {
            Variant::Correct => CORRECT,
            Variant::OldOpen => OLD_OPEN,
            Variant::AskBeforeSeries => ASK_FIRST,
        }
    }

    fn next(&self, s: &State, actor: usize) -> Option<Step> {
        if s.end[actor].is_some() {
            return None;
        }
        self.program(actor).get(usize::from(s.pc[actor])).copied()
    }

    /// The step can run now: a lock it needs is free or already its own.
    fn enabled(s: &State, actor: u8, step: Step) -> bool {
        match step {
            Step::LockSeries => s.series.is_none_or(|h| h == actor),
            Step::Cas | Step::LockAsk => s.ask.is_none_or(|h| h == actor),
            Step::Fence | Step::Insert | Step::Commit => true,
        }
    }

    fn deadlocked(&self, s: &State) -> bool {
        let mut actions = Vec::new();
        self.actions(s, &mut actions);
        actions.is_empty() && s.end.iter().any(Option::is_none)
    }
}

fn release(s: &mut State, actor: u8) {
    if s.series == Some(actor) {
        s.series = None;
    }
    if s.ask == Some(actor) {
        s.ask = None;
    }
}

impl Model for C2Model {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            pc: [0; ACTORS],
            end: [None; ACTORS],
            series: None,
            ask: None,
            old: AskState::Open,
            new_asks: 0,
            pending: [Pending::default(); ACTORS],
            order_violation: false,
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        for actor in 0..ACTORS {
            if let Some(step) = self.next(s, actor) {
                let actor = actor as u8;
                if C2Model::enabled(s, actor, step) {
                    actions.push(Action { actor, step });
                }
            }
        }
    }

    fn next_state(&self, last: &State, a: Action) -> Option<State> {
        let mut s = last.clone();
        let i = usize::from(a.actor);
        s.pc[i] += 1;
        match a.step {
            Step::Fence => {}
            Step::LockSeries => {
                if s.ask == Some(a.actor) && s.series != Some(a.actor) {
                    s.order_violation = true;
                }
                s.series = Some(a.actor);
            }
            Step::LockAsk => s.ask = Some(a.actor),
            Step::Cas => {
                s.ask = Some(a.actor);
                if s.old == AskState::Open {
                    s.pending[i].expire = true;
                } else {
                    release(&mut s, a.actor);
                    s.pending[i] = Pending::default();
                    s.end[i] = Some(End::AskCasFailed);
                }
            }
            Step::Insert => s.pending[i].insert = true,
            Step::Commit => {
                let p = s.pending[i];
                if p.expire {
                    s.old = AskState::Expired;
                }
                if p.insert {
                    s.new_asks += 1;
                }
                s.pending[i] = Pending::default();
                release(&mut s, a.actor);
                s.end[i] = Some(End::Committed);
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(P_OLD_EXPIRED, |_, s: &State| {
                s.new_asks == 0 || s.old != AskState::Open
            }),
            Property::always(P_ONE_NEW_ASK, |_, s: &State| s.new_asks <= 1),
            Property::always(P_SERIES_BEFORE_ASK, |_, s: &State| !s.order_violation),
            Property::always(P_NO_DEADLOCK, |m: &C2Model, s: &State| !m.deadlocked(s)),
        ]
    }
}
