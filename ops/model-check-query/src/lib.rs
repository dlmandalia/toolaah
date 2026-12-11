//! U3.30 model of the query escalate path (M14+M21; 04-lld/09-delta-v048-table.md §1, §2, §4,
//! -txn.md §4-§5 and §7, -data.md §1-§2).
//!
//! One ask; two concurrent taps (UI and WA) as two-step transactions (a read at BEGIN, the writes
//! at COMMIT), with 3001 at BEGIN and 3006 on COMMIT; the `query_escalate` outbox rows of the ask
//! (handoff with a good, an empty or a mismatched destination, send, ack, late ack, `/fail` with a
//! seeded-definitive, seeded-ambiguous or unseeded class, the retry worker up to `MAX_AUTO`, lease
//! expiry and the kind's sweeper); the banner; every message that reached Dipen. The destination
//! (`dest_jid`) is fixed per run. Every committed action is one transaction. A broken variant is
//! the app doing the wrong thing, and the properties judge the committed state.

use std::fmt;

use stateright::{Checker, HasDiscoveries, Model, Path, Property};

/// Auto attempts (`auto_attempts <= 3`, txn §4-§5): HELD after the third pre-send fail.
pub const MAX_AUTO: u8 = 3;
/// Taps per ask: the UI and the WA tap.
pub const TAPS: u8 = 2;

/// Exactly one banner and at most one live outbox row per `ask_id`, one escalate key.
pub const ONE_ESCALATE: &str = "ONE_ESCALATE";
/// A `query_escalate` row never returns to NEW and never reaches DEAD.
pub const NEVER_NEW_DEAD: &str = "NEVER_NEW_DEAD";
/// A handoff never leaves its row NEW.
pub const HANDOFF: &str = "HANDOFF";
/// The lease and `allowlist_version` are set only at NEW -> CLAIMED.
pub const STAMP_AT_CLAIM: &str = "STAMP_AT_CLAIM";
/// Auto-retry only for a seeded `gowa_presend_class` class with a definitive failure.
pub const SEEDED_RETRY: &str = "SEEDED_RETRY";
/// No clerk resend from HELD/UNKNOWN.
pub const NO_RESEND: &str = "NO_RESEND";
/// Every message to Dipen goes through a CLAIMED row of this ask (no bypass, no unlinked id).
pub const VIA_CLAIM: &str = "VIA_CLAIM";
/// Every committed escalate has its banner, including after a 3006 retry.
pub const BANNER: &str = "BANNER";
/// No escalate without a tap.
pub const TAPPED: &str = "TAPPED";
/// `sometimes`: Dipen gets the message and the row is DONE.
pub const S_DONE: &str = "S_DONE";
/// `sometimes`: three seeded pre-send fails end HELD, banner present.
pub const S_HELD: &str = "S_HELD";
/// `sometimes`: an empty or mismatched destination ends UNKNOWN with no send, banner present.
pub const S_UNKNOWN_NO_DEST: &str = "S_UNKNOWN_NO_DEST";

pub const ALWAYS: [&str; 9] = [
    ONE_ESCALATE,
    NEVER_NEW_DEAD,
    HANDOFF,
    STAMP_AT_CLAIM,
    SEEDED_RETRY,
    NO_RESEND,
    VIA_CLAIM,
    BANNER,
    TAPPED,
];
pub const SOMETIMES: [&str; 3] = [S_DONE, S_HELD, S_UNKNOWN_NO_DEST];

/// The design and the query broken variants of table §4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// The generic sweeper re-queues an expired CLAIMED row to NEW.
    GenericSweeperRequeue,
    /// A handoff with an empty or mismatched destination rolls back and leaves the row NEW.
    HandoffFailLeavesNew,
    /// The escalate txn sets the lease and stamp at enqueue; it expires before the handoff.
    LeaseAtEnqueue,
    /// `/fail` with a class not in `gowa_presend_class` auto-retries.
    UnseededAutoRetry,
    /// An empty allowlist is retried at every handoff until DEAD.
    EmptyAllowlistToDead,
    /// The banner insert is its own txn; it is lost on the 3006 path.
    BannerLostOn3006,
    /// The escalate key is per tap, not `ask.id`: a later tap enqueues a second row.
    SecondEscalateKey,
    /// The clerk may resend from HELD/UNKNOWN.
    ClerkResend,
    /// An OPEN ask escalates with no tap.
    AutoEscalate,
    /// The bridge sends to GOWA directly, not through the outbox CLAIM.
    DirectGowa,
    /// A bridge re-fetch of an outbox id not linked to this ask auto-sends.
    UnlinkedAutoSend,
}

impl Variant {
    pub const ALL: [Variant; 12] = [
        Variant::Correct,
        Variant::GenericSweeperRequeue,
        Variant::HandoffFailLeavesNew,
        Variant::LeaseAtEnqueue,
        Variant::UnseededAutoRetry,
        Variant::EmptyAllowlistToDead,
        Variant::BannerLostOn3006,
        Variant::SecondEscalateKey,
        Variant::ClerkResend,
        Variant::AutoEscalate,
        Variant::DirectGowa,
        Variant::UnlinkedAutoSend,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::GenericSweeperRequeue => "generic-sweeper-requeue",
            Variant::HandoffFailLeavesNew => "handoff-fail-leaves-new",
            Variant::LeaseAtEnqueue => "lease-at-enqueue",
            Variant::UnseededAutoRetry => "unseeded-auto-retry",
            Variant::EmptyAllowlistToDead => "empty-allowlist-to-dead",
            Variant::BannerLostOn3006 => "banner-lost-on-3006",
            Variant::SecondEscalateKey => "second-escalate-key",
            Variant::ClerkResend => "clerk-resend",
            Variant::AutoEscalate => "auto-escalate",
            Variant::DirectGowa => "direct-gowa",
            Variant::UnlinkedAutoSend => "unlinked-auto-send",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The property the checker must report as failing (`None` for `Correct`).
    pub fn caught_by(self) -> Option<&'static str> {
        match self {
            Variant::Correct => None,
            Variant::GenericSweeperRequeue => Some(NEVER_NEW_DEAD),
            Variant::HandoffFailLeavesNew => Some(HANDOFF),
            Variant::LeaseAtEnqueue => Some(STAMP_AT_CLAIM),
            Variant::UnseededAutoRetry => Some(SEEDED_RETRY),
            Variant::EmptyAllowlistToDead => Some(NEVER_NEW_DEAD),
            Variant::BannerLostOn3006 => Some(BANNER),
            Variant::SecondEscalateKey => Some(ONE_ESCALATE),
            Variant::ClerkResend => Some(NO_RESEND),
            Variant::AutoEscalate => Some(TAPPED),
            Variant::DirectGowa => Some(VIA_CLAIM),
            Variant::UnlinkedAutoSend => Some(VIA_CLAIM),
        }
    }
}

/// The destination `dest_jid` gives the handoff (fixed for a run).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dest {
    /// `dipen_admin` JID present.
    Ok,
    /// No `dipen_admin` JID.
    Empty,
    /// The JID is classed `lks_group`.
    Mismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObState {
    New,
    Claimed,
    Done,
    Unknown,
    FailedPresend,
    Held,
    Dead,
}

impl ObState {
    fn live(self) -> bool {
        matches!(self, ObState::New | ObState::Claimed)
    }
}

/// The class a `/fail` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailClass {
    /// `local_log`: seeded in `gowa_presend_class`, definitive (nothing was sent).
    SeededDefinitive,
    /// Seeded but `definitive = false`.
    SeededAmbiguous,
    /// Not in `gowa_presend_class`.
    Unseeded,
}

/// Who enqueued an outbox row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The escalate txn of a tap; `key` is the idempotency key (`ask.id` = 0 in the design).
    Tap { key: u8 },
    /// The retry worker after a definitive pre-send fail of this class.
    Retry(FailClass),
    /// A clerk resend.
    Clerk,
    /// An escalate with no tap.
    Auto,
}

/// One `query_escalate` outbox row of the ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ob {
    pub origin: Origin,
    pub state: ObState,
    pub attempts: u8,
    /// `claim_until` is set.
    pub lease: bool,
    /// `claim_until` is behind the DB clock.
    pub expired: bool,
    /// `allowlist_version` is set.
    pub stamped: bool,
    /// The row has left NEW once.
    pub left_new: bool,
    /// A handoff txn on this row committed.
    pub handed: bool,
    /// GOWA accepted a message for this row.
    pub sent: bool,
    /// The class of the `/fail` that ended this row.
    pub fail: Option<FailClass>,
    /// The retry worker inserted the next attempt after this FAILED_PRESEND row.
    pub retried: bool,
}

/// How a message reached Dipen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Via {
    /// The bridge sent a CLAIMED row of this ask under a live lease.
    Claim,
    /// The bridge called GOWA with no outbox row.
    Direct,
    /// The bridge sent an outbox id that does not resolve to a row of this ask.
    Unlinked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AskState {
    Open,
    Escalated,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub dest: Dest,
    pub ask: AskState,
    pub banners: u8,
    pub obs: Vec<Ob>,
    pub sends: Vec<Via>,
    /// Taps begun (each tap is one user action, its retries included).
    pub taps: Vec<u8>,
    /// Taps between BEGIN and COMMIT.
    pub pending: Vec<u8>,
    /// Taps whose reply was lost (3001 or 3006) and that will retry the same key.
    pub retrying: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// A tap (UI = 0, WA = 1) BEGINs; `fail_begin`: 3001 at BEGIN, 0 writes, the client retries.
    TapBegin {
        tap: u8,
        fail_begin: bool,
    },
    /// The escalate txn of pending tap `n` COMMITs; `lost_reply`: the reply is 3006.
    TapCommit {
        n: u8,
        lost_reply: bool,
    },
    /// Handoff of NEW row `n` (N1, one txn).
    Handoff(u8),
    /// The bridge sends CLAIMED row `n` (start-guard: lease live).
    Send(u8),
    /// Device ack of row `n` (on time, or late on an UNKNOWN row).
    Ack(u8),
    /// `/fail` on CLAIMED row `n`.
    Fail(u8, FailClass),
    LeaseExpire(u8),
    /// The kind's sweeper on row `n`.
    Sweep(u8),
    /// The retry worker on FAILED_PRESEND row `n` (ask FOR UPDATE, then outbox).
    Retry(u8),
    /// Clerk resend of row `n` (variant only).
    ClerkResend(u8),
    /// Auto-escalate (variant only).
    AutoEscalate,
    /// Direct GOWA call (variant only).
    DirectSend,
    /// Re-fetch of an unlinked outbox id auto-sends (variant only).
    UnlinkedSend,
}

pub struct QueryModel {
    pub variant: Variant,
}

impl QueryModel {
    pub fn new(variant: Variant) -> Self {
        QueryModel { variant }
    }

    fn is(&self, v: Variant) -> bool {
        self.variant == v
    }

    fn new_row(&self, origin: Origin, attempts: u8) -> Ob {
        let at_enqueue = self.is(Variant::LeaseAtEnqueue);
        Ob {
            origin,
            state: ObState::New,
            attempts,
            lease: at_enqueue,
            expired: false,
            stamped: at_enqueue,
            left_new: false,
            handed: false,
            sent: false,
            fail: None,
            retried: false,
        }
    }

    /// The escalate txn (txn §4): ask CAS OPEN -> ESCALATED, banner, one outbox row; on a repeat
    /// with the same key, NFR-17 (no writes).
    fn escalate(&self, s: &mut State, tap: u8, lost_reply: bool) {
        let key = if self.is(Variant::SecondEscalateKey) {
            tap
        } else {
            0
        };
        let has_key = s
            .obs
            .iter()
            .any(|o| matches!(o.origin, Origin::Tap { key: k } if k == key));
        if s.ask == AskState::Escalated && has_key {
            return;
        }
        if s.obs.iter().any(|o| o.state.live()) {
            // uq_outbox_qe_live: the insert fails and the txn rolls back.
            return;
        }
        if s.ask == AskState::Escalated && !self.is(Variant::SecondEscalateKey) {
            return;
        }
        s.ask = AskState::Escalated;
        // Banner ON CONFLICT DO NOTHING; the variant writes it in a txn lost on the 3006 path.
        if s.banners == 0 && !(lost_reply && self.is(Variant::BannerLostOn3006)) {
            s.banners = 1;
        }
        let row = self.new_row(Origin::Tap { key }, 0);
        s.obs.push(row);
    }
}

impl Model for QueryModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        [Dest::Ok, Dest::Empty, Dest::Mismatch]
            .into_iter()
            .map(|dest| State {
                dest,
                ask: AskState::Open,
                banners: 0,
                obs: Vec::new(),
                sends: Vec::new(),
                taps: Vec::new(),
                pending: Vec::new(),
                retrying: Vec::new(),
            })
            .collect()
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        for tap in 0..TAPS {
            let fresh = !s.taps.contains(&tap);
            let retry = s.retrying.contains(&tap);
            let busy = s.pending.contains(&tap);
            if (fresh || retry) && !busy {
                for fail_begin in [false, true] {
                    actions.push(Action::TapBegin { tap, fail_begin });
                }
            }
        }
        for n in 0..s.pending.len() as u8 {
            for lost_reply in [false, true] {
                actions.push(Action::TapCommit { n, lost_reply });
            }
        }
        for (n, o) in s.obs.iter().enumerate() {
            let n = n as u8;
            match o.state {
                ObState::New => actions.push(Action::Handoff(n)),
                ObState::Claimed => {
                    if !o.expired {
                        if !o.sent {
                            actions.push(Action::Send(n));
                            for c in [
                                FailClass::SeededDefinitive,
                                FailClass::SeededAmbiguous,
                                FailClass::Unseeded,
                            ] {
                                actions.push(Action::Fail(n, c));
                            }
                        } else {
                            actions.push(Action::Ack(n));
                        }
                        actions.push(Action::LeaseExpire(n));
                    } else {
                        actions.push(Action::Sweep(n));
                    }
                }
                ObState::Unknown => {
                    if o.sent {
                        actions.push(Action::Ack(n));
                    }
                }
                ObState::FailedPresend if !o.retried => actions.push(Action::Retry(n)),
                _ => {}
            }
            if self.is(Variant::LeaseAtEnqueue) && o.state == ObState::New && !o.expired {
                actions.push(Action::LeaseExpire(n));
            }
            if self.is(Variant::ClerkResend) && matches!(o.state, ObState::Held | ObState::Unknown)
            {
                actions.push(Action::ClerkResend(n));
            }
        }
        if self.is(Variant::AutoEscalate) && s.ask == AskState::Open {
            actions.push(Action::AutoEscalate);
        }
        if self.is(Variant::DirectGowa) && s.ask == AskState::Escalated && s.sends.is_empty() {
            actions.push(Action::DirectSend);
        }
        if self.is(Variant::UnlinkedAutoSend) && s.sends.is_empty() {
            actions.push(Action::UnlinkedSend);
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::TapBegin { tap, fail_begin } => {
                if !s.taps.contains(&tap) {
                    s.taps.push(tap);
                }
                s.retrying.retain(|t| *t != tap);
                if fail_begin {
                    // 3001 at BEGIN: 0 writes; the client retries the same key.
                    s.retrying.push(tap);
                } else {
                    s.pending.push(tap);
                }
            }
            Action::TapCommit { n, lost_reply } => {
                let tap = s.pending.remove(usize::from(n));
                self.escalate(&mut s, tap, lost_reply);
                // 3006: it committed, but the client sees an error and retries the same key.
                if lost_reply && !s.retrying.contains(&tap) {
                    s.retrying.push(tap);
                }
            }
            Action::Handoff(n) => {
                let dest = s.dest;
                let empty_to_dead = self.is(Variant::EmptyAllowlistToDead);
                let o = &mut s.obs[usize::from(n)];
                if o.expired {
                    // Lease-at-enqueue: the 10 s burned in the wait; the row is UNKNOWN, not sent.
                    o.state = ObState::Unknown;
                    o.left_new = true;
                    o.handed = true;
                    return Some(s);
                }
                match dest {
                    Dest::Ok => {
                        o.state = ObState::Claimed;
                        o.lease = true;
                        o.stamped = true;
                        o.left_new = true;
                        o.handed = true;
                    }
                    _ if self.is(Variant::HandoffFailLeavesNew) => o.handed = true,
                    _ if empty_to_dead => {
                        o.attempts += 1;
                        o.handed = true;
                        if o.attempts > MAX_AUTO {
                            o.state = ObState::Dead;
                            o.left_new = true;
                        }
                    }
                    // One UPDATE CLAIM + stamp, then CLAIMED -> UNKNOWN in the same txn (R2-1).
                    _ => {
                        o.state = ObState::Unknown;
                        o.lease = true;
                        o.stamped = true;
                        o.left_new = true;
                        o.handed = true;
                    }
                }
            }
            Action::Send(n) => {
                s.obs[usize::from(n)].sent = true;
                s.sends.push(Via::Claim);
            }
            Action::Ack(n) => s.obs[usize::from(n)].state = ObState::Done,
            Action::Fail(n, class) => {
                let o = &mut s.obs[usize::from(n)];
                let retry = class == FailClass::SeededDefinitive
                    || (class == FailClass::Unseeded && self.is(Variant::UnseededAutoRetry));
                o.state = if !retry {
                    // 2018: `/unknown`, no auto-retry.
                    ObState::Unknown
                } else if o.attempts + 1 >= MAX_AUTO {
                    ObState::Held
                } else {
                    ObState::FailedPresend
                };
                o.fail = Some(class);
            }
            Action::LeaseExpire(n) => s.obs[usize::from(n)].expired = true,
            Action::Sweep(n) => {
                let requeue = self.is(Variant::GenericSweeperRequeue);
                let o = &mut s.obs[usize::from(n)];
                if requeue {
                    o.state = ObState::New;
                    o.expired = false;
                } else {
                    o.state = ObState::Unknown;
                }
            }
            Action::Retry(n) => {
                let o = &mut s.obs[usize::from(n)];
                o.retried = true;
                let (class, attempts) = (o.fail.expect("FAILED_PRESEND has a class"), o.attempts);
                let row = self.new_row(Origin::Retry(class), attempts + 1);
                s.obs.push(row);
            }
            Action::ClerkResend(n) => {
                let attempts = s.obs[usize::from(n)].attempts;
                let row = self.new_row(Origin::Clerk, attempts);
                s.obs.push(row);
            }
            Action::AutoEscalate => {
                s.ask = AskState::Escalated;
                s.banners = 1;
                let row = self.new_row(Origin::Auto, 0);
                s.obs.push(row);
            }
            Action::DirectSend => s.sends.push(Via::Direct),
            Action::UnlinkedSend => s.sends.push(Via::Unlinked),
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(ONE_ESCALATE, |_, s: &State| {
                let keys = |k: u8| {
                    s.obs
                        .iter()
                        .any(|o| matches!(o.origin, Origin::Tap { key } if key == k))
                };
                s.banners <= 1
                    && s.obs.iter().filter(|o| o.state.live()).count() <= 1
                    && (0..TAPS).filter(|k| keys(*k)).count() <= 1
            }),
            Property::always(NEVER_NEW_DEAD, |_, s: &State| {
                s.obs
                    .iter()
                    .all(|o| !(o.left_new && o.state == ObState::New) && o.state != ObState::Dead)
            }),
            Property::always(HANDOFF, |_, s: &State| {
                s.obs.iter().all(|o| !(o.handed && o.state == ObState::New))
            }),
            Property::always(STAMP_AT_CLAIM, |_, s: &State| {
                s.obs.iter().all(|o| o.left_new || !(o.lease || o.stamped))
            }),
            Property::always(SEEDED_RETRY, |_, s: &State| {
                s.obs.iter().all(|o| match o.origin {
                    Origin::Retry(c) => c == FailClass::SeededDefinitive,
                    _ => true,
                })
            }),
            Property::always(NO_RESEND, |_, s: &State| {
                s.obs.iter().all(|o| o.origin != Origin::Clerk)
            }),
            Property::always(VIA_CLAIM, |_, s: &State| {
                s.sends.iter().all(|v| *v == Via::Claim)
            }),
            Property::always(BANNER, |_, s: &State| {
                s.ask == AskState::Open || s.banners == 1
            }),
            Property::always(TAPPED, |_, s: &State| {
                s.ask == AskState::Open || !s.taps.is_empty()
            }),
            Property::sometimes(S_DONE, |_, s: &State| {
                s.sends.len() == 1 && s.obs.iter().any(|o| o.state == ObState::Done)
            }),
            Property::sometimes(S_HELD, |_, s: &State| {
                s.banners == 1 && s.obs.iter().any(|o| o.state == ObState::Held)
            }),
            Property::sometimes(S_UNKNOWN_NO_DEST, |_, s: &State| {
                s.dest != Dest::Ok
                    && s.banners == 1
                    && s.sends.is_empty()
                    && s.obs.iter().any(|o| o.state == ObState::Unknown)
            }),
        ]
    }
}

/// One checker run.
pub struct Outcome {
    pub variant: Variant,
    pub unique_states: usize,
    /// `always` properties with a counterexample path.
    pub counterexamples: Vec<(&'static str, Vec<Action>)>,
    /// `sometimes` properties with no example in the whole space.
    pub unreachable: Vec<&'static str>,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.counterexamples.is_empty() && self.unreachable.is_empty()
    }

    /// The checker reported `property` as failing.
    pub fn failed(&self, property: &str) -> bool {
        self.counterexamples.iter().any(|(p, _)| *p == property)
            || self.unreachable.contains(&property)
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
        for (p, path) in &self.counterexamples {
            writeln!(f, "  {p}: VIOLATED, counterexample:")?;
            for (i, a) in path.iter().enumerate() {
                writeln!(f, "    {:>2}. {a:?}", i + 1)?;
            }
        }
        for p in &self.unreachable {
            writeln!(f, "  {p}: never reached in the whole state space")?;
        }
        Ok(())
    }
}

/// BFS over the bounded space. `Correct` explores it all; a broken variant stops at the first
/// counterexample for the property it names.
pub fn check(variant: Variant) -> Outcome {
    let mut builder = QueryModel::new(variant).checker();
    if let Some(p) = variant.caught_by() {
        builder = builder.finish_when(HasDiscoveries::AnyOf([p].into_iter().collect()));
    } else {
        builder = builder.finish_when(HasDiscoveries::AllFailures);
    }
    let checker = builder.spawn_bfs().join();
    let found = checker.discoveries();
    let mut counterexamples: Vec<(&'static str, Vec<Action>)> = found
        .iter()
        .filter(|(name, _)| ALWAYS.contains(name))
        .map(|(name, path): (&&'static str, &Path<State, Action>)| {
            (*name, path.clone().into_actions())
        })
        .collect();
    counterexamples.sort_by_key(|(name, _)| ALWAYS.iter().position(|p| p == name));
    let unreachable = if checker.is_done() && variant.caught_by().is_none() {
        SOMETIMES
            .into_iter()
            .filter(|p| !found.contains_key(p))
            .collect()
    } else {
        Vec::new()
    };
    Outcome {
        variant,
        unique_states: checker.unique_state_count(),
        counterexamples,
        unreachable,
    }
}
