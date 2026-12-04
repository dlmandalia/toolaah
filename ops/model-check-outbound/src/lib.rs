//! U3.26 model of the M21 outbound send gate (ADR-021; 04-lld/06-delta-v032-txn.md §1-4).
//!
//! One handoff/holding worker txn, one save txn on the same `msg_claim` key, three outbox rows, a
//! global gate with `gate_version`, two party switches sharing one WA number (C-V14), the LKS
//! allowlist with `allowlist_version`, and one consumer (bridge/M17) that holds `GatedRow`s,
//! restarts and sends. Time is discrete; `LEASE` and `DAY_END` are in ticks.
//!
//! Ghost flags are set from the true state when a row is handed or sent, so the properties judge
//! every `Variant` by the same yardstick, not by the variant's own decision.

use std::fmt;

use stateright::{Checker, HasDiscoveries, Model, Path, Property};

/// `claim_until = now + LEASE` (N3: at most 30 s).
pub const LEASE: u8 = 3;
/// G2 margin a consumer keeps before `claim_until` (2 s of poll transit + GOWA).
pub const MARGIN: u8 = 1;
/// Last tick the model reaches.
pub const MAX_TIME: u8 = 5;
/// Tick of `outbox.trading_day_end`; a row held before it expires at it (G17).
pub const DAY_END: u8 = 4;
/// Handoffs that hand a row, over the whole run.
pub const MAX_HANDOFFS: u8 = 2;
/// Gate close/open commits.
pub const MAX_GATE_FLIPS: u8 = 2;
/// Switch OFF/ON commits, both parties together.
pub const MAX_SWITCH_FLIPS: u8 = 2;
/// UI release/drop of one id.
pub const MAX_UI: u8 = 1;
/// Core crashes and bridge restarts.
pub const MAX_CRASHES: u8 = 1;
pub const MAX_RESTARTS: u8 = 1;

/// The design under check and the eight ways to get it wrong (txn §4 broken-variant list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// The handoff decides on a gate value read before its txn locked the gate.
    CachedGateRead,
    /// Classifies by kind: a `wa_reply` is taken for an LKS group reply.
    KindClass,
    /// The consumer re-sends its rows after a restart without a new handoff.
    LocalReplay,
    /// An unclassifiable destination is handed as internal.
    UnknownClassAllowed,
    /// The consumer sends whenever it holds a row, ignoring the lease.
    SendPastLease,
    /// The worker locks the outbox row before `msg_claim` (breaks N1).
    OutboxThenClaim,
    /// Opening the gate moves every held row back to `NEW`.
    AutoReleaseOnOpen,
    /// The handoff trusts the producer's `dest_class` (G4, D-65x).
    MislabeledDestClass,
}

impl Variant {
    pub const ALL: [Variant; 9] = [
        Variant::Correct,
        Variant::CachedGateRead,
        Variant::KindClass,
        Variant::LocalReplay,
        Variant::UnknownClassAllowed,
        Variant::SendPastLease,
        Variant::OutboxThenClaim,
        Variant::AutoReleaseOnOpen,
        Variant::MislabeledDestClass,
    ];

    /// The command-line name.
    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::CachedGateRead => "cached-gate-read",
            Variant::KindClass => "kind-class",
            Variant::LocalReplay => "local-replay",
            Variant::UnknownClassAllowed => "unknown-class-allowed",
            Variant::SendPastLease => "send-past-lease",
            Variant::OutboxThenClaim => "outbox-then-claim",
            Variant::AutoReleaseOnOpen => "auto-release-on-open",
            Variant::MislabeledDestClass => "mislabeled-dest-class",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }
}

/// `outbox.dest_class` values the model's rows can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    LksGroup,
    WaJid,
    Internal,
}

impl Class {
    fn gated(self) -> bool {
        self == Class::WaJid
    }
}

/// Where a row goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    /// A DM to the WA number mapped to both parties (C-V14).
    SharedDm,
    /// The LKS group JID, on the allowlist until `AllowlistRemove`.
    Group,
    /// Fits no class (N4).
    Unknown,
}

/// The fixed part of an outbox row.
#[derive(Clone, Copy, Debug)]
pub struct RowSpec {
    pub dest: Dest,
    pub party: Option<u8>,
    /// A kind a kind-classifier would call ungated (`wa_reply`).
    pub kind_looks_ungated: bool,
    /// The producer's `dest_class`, possibly wrong (G4).
    pub producer_class: Option<Class>,
    /// The row continues a `msg_claim` (N1 applies).
    pub claim: bool,
    /// FR-118 DO pack: gate only, no switch.
    pub do_pack: bool,
}

/// Row 0: a DM reply with no `party_id` to the shared number, labelled `lks_group` by its
/// producer, continuing a claim. Row 1: unknown destination. Row 2: the LKS group.
pub const ROWS: [RowSpec; 3] = [
    RowSpec {
        dest: Dest::SharedDm,
        party: None,
        kind_looks_ungated: true,
        producer_class: Some(Class::LksGroup),
        claim: true,
        do_pack: false,
    },
    RowSpec {
        dest: Dest::Unknown,
        party: Some(0),
        kind_looks_ungated: false,
        producer_class: None,
        claim: false,
        do_pack: false,
    },
    RowSpec {
        dest: Dest::Group,
        party: Some(0),
        kind_looks_ungated: false,
        producer_class: None,
        claim: false,
        do_pack: false,
    },
];

/// Parties mapped to the shared number.
const SHARED_PARTIES: [u8; 2] = [0, 1];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowState {
    New,
    Claimed,
    Done,
    HeldGated,
    HeldExpired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub state: RowState,
    pub dest_class: Option<Class>,
    pub gate_version: Option<u8>,
    /// Meaningful while `Claimed`.
    pub claim_until: u8,
    /// Id of the handoff that last claimed it.
    pub handoff: u8,
    /// Held and not released by the UI since.
    pub held_unreleased: bool,
    /// Held before `DAY_END`, so it expires at it.
    pub held_before_day_end: bool,
    /// Transitions out of `HELD_GATED` since it was last held (P7).
    pub held_exits: u8,
}

impl Row {
    const NEW: Row = Row {
        state: RowState::New,
        dest_class: None,
        gate_version: None,
        claim_until: 0,
        handoff: 0,
        held_unreleased: false,
        held_before_day_end: false,
        held_exits: 0,
    };
}

/// A `GatedRow` held by the consumer, with ghost facts about its handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub row: u8,
    pub handoff: u8,
    pub claim_until: u8,
    /// Receipt + `lease_ms_left` - margin, on the consumer's monotonic clock (G2).
    pub deadline: u8,
    /// Ghost: the handoff committed while the gate was closed or a relevant switch OFF (P1).
    pub after_close: bool,
    /// Ghost: gated, but the gate/switches were not read OPEN/ON in the handoff txn (P5).
    pub unread_gate: bool,
    /// Ghost: the row was held and never released by the UI (P2).
    pub from_held: bool,
}

/// Locks the worker takes before it decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Claim,
    Outbox,
}

/// The handoff/holding worker txn (txn §2 steps 1-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Worker {
    pub row: u8,
    /// Gate state and version as read at step 1, before any lock.
    pub early_gate: (bool, u8),
    pub claim: bool,
    pub outbox: bool,
}

/// A save txn on row 0's `msg_claim` key: `msg_claim FOR UPDATE`, then the outbox row (F8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Save {
    Idle,
    HoldsClaim,
    HoldsBoth,
    Done,
}

/// Ghost violation flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ghost {
    pub p1: bool,
    pub p2: bool,
    pub p3: bool,
    pub p4: bool,
    pub p5: bool,
    pub p8: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub time: u8,
    pub gate_open: bool,
    pub gate_version: u8,
    pub switches: [bool; 2],
    pub group_listed: bool,
    pub allowlist_version: u8,
    pub rows: [Row; 3],
    pub worker: Option<Worker>,
    pub save: Save,
    pub tokens: Vec<Token>,
    /// Rows the consumer persisted after sending (used only by `LocalReplay`).
    pub replay: Vec<Token>,
    /// Bit `n` set: handoff `n` has been sent.
    pub sent: u8,
    pub handoffs: u8,
    pub gate_flips: u8,
    pub switch_flips: u8,
    pub ui: u8,
    pub crashes: u8,
    pub restarts: u8,
    pub ghost: Ghost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Tick,
    GateClose,
    GateOpen,
    SwitchOff(u8),
    SwitchOn(u8),
    AllowlistRemove,
    /// Handoff step 1: read row `n` unlocked.
    Begin(u8),
    /// 3001 at BEGIN: nothing written.
    Begin3001(u8),
    LockClaim,
    LockOutbox,
    /// Steps 4-9: classify, read gate + switches FOR SHARE, hand or hold, COMMIT, release.
    Decide,
    /// The gate read fails or times out: no handoff, the row stays NEW (V13).
    GateReadError,
    /// 3006 on COMMIT: the writes may land but no `GatedRow` is released.
    Commit3006,
    CoreCrash,
    SaveLockClaim,
    SaveLockOutbox,
    SaveCommit,
    /// The consumer sends token `n`.
    Send(u8),
    /// The consumer drops token `n` after its deadline.
    ConsumerDrop(u8),
    BridgeRestart,
    LeaseTakeover(u8),
    DayEndExpire(u8),
    UiRelease(u8),
    UiDrop(u8),
}

pub const P1: &str = "P1 no send handed after a close or switch-OFF commit";
pub const P2: &str = "P2 no send of a held row without a UI release";
pub const P3: &str = "P3 no send at or after claim_until";
pub const P4: &str = "P4 unknown class never handed";
pub const P5: &str = "P5 gated send read gate OPEN and all switches ON in its handoff txn";
pub const P6: &str = "P6 no lock-order deadlock between worker and save txn (N1)";
pub const P7: &str = "P7 one exit from HELD_GATED per hold (G17 CAS)";
pub const P8: &str = "P8 one send per handoff (no local replay)";

pub const PROPERTIES: [&str; 8] = [P1, P2, P3, P4, P5, P6, P7, P8];

pub struct GateModel {
    pub variant: Variant,
}

impl GateModel {
    pub fn new(variant: Variant) -> GateModel {
        GateModel { variant }
    }

    /// The class by destination against the current allowlist; `None` when unknown.
    fn true_class(spec: &RowSpec, s: &State) -> Option<Class> {
        match spec.dest {
            Dest::SharedDm => Some(Class::WaJid),
            Dest::Group if s.group_listed => Some(Class::LksGroup),
            Dest::Group => Some(Class::WaJid),
            Dest::Unknown => None,
        }
    }

    /// The class this variant's handoff writes.
    fn handoff_class(&self, spec: &RowSpec, s: &State) -> Option<Class> {
        let truth = GateModel::true_class(spec, s);
        match self.variant {
            Variant::KindClass if spec.kind_looks_ungated => Some(Class::LksGroup),
            Variant::UnknownClassAllowed if truth.is_none() => Some(Class::Internal),
            Variant::MislabeledDestClass => spec.producer_class.or(truth),
            _ => truth,
        }
    }

    /// Whether every switch the row needs is ON: its party, else all parties on the number
    /// (C-V14); never vacuously true. The DO pack needs none.
    fn switches_on(spec: &RowSpec, s: &State) -> bool {
        if spec.do_pack {
            return true;
        }
        match (spec.party, spec.dest) {
            (Some(p), _) => s.switches[usize::from(p)],
            (None, Dest::SharedDm) => SHARED_PARTIES.iter().all(|p| s.switches[usize::from(*p)]),
            (None, _) => false,
        }
    }

    fn lock_order(&self) -> [Lock; 2] {
        match self.variant {
            Variant::OutboxThenClaim => [Lock::Outbox, Lock::Claim],
            _ => [Lock::Claim, Lock::Outbox],
        }
    }

    /// The next lock the worker needs, if any.
    fn next_lock(&self, w: &Worker) -> Option<Lock> {
        let spec = &ROWS[usize::from(w.row)];
        self.lock_order().into_iter().find(|l| match l {
            Lock::Claim => spec.claim && !w.claim,
            Lock::Outbox => !w.outbox,
        })
    }

    fn save_holds_claim(s: &State) -> bool {
        matches!(s.save, Save::HoldsClaim | Save::HoldsBoth)
    }

    /// Worker and save txn each wait for a lock the other holds.
    pub fn deadlocked(&self, s: &State) -> bool {
        let Some(w) = s.worker else {
            return false;
        };
        let worker_waits =
            self.next_lock(&w) == Some(Lock::Claim) && GateModel::save_holds_claim(s);
        let save_waits = s.save == Save::HoldsClaim && w.row == 0 && w.outbox;
        worker_waits && save_waits
    }

    /// Steps 4-9 for the worker's row; `release` is false on 3006.
    fn decide(&self, s: &mut State, w: Worker, release: bool) {
        s.worker = None;
        let n = usize::from(w.row);
        let spec = &ROWS[n];
        let truth = GateModel::true_class(spec, s);
        let Some(class) = self.handoff_class(spec, s) else {
            return;
        };
        let (open, version) = match self.variant {
            Variant::CachedGateRead => w.early_gate,
            _ => (s.gate_open, s.gate_version),
        };
        s.rows[n].dest_class = Some(class);
        if class.gated() && !(open && GateModel::switches_on(spec, s)) {
            let row = &mut s.rows[n];
            row.state = RowState::HeldGated;
            row.held_unreleased = true;
            row.held_before_day_end = s.time < DAY_END;
            row.held_exits = 0;
            return;
        }
        let truly_gated = truth.is_some_and(Class::gated);
        let live_ok = s.gate_open && GateModel::switches_on(spec, s);
        let read_in_txn = class.gated() && version == s.gate_version;
        s.ghost.p4 |= truth.is_none();
        s.handoffs += 1;
        let claim_until = s.time + LEASE;
        let row = &mut s.rows[n];
        let from_held = row.held_unreleased;
        row.state = RowState::Claimed;
        row.claim_until = claim_until;
        row.gate_version = class.gated().then_some(version);
        row.handoff = s.handoffs;
        if release {
            s.tokens.push(Token {
                row: w.row,
                handoff: s.handoffs,
                claim_until,
                deadline: claim_until - MARGIN,
                after_close: truly_gated && !live_ok,
                unread_gate: truly_gated && !(read_in_txn && live_ok),
                from_held,
            });
        }
    }

    fn send(&self, s: &mut State, i: usize) {
        let t = s.tokens.remove(i);
        s.ghost.p1 |= t.after_close;
        s.ghost.p2 |= t.from_held;
        s.ghost.p3 |= s.time >= t.claim_until;
        s.ghost.p5 |= t.unread_gate;
        s.ghost.p8 |= s.sent & (1 << t.handoff) != 0;
        s.sent |= 1 << t.handoff;
        let row = &mut s.rows[usize::from(t.row)];
        if row.state == RowState::Claimed && row.handoff == t.handoff {
            row.state = RowState::Done;
        }
        if self.variant == Variant::LocalReplay {
            s.replay.push(t);
        }
    }

    /// Leaves `HELD_GATED`/`HELD_EXPIRED` for `to`, counting exits from `HELD_GATED`.
    fn leave_held(row: &mut Row, to: RowState) {
        if row.state == RowState::HeldGated {
            row.held_exits += 1;
        }
        row.state = to;
    }
}

impl Model for GateModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            time: 0,
            gate_open: true,
            gate_version: 0,
            switches: [true, true],
            group_listed: true,
            allowlist_version: 0,
            rows: [Row::NEW; 3],
            worker: None,
            save: Save::Idle,
            tokens: Vec::new(),
            replay: Vec::new(),
            sent: 0,
            handoffs: 0,
            gate_flips: 0,
            switch_flips: 0,
            ui: 0,
            crashes: 0,
            restarts: 0,
            ghost: Ghost::default(),
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        if s.time < MAX_TIME {
            actions.push(Action::Tick);
        }
        if s.gate_flips < MAX_GATE_FLIPS {
            actions.push(if s.gate_open {
                Action::GateClose
            } else {
                Action::GateOpen
            });
        }
        if s.switch_flips < MAX_SWITCH_FLIPS {
            for p in 0..2u8 {
                actions.push(if s.switches[usize::from(p)] {
                    Action::SwitchOff(p)
                } else {
                    Action::SwitchOn(p)
                });
            }
        }
        if s.group_listed {
            actions.push(Action::AllowlistRemove);
        }
        match s.worker {
            None if s.handoffs < MAX_HANDOFFS => {
                for n in 0..ROWS.len() as u8 {
                    if s.rows[usize::from(n)].state == RowState::New {
                        actions.push(Action::Begin(n));
                        actions.push(Action::Begin3001(n));
                    }
                }
            }
            None => {}
            Some(w) => match self.next_lock(&w) {
                Some(Lock::Claim) if !GateModel::save_holds_claim(s) => {
                    actions.push(Action::LockClaim);
                }
                Some(Lock::Claim) => {}
                Some(Lock::Outbox) => actions.push(Action::LockOutbox),
                None => {
                    actions.push(Action::Decide);
                    actions.push(Action::GateReadError);
                    actions.push(Action::Commit3006);
                }
            },
        }
        if s.crashes < MAX_CRASHES && (s.worker.is_some() || s.save != Save::Idle) {
            actions.push(Action::CoreCrash);
        }
        match s.save {
            Save::Idle if !s.worker.is_some_and(|w| w.claim) => actions.push(Action::SaveLockClaim),
            Save::HoldsClaim if !s.worker.is_some_and(|w| w.row == 0 && w.outbox) => {
                actions.push(Action::SaveLockOutbox);
            }
            Save::HoldsBoth => actions.push(Action::SaveCommit),
            _ => {}
        }
        for (i, t) in s.tokens.iter().enumerate() {
            let i = i as u8;
            if self.variant == Variant::SendPastLease || s.time < t.deadline {
                actions.push(Action::Send(i));
            }
            if s.time >= t.deadline {
                actions.push(Action::ConsumerDrop(i));
            }
        }
        if s.restarts < MAX_RESTARTS && !(s.tokens.is_empty() && s.replay.is_empty()) {
            actions.push(Action::BridgeRestart);
        }
        for (n, row) in s.rows.iter().enumerate() {
            let n = n as u8;
            match row.state {
                RowState::Claimed if s.time >= row.claim_until => {
                    actions.push(Action::LeaseTakeover(n));
                }
                RowState::HeldGated if row.held_before_day_end && s.time >= DAY_END => {
                    actions.push(Action::DayEndExpire(n));
                }
                _ => {}
            }
            if s.ui < MAX_UI && matches!(row.state, RowState::HeldGated | RowState::HeldExpired) {
                actions.push(Action::UiRelease(n));
                actions.push(Action::UiDrop(n));
            }
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::Tick => s.time += 1,
            // Close and open take the gate FOR UPDATE and bump `gate_version` (G7). The handoff's
            // FOR SHARE read and its COMMIT are one step, so neither can land in between.
            Action::GateClose => {
                s.gate_open = false;
                s.gate_version += 1;
                s.gate_flips += 1;
            }
            Action::GateOpen => {
                s.gate_open = true;
                s.gate_version += 1;
                s.gate_flips += 1;
                if self.variant == Variant::AutoReleaseOnOpen {
                    for row in &mut s.rows {
                        if row.state == RowState::HeldGated {
                            GateModel::leave_held(row, RowState::New);
                        }
                    }
                }
            }
            Action::SwitchOff(p) => {
                s.switches[usize::from(p)] = false;
                s.switch_flips += 1;
            }
            Action::SwitchOn(p) => {
                s.switches[usize::from(p)] = true;
                s.switch_flips += 1;
            }
            Action::AllowlistRemove => {
                s.group_listed = false;
                s.allowlist_version += 1;
            }
            Action::Begin(n) => {
                s.worker = Some(Worker {
                    row: n,
                    early_gate: (s.gate_open, s.gate_version),
                    claim: false,
                    outbox: false,
                });
            }
            Action::Begin3001(_) => {}
            Action::LockClaim => {
                if let Some(w) = &mut s.worker {
                    w.claim = true;
                }
            }
            Action::LockOutbox => {
                let w = s.worker?;
                // FOR UPDATE SKIP LOCKED + recheck NEW: skipped when the save txn holds it.
                let locked = w.row == 0 && s.save == Save::HoldsBoth;
                if locked || s.rows[usize::from(w.row)].state != RowState::New {
                    s.worker = None;
                } else if let Some(w) = &mut s.worker {
                    w.outbox = true;
                }
            }
            Action::Decide => {
                let w = s.worker?;
                self.decide(&mut s, w, true);
            }
            Action::Commit3006 => {
                let w = s.worker?;
                self.decide(&mut s, w, false);
            }
            Action::GateReadError => s.worker = None,
            Action::CoreCrash => {
                s.worker = None;
                if s.save != Save::Done {
                    s.save = Save::Idle;
                }
                s.crashes += 1;
            }
            Action::SaveLockClaim => s.save = Save::HoldsClaim,
            Action::SaveLockOutbox => s.save = Save::HoldsBoth,
            Action::SaveCommit => s.save = Save::Done,
            Action::Send(i) => self.send(&mut s, usize::from(i)),
            Action::ConsumerDrop(i) => {
                s.tokens.remove(usize::from(i));
            }
            Action::BridgeRestart => {
                s.tokens.clear();
                if self.variant == Variant::LocalReplay {
                    s.tokens = std::mem::take(&mut s.replay);
                }
                s.restarts += 1;
            }
            Action::LeaseTakeover(n) => {
                let row = &mut s.rows[usize::from(n)];
                row.state = RowState::New;
                row.claim_until = 0;
                row.gate_version = None;
            }
            Action::DayEndExpire(n) => {
                GateModel::leave_held(&mut s.rows[usize::from(n)], RowState::HeldExpired);
            }
            Action::UiRelease(n) => {
                let row = &mut s.rows[usize::from(n)];
                GateModel::leave_held(row, RowState::New);
                row.held_unreleased = false;
                row.held_before_day_end = false;
                s.ui += 1;
            }
            Action::UiDrop(n) => {
                GateModel::leave_held(&mut s.rows[usize::from(n)], RowState::Done);
                s.ui += 1;
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(P1, |_, s: &State| !s.ghost.p1),
            Property::always(P2, |_, s: &State| !s.ghost.p2),
            Property::always(P3, |_, s: &State| !s.ghost.p3),
            Property::always(P4, |_, s: &State| !s.ghost.p4),
            Property::always(P5, |_, s: &State| !s.ghost.p5),
            Property::always(P6, |m: &GateModel, s: &State| !m.deadlocked(s)),
            Property::always(P7, |_, s: &State| s.rows.iter().all(|r| r.held_exits <= 1)),
            Property::always(P8, |_, s: &State| !s.ghost.p8),
        ]
    }
}

/// One checker run.
pub struct Outcome {
    pub variant: Variant,
    pub unique_states: usize,
    /// Violated properties with the action path that reaches each.
    pub violations: Vec<(&'static str, Vec<Action>)>,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }

    pub fn violated(&self, property: &str) -> bool {
        self.violations.iter().any(|(p, _)| *p == property)
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(
            f,
            "== {} : {verdict} (unique states {})",
            self.variant.name(),
            self.unique_states
        )?;
        for p in PROPERTIES {
            match self.violations.iter().find(|(name, _)| *name == p) {
                Some((_, path)) => {
                    writeln!(f, "  {p}: VIOLATED, counterexample:")?;
                    for (i, a) in path.iter().enumerate() {
                        writeln!(f, "    {:>2}. {a:?}", i + 1)?;
                    }
                }
                None if self.passed() => writeln!(f, "  {p}: holds")?,
                None => writeln!(f, "  {p}: no counterexample found")?,
            }
        }
        Ok(())
    }
}

/// BFS over the bounded state space: exhaustive for `Correct`, stopping at the first counterexample
/// for a broken variant.
pub fn check(variant: Variant) -> Outcome {
    let mut builder = GateModel::new(variant).checker();
    if variant != Variant::Correct {
        builder = builder.finish_when(HasDiscoveries::AnyFailures);
    }
    let checker = builder.spawn_bfs().join();
    let mut violations: Vec<(&'static str, Vec<Action>)> = checker
        .discoveries()
        .into_iter()
        .map(|(name, path): (&'static str, Path<State, Action>)| (name, path.into_actions()))
        .collect();
    violations.sort_by_key(|(name, _)| PROPERTIES.iter().position(|p| p == name));
    Outcome {
        variant,
        unique_states: checker.unique_state_count(),
        violations,
    }
}
