//! U3.28 model of booking_post (M09+M21; 04-lld/08-delta-v042-table.md §2-3, -txn.md §1-5,
//! -data.md §2).
//!
//! One deal (`dup_key`) with at most `MAX_BOOKINGS` confirms, the booking outbox rows of each, the
//! bridge (hand, send, ack, `/fail`, `/unknown`, all of which may arrive late or repeat), the lease
//! sweeper, the clerk (mark-sent, resend, drop), ask answers, one Settings write and one midnight.
//! Every action is one committed transaction. The model is the app logic, not the DB guards: a
//! broken variant is the app doing the wrong thing, and the properties judge the committed state.

use std::fmt;
use std::sync::OnceLock;

use stateright::{Checker, HasDiscoveries, Model, Path, Property};

/// Auto attempts per resend chain (`auto_attempts <= 3`, txn §4).
pub const MAX_AUTO: u8 = 3;
/// Clerk resends per booking.
pub const MAX_MANUAL: u8 = 1;
/// Confirms of the one deal: the first, and a re-confirm after DROPPED (R17). Only the first acts
/// after its intent; the re-confirm is checked through its intent commit.
pub const MAX_BOOKINGS: usize = 2;
/// Asks per booking (F6 conflict, 23505, ask re-raised).
pub const MAX_ASKS: u8 = 2;
/// Trade days: one midnight.
pub const MAX_DAY: u8 = 1;

pub const P1: &str = "P1";
pub const P2: &str = "P2";
pub const P3: &str = "P3";
pub const P4: &str = "P4";
pub const P5: &str = "P5";
pub const P6: &str = "P6";
pub const P7: &str = "P7";
pub const P8: &str = "P8";
pub const P9: &str = "P9";
pub const P10: &str = "P10";
pub const P11: &str = "P11";
pub const P12: &str = "P12";
pub const P13: &str = "P13";
pub const P14: &str = "P14";
pub const EDGES: &str = "EDGES";
pub const F8: &str = "F8";
/// `sometimes`: a re-confirm after DROPPED is reachable (catches `uq_bp_dup` without the exclusion).
pub const S_RECONFIRM: &str = "S_RECONFIRM";
/// `sometimes`: a classify-fail holds the booking (HELD_UNPOSTED, alert, outbox RETIRED) (L4).
pub const S_CLASSIFY_HELD: &str = "S_CLASSIFY_HELD";
/// `sometimes`: an F6-conflict ack leaves the booking ACKED with its outbox row DONE (L8).
pub const S_CONFLICT_DONE: &str = "S_CONFLICT_DONE";
/// `sometimes`: a 23505 at the trade insert ends ACKED with an ask (L9).
pub const S_DUP_ACKED: &str = "S_DUP_ACKED";

/// `always` properties, then `sometimes` ones.
pub const ALWAYS: [&str; 16] = [
    P1, P2, P3, P4, P5, P6, P7, P8, P9, P10, P11, P12, P13, P14, EDGES, F8,
];
pub const SOMETIMES: [&str; 4] = [S_RECONFIRM, S_CLASSIFY_HELD, S_CONFLICT_DONE, S_DUP_ACKED];

/// The design and the broken variants of table §3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// `uq_bp_dup` without `WHERE state <> 'DROPPED'`.
    UqDupNoDroppedExclusion,
    /// Clerk drop allowed from ACKED.
    AckedDrop,
    /// The intent commits a durable NEW booking_post; the outbox row comes later.
    DurableNew,
    /// L1: the sweeper DELETEs the live booking outbox row and reinserts it NEW.
    DeleteReinsert,
    /// L2: a re-ack after POSTED/DROPPED moves the booking to ACKED (2017 on the DB).
    ReAckToAcked,
    /// L3: ask-answer locks `ask` before `booking_post`.
    AskBeforeBookingPost,
    /// L4: classify-fail retires the row but leaves the booking SENDING.
    ClassifyFailLeavesSending,
    /// L5: a Settings write adds the ambiguous `timeout` class to `gowa_presend_class`.
    SettingsAddsFailClass,
    /// L8: the F6-conflict branch leaves the outbox row CLAIMED.
    ConflictLeavesClaimed,
    /// L9: 23505 at the trade insert is a 500 (no `ROLLBACK TO SAVEPOINT`).
    DupTo500,
    /// R2-1: a late ack on an UNKNOWN row marks it DONE with the parent still SENDING.
    UnknownDoneParentSending,
}

impl Variant {
    pub const ALL: [Variant; 12] = [
        Variant::Correct,
        Variant::UqDupNoDroppedExclusion,
        Variant::AckedDrop,
        Variant::DurableNew,
        Variant::DeleteReinsert,
        Variant::ReAckToAcked,
        Variant::AskBeforeBookingPost,
        Variant::ClassifyFailLeavesSending,
        Variant::SettingsAddsFailClass,
        Variant::ConflictLeavesClaimed,
        Variant::DupTo500,
        Variant::UnknownDoneParentSending,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::UqDupNoDroppedExclusion => "uq-bp-dup-no-dropped-exclusion",
            Variant::AckedDrop => "acked-drop",
            Variant::DurableNew => "durable-new",
            Variant::DeleteReinsert => "l1-delete-reinsert",
            Variant::ReAckToAcked => "l2-re-ack-to-acked",
            Variant::AskBeforeBookingPost => "l3-ask-before-booking-post",
            Variant::ClassifyFailLeavesSending => "l4-classify-fail-leaves-sending",
            Variant::SettingsAddsFailClass => "l5-settings-adds-fail-class",
            Variant::ConflictLeavesClaimed => "l8-conflict-leaves-claimed",
            Variant::DupTo500 => "l9-23505-to-500",
            Variant::UnknownDoneParentSending => "r2-1-unknown-done-parent-sending",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The property the checker must report as failing for this variant (`None` for `Correct`).
    pub fn caught_by(self) -> Option<&'static str> {
        match self {
            Variant::Correct => None,
            Variant::UqDupNoDroppedExclusion => Some(S_RECONFIRM),
            Variant::AckedDrop => Some(EDGES),
            Variant::DurableNew => Some(EDGES),
            Variant::DeleteReinsert => Some(P12),
            Variant::ReAckToAcked => Some(P13),
            Variant::AskBeforeBookingPost => Some(F8),
            Variant::ClassifyFailLeavesSending => Some(S_CLASSIFY_HELD),
            Variant::SettingsAddsFailClass => Some(P9),
            Variant::ConflictLeavesClaimed => Some(S_CONFLICT_DONE),
            Variant::DupTo500 => Some(S_DUP_ACKED),
            Variant::UnknownDoneParentSending => Some(P14),
        }
    }
}

/// `booking_post.state`. `New` exists only for the durable-NEW variant (R3-3c).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BpState {
    New,
    Sending,
    Acked,
    SendUnknown,
    Posted,
    HeldUnposted,
    Dropped,
}

/// Table §2 edge set (T3). An insert must be SENDING.
pub fn edge_allowed(from: BpState, to: BpState) -> bool {
    use BpState::*;
    match from {
        Sending => matches!(to, Sending | Acked | SendUnknown | Posted | HeldUnposted),
        Acked => matches!(to, Acked | Posted),
        SendUnknown | HeldUnposted => matches!(to, Sending | Acked | Posted | Dropped),
        New | Posted | Dropped => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AckKind {
    Device,
    Clerk,
}

/// Why the open ask was raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AskReason {
    F6,
    Dup,
}

/// One `booking_post` row (`bp{state, auto, manual, seq, ver, ack_kind}` plus the columns the
/// properties read).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bp {
    pub state: BpState,
    pub auto: u8,
    pub manual: u8,
    pub seq: u8,
    pub ver: u8,
    pub ack_kind: Option<AckKind>,
    pub acked_by: bool,
    pub seen: bool,
    /// Index into `State::obs` of `ack_outbox_id`.
    pub ack_ob: Option<u8>,
    pub dup_seq: u8,
    pub trade_day: u8,
    pub ask: Option<AskReason>,
    pub asks: u8,
}

/// Outbox row states of the booking kind (DEAD is never written; P4 watches for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObState {
    New,
    Claimed,
    Done,
    Unknown,
    FailedPresend,
    Retired,
}

impl ObState {
    fn live(self) -> bool {
        matches!(self, ObState::New | ObState::Claimed)
    }
}

/// One booking outbox row (`{attempt, state, claim_until}`) and the bridge's log for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ob {
    pub bp: u8,
    pub attempt: u8,
    /// Attempt of a resend chain the clerk started (its group message is manual).
    pub manual: bool,
    pub state: ObState,
    /// `claim_until` still ahead of the DB clock.
    pub lease_live: bool,
    /// Bridge log: the row was handed (CLAIMED) to the bridge.
    pub handed: bool,
    /// Bridge log: GOWA accepted the message (a group message exists).
    pub sent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Trade {
    pub bp: u8,
    pub trade_day: u8,
}

/// A message in the LKS group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupMsg {
    pub bp: u8,
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertKind {
    Held,
    SendUnknown,
}

/// Ghost violation flags, set from the committed transition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ghost {
    pub p4: bool,
    pub p7: bool,
    pub p12: bool,
    pub p13: bool,
    pub p14: bool,
    pub edges: bool,
    pub f8: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    /// Clock IST trade day.
    pub day: u8,
    pub bps: Vec<Bp>,
    pub obs: Vec<Ob>,
    pub trades: Vec<Trade>,
    pub group_msgs: Vec<GroupMsg>,
    /// Live (unretired) non-WA alerts.
    pub alerts: Vec<(u8, AlertKind)>,
    /// `gowa_presend_class` holds the ambiguous `timeout` class (only `local_log` is seeded).
    pub presend_timeout: bool,
    pub ghost: Ghost,
}

/// Outcome of the F6 + `dup_key` revalidation and the trade insert in the ack/post txn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Post {
    /// CAS POSTED and the trade insert succeed.
    Ok,
    /// F6 or `dup_key` revalidation finds a conflict.
    F6Conflict,
    /// The trade insert hits 23505 after the CAS (R2-6).
    Dup23505,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    /// "same": F6 still clear, post.
    Same,
    /// "same", but F6 changed again: stay ACKED, new ask.
    SameConflict,
    /// "distinct": `dup_seq + 1`, then post.
    Distinct,
    /// Ask expired: stay ACKED, new ask.
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Intent txn (txn §2): booking_post SENDING + outbox NEW in one COMMIT.
    Confirm,
    /// Durable-NEW variant only: NEW -> SENDING and its outbox row.
    Promote(u8),
    Midnight,
    /// Handoff claims row `n` with a 10 s lease.
    Handoff(u8),
    /// Classify-fail at handoff (L4).
    ClassifyFail(u8),
    LeaseExpire(u8),
    /// The bridge sends row `n` to GOWA (start-guard: lease still live).
    Send(u8),
    /// Device ack for row `n` (first, re-ack, or late on an UNKNOWN row).
    Ack(u8, Post),
    /// `/fail` with class `local_log`: definitive, nothing was sent.
    FailPresend(u8),
    /// `/fail` with class `timeout`: the message may have been sent.
    FailTimeout(u8),
    /// `/unknown` from the bridge.
    Unknown(u8),
    /// Lease sweeper on row `n`.
    Sweep(u8),
    /// Clerk mark-sent (human-ack, seen in the group).
    MarkSent(u8, Post),
    Resend(u8),
    Drop(u8),
    AskAnswer(u8, Answer),
    /// A Settings write that tries to add a `/fail` class.
    SettingsWrite,
}

/// `contracts/sql/lock_order.txt`, the one F8 order.
pub fn lock_order() -> &'static [&'static str] {
    static ORDER: OnceLock<Vec<&'static str>> = OnceLock::new();
    ORDER.get_or_init(|| {
        include_str!("../../../contracts/sql/lock_order.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    })
}

fn lock_index(table: &str) -> usize {
    lock_order()
        .iter()
        .position(|t| *t == table)
        .unwrap_or_else(|| panic!("{table} not in lock_order.txt"))
}

pub struct BookingModel {
    pub variant: Variant,
}

impl BookingModel {
    pub fn new(variant: Variant) -> Self {
        BookingModel { variant }
    }

    fn is(&self, v: Variant) -> bool {
        self.variant == v
    }

    /// One txn's lock sequence: F8 fails if any index decreases.
    fn locks(s: &mut State, tables: &[&str]) {
        let idx: Vec<usize> = tables.iter().map(|t| lock_index(t)).collect();
        if idx.windows(2).any(|w| w[1] < w[0]) {
            s.ghost.f8 = true;
        }
    }

    /// CAS with `version + 1`; EDGES fails off the table §2 edge set.
    fn set_state(s: &mut State, b: usize, to: BpState) {
        let bp = &mut s.bps[b];
        if !edge_allowed(bp.state, to) {
            s.ghost.edges = true;
        }
        bp.state = to;
        bp.ver += 1;
        if !matches!(to, BpState::SendUnknown | BpState::HeldUnposted) {
            s.alerts.retain(|(ab, _)| usize::from(*ab) != b);
        }
    }

    fn alert(s: &mut State, b: usize, kind: AlertKind) {
        let a = (b as u8, kind);
        if !s.alerts.contains(&a) {
            s.alerts.push(a);
            s.alerts.sort_by_key(|(ab, k)| (*ab, *k as u8));
        }
    }

    fn insert_ob(s: &mut State, b: usize) {
        let bp = s.bps[b];
        s.obs.push(Ob {
            bp: b as u8,
            attempt: bp.seq,
            manual: bp.manual > 0,
            state: ObState::New,
            lease_live: false,
            handed: false,
            sent: false,
        });
    }

    fn set_ob(s: &mut State, n: usize, to: ObState) {
        let from = s.obs[n].state;
        if to == ObState::New && from != ObState::New {
            s.ghost.p4 = true;
        }
        if from == ObState::Unknown && to == ObState::Done {
            let parent = s.bps[usize::from(s.obs[n].bp)].state;
            if !matches!(parent, BpState::Posted | BpState::Acked) {
                s.ghost.p14 = true;
            }
        }
        s.obs[n].state = to;
    }

    /// Outbox step of the ack/post and clerk txns (L8: at its slot in both branches): the acked row
    /// DONE, every other live row of the `idem_key` RETIRED.
    fn close_rows(&self, s: &mut State, b: usize, acked: Option<usize>, conflict: bool) {
        if conflict && self.is(Variant::ConflictLeavesClaimed) {
            return;
        }
        for n in 0..s.obs.len() {
            if usize::from(s.obs[n].bp) != b {
                continue;
            }
            let st = s.obs[n].state;
            if Some(n) == acked {
                if matches!(st, ObState::Claimed | ObState::Unknown) {
                    BookingModel::set_ob(s, n, ObState::Done);
                }
            } else if st.live() {
                BookingModel::set_ob(s, n, ObState::Retired);
            }
        }
    }

    /// Ack/post txn (txn §3) for a device ack of row `acked`, or a clerk mark-sent (txn §5).
    fn ack_post(&self, s: &mut State, b: usize, acked: Option<usize>, kind: AckKind, post: Post) {
        let before = s.bps[b];
        if matches!(before.state, BpState::Posted | BpState::Dropped) {
            // L2: after the row lock, NFR-17 / audit and return; must not reach T3.
            if self.is(Variant::ReAckToAcked) {
                BookingModel::locks(s, &["booking_post", "ask", "outbox", "ledger_head"]);
                BookingModel::set_state(s, b, BpState::Acked);
                if before.state == BpState::Posted {
                    s.ghost.p13 = true;
                }
            }
            return;
        }
        if let Some(n) = acked
            && self.is(Variant::UnknownDoneParentSending)
            && s.obs[n].state == ObState::Unknown
            && before.state == BpState::Sending
        {
            BookingModel::locks(s, &["booking_post", "outbox"]);
            BookingModel::set_ob(s, n, ObState::Done);
            return;
        }
        let ack = |s: &mut State| {
            let bp = &mut s.bps[b];
            bp.ack_kind = Some(kind);
            if kind == AckKind::Clerk {
                bp.acked_by = true;
                bp.seen = true;
            } else {
                bp.ack_ob = acked.map(|n| n as u8);
            }
        };
        match post {
            Post::Ok => {
                BookingModel::locks(s, &["booking_post", "trade", "outbox", "ledger_head"]);
                BookingModel::set_state(s, b, BpState::Posted);
                ack(s);
                s.bps[b].ask = None;
                let trade_day = s.bps[b].trade_day;
                s.trades.push(Trade {
                    bp: b as u8,
                    trade_day,
                });
                self.close_rows(s, b, acked, false);
            }
            Post::F6Conflict | Post::Dup23505 => {
                if post == Post::Dup23505 && self.is(Variant::DupTo500) {
                    return;
                }
                BookingModel::locks(s, &["booking_post", "ask", "outbox", "ledger_head"]);
                BookingModel::set_state(s, b, BpState::Acked);
                ack(s);
                let bp = &mut s.bps[b];
                bp.ask = Some(if post == Post::F6Conflict {
                    AskReason::F6
                } else {
                    AskReason::Dup
                });
                bp.asks += 1;
                self.close_rows(s, b, acked, true);
            }
        }
    }

    /// `/fail` retry or 3rd-fail hold (txn §4).
    fn fail(&self, s: &mut State, n: usize) {
        let ob = s.obs[n];
        let b = usize::from(ob.bp);
        let bp = s.bps[b];
        if !(bp.state == BpState::Sending
            && bp.auto < MAX_AUTO
            && ob.attempt == bp.seq
            && ob.state == ObState::Claimed)
        {
            return;
        }
        BookingModel::locks(s, &["booking_post", "outbox"]);
        BookingModel::set_ob(s, n, ObState::FailedPresend);
        s.bps[b].auto += 1;
        if s.bps[b].auto < MAX_AUTO {
            s.bps[b].seq += 1;
            BookingModel::set_state(s, b, BpState::Sending);
            BookingModel::insert_ob(s, b);
        } else {
            BookingModel::set_state(s, b, BpState::HeldUnposted);
            BookingModel::alert(s, b, AlertKind::Held);
        }
    }

    /// Lease expiry (sweeper) or `/unknown` (txn §4).
    fn unknown(&self, s: &mut State, n: usize, sweeper: bool) {
        let ob = s.obs[n];
        let b = usize::from(ob.bp);
        let bp = s.bps[b];
        if !(bp.state == BpState::Sending
            && ob.attempt == bp.seq
            && ob.state == ObState::Claimed
            && (!sweeper || !ob.lease_live))
        {
            return;
        }
        BookingModel::locks(s, &["booking_post", "outbox"]);
        if sweeper && self.is(Variant::DeleteReinsert) {
            // Generic requeue: DELETE the CLAIMED row, INSERT it again as NEW.
            s.ghost.p12 = true;
            s.obs[n].state = ObState::New;
            s.obs[n].handed = false;
            s.obs[n].sent = false;
            return;
        }
        BookingModel::set_state(s, b, BpState::SendUnknown);
        BookingModel::set_ob(s, n, ObState::Unknown);
        BookingModel::alert(s, b, AlertKind::SendUnknown);
    }
}

impl Model for BookingModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            day: 0,
            bps: Vec::new(),
            obs: Vec::new(),
            trades: Vec::new(),
            group_msgs: Vec::new(),
            alerts: Vec::new(),
            presend_timeout: false,
            ghost: Ghost::default(),
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        if s.bps.len() < MAX_BOOKINGS {
            let blocked = s.bps.iter().any(|bp| {
                bp.dup_seq == 0
                    && (bp.state != BpState::Dropped || self.is(Variant::UqDupNoDroppedExclusion))
            });
            if !blocked {
                actions.push(Action::Confirm);
            }
        }
        if s.day < MAX_DAY {
            actions.push(Action::Midnight);
        }
        if !s.presend_timeout {
            actions.push(Action::SettingsWrite);
        }
        // Only the first booking acts: the re-confirm after DROPPED is checked through its intent.
        for (b, bp) in s.bps.iter().enumerate().take(1) {
            let b = b as u8;
            match bp.state {
                BpState::New => actions.push(Action::Promote(b)),
                BpState::SendUnknown | BpState::HeldUnposted => {
                    if bp.manual < MAX_MANUAL {
                        actions.push(Action::Resend(b));
                    }
                    actions.push(Action::Drop(b));
                }
                BpState::Acked if self.is(Variant::AckedDrop) => actions.push(Action::Drop(b)),
                _ => {}
            }
            if matches!(
                bp.state,
                BpState::SendUnknown | BpState::Acked | BpState::HeldUnposted
            ) {
                actions.push(Action::MarkSent(b, Post::Ok));
                if bp.asks < MAX_ASKS {
                    actions.push(Action::MarkSent(b, Post::F6Conflict));
                    actions.push(Action::MarkSent(b, Post::Dup23505));
                }
            }
            if bp.state == BpState::Acked && bp.ask.is_some() {
                actions.push(Action::AskAnswer(b, Answer::Same));
                actions.push(Action::AskAnswer(b, Answer::Distinct));
                if bp.asks < MAX_ASKS {
                    actions.push(Action::AskAnswer(b, Answer::SameConflict));
                    actions.push(Action::AskAnswer(b, Answer::Expired));
                }
            }
        }
        for (n, ob) in s.obs.iter().enumerate().filter(|(_, o)| o.bp == 0) {
            let n = n as u8;
            let bp = s.bps[usize::from(ob.bp)];
            match ob.state {
                ObState::New if bp.state == BpState::Sending => {
                    actions.push(Action::Handoff(n));
                    actions.push(Action::ClassifyFail(n));
                }
                ObState::Claimed if ob.lease_live => {
                    actions.push(Action::LeaseExpire(n));
                    if !ob.sent {
                        actions.push(Action::Send(n));
                    }
                }
                ObState::Claimed => actions.push(Action::Sweep(n)),
                _ => {}
            }
            if ob.handed {
                // Late and repeated bridge calls: stale `/fail`, `/unknown`, re-ack.
                actions.push(Action::Unknown(n));
                actions.push(Action::FailTimeout(n));
                if !ob.sent {
                    actions.push(Action::FailPresend(n));
                }
            }
            if ob.sent {
                actions.push(Action::Ack(n, Post::Ok));
                if bp.asks < MAX_ASKS {
                    actions.push(Action::Ack(n, Post::F6Conflict));
                    actions.push(Action::Ack(n, Post::Dup23505));
                }
            }
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::Confirm => {
                BookingModel::locks(
                    &mut s,
                    &["msg_claim", "booking_post", "outbox", "ledger_head"],
                );
                let state = if self.is(Variant::DurableNew) {
                    BpState::New
                } else {
                    BpState::Sending
                };
                if state != BpState::Sending {
                    s.ghost.edges = true;
                }
                s.bps.push(Bp {
                    state,
                    auto: 0,
                    manual: 0,
                    seq: 1,
                    ver: 1,
                    ack_kind: None,
                    acked_by: false,
                    seen: false,
                    ack_ob: None,
                    dup_seq: 0,
                    trade_day: s.day,
                    ask: None,
                    asks: 0,
                });
                if state == BpState::Sending {
                    let b = s.bps.len() - 1;
                    BookingModel::insert_ob(&mut s, b);
                }
            }
            Action::Promote(b) => {
                let b = usize::from(b);
                BookingModel::set_state(&mut s, b, BpState::Sending);
                BookingModel::insert_ob(&mut s, b);
            }
            Action::Midnight => s.day += 1,
            Action::Handoff(n) => {
                let ob = &mut s.obs[usize::from(n)];
                ob.state = ObState::Claimed;
                ob.lease_live = true;
                ob.handed = true;
            }
            Action::ClassifyFail(n) => {
                let n = usize::from(n);
                let b = usize::from(s.obs[n].bp);
                BookingModel::locks(&mut s, &["booking_post", "outbox"]);
                if !self.is(Variant::ClassifyFailLeavesSending) {
                    BookingModel::set_state(&mut s, b, BpState::HeldUnposted);
                    BookingModel::alert(&mut s, b, AlertKind::Held);
                }
                BookingModel::set_ob(&mut s, n, ObState::Retired);
            }
            Action::LeaseExpire(n) => s.obs[usize::from(n)].lease_live = false,
            Action::Send(n) => {
                let ob = s.obs[usize::from(n)];
                if s.bps[usize::from(ob.bp)].state == BpState::SendUnknown && !ob.manual {
                    s.ghost.p7 = true;
                }
                s.obs[usize::from(n)].sent = true;
                s.group_msgs.push(GroupMsg {
                    bp: ob.bp,
                    auto: !ob.manual,
                });
                s.group_msgs.sort_by_key(|m| (m.bp, m.auto));
            }
            Action::Ack(n, post) => {
                let n = usize::from(n);
                let b = usize::from(s.obs[n].bp);
                self.ack_post(&mut s, b, Some(n), AckKind::Device, post);
            }
            Action::FailPresend(n) => self.fail(&mut s, usize::from(n)),
            Action::FailTimeout(n) => {
                if s.presend_timeout {
                    self.fail(&mut s, usize::from(n));
                } else {
                    self.unknown(&mut s, usize::from(n), false);
                }
            }
            Action::Unknown(n) => self.unknown(&mut s, usize::from(n), false),
            Action::Sweep(n) => self.unknown(&mut s, usize::from(n), true),
            Action::MarkSent(b, post) => {
                self.ack_post(&mut s, usize::from(b), None, AckKind::Clerk, post);
            }
            Action::Resend(b) => {
                let b = usize::from(b);
                BookingModel::locks(&mut s, &["booking_post", "outbox", "ledger_head"]);
                let bp = &mut s.bps[b];
                bp.auto = 0;
                bp.manual += 1;
                bp.seq += 1;
                BookingModel::set_state(&mut s, b, BpState::Sending);
                BookingModel::insert_ob(&mut s, b);
            }
            Action::Drop(b) => {
                let b = usize::from(b);
                BookingModel::locks(&mut s, &["booking_post", "ask", "outbox", "ledger_head"]);
                BookingModel::set_state(&mut s, b, BpState::Dropped);
                s.bps[b].ask = None;
                self.close_rows(&mut s, b, None, false);
            }
            Action::AskAnswer(b, answer) => {
                let b = usize::from(b);
                let order: &[&str] = if self.is(Variant::AskBeforeBookingPost) {
                    &["ask", "booking_post", "trade", "outbox", "ledger_head"]
                } else {
                    &["booking_post", "trade", "ask", "outbox", "ledger_head"]
                };
                BookingModel::locks(&mut s, order);
                match answer {
                    Answer::Same | Answer::Distinct => {
                        if answer == Answer::Distinct {
                            s.bps[b].dup_seq += 1;
                            BookingModel::set_state(&mut s, b, BpState::Acked);
                        }
                        BookingModel::set_state(&mut s, b, BpState::Posted);
                        s.bps[b].ask = None;
                        let trade_day = s.bps[b].trade_day;
                        s.trades.push(Trade {
                            bp: b as u8,
                            trade_day,
                        });
                    }
                    Answer::SameConflict | Answer::Expired => {
                        BookingModel::set_state(&mut s, b, BpState::Acked);
                        s.bps[b].asks += 1;
                    }
                }
            }
            Action::SettingsWrite => {
                // L5: `gowa_presend_class` is owned by the migration role; Settings cannot add to it.
                if self.is(Variant::SettingsAddsFailClass) {
                    s.presend_timeout = true;
                } else {
                    return None;
                }
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(P1, |_, s: &State| {
                (0..s.bps.len())
                    .all(|b| s.trades.iter().filter(|t| usize::from(t.bp) == b).count() <= 1)
            }),
            Property::always(P2, |_, s: &State| {
                s.trades
                    .iter()
                    .all(|t| s.bps[usize::from(t.bp)].ack_kind.is_some())
            }),
            Property::always(P3, |_, s: &State| {
                s.bps
                    .iter()
                    .all(|bp| bp.ack_kind != Some(AckKind::Clerk) || (bp.seen && bp.acked_by))
            }),
            Property::always(P4, |_, s: &State| !s.ghost.p4),
            Property::always(P5, |_, s: &State| {
                s.bps.iter().all(|bp| bp.auto <= MAX_AUTO)
            }),
            Property::always(P6, |_, s: &State| {
                (0..s.bps.len()).all(|b| {
                    s.obs
                        .iter()
                        .filter(|o| usize::from(o.bp) == b && o.state.live())
                        .count()
                        <= 1
                })
            }),
            Property::always(P7, |_, s: &State| !s.ghost.p7),
            Property::always(P8, |_, s: &State| {
                s.bps.iter().enumerate().all(|(b, bp)| {
                    let has = |k| s.alerts.contains(&(b as u8, k));
                    match bp.state {
                        BpState::SendUnknown => has(AlertKind::SendUnknown),
                        BpState::HeldUnposted => has(AlertKind::Held),
                        _ => true,
                    }
                })
            }),
            Property::always(P9, |_, s: &State| {
                (0..s.bps.len()).all(|b| {
                    s.group_msgs
                        .iter()
                        .filter(|m| usize::from(m.bp) == b && m.auto)
                        .count()
                        <= 1
                })
            }),
            Property::always(P10, |_, s: &State| {
                s.trades
                    .iter()
                    .all(|t| s.bps[usize::from(t.bp)].state != BpState::Dropped)
            }),
            Property::always(P11, |_, s: &State| {
                s.trades
                    .iter()
                    .all(|t| t.trade_day == s.bps[usize::from(t.bp)].trade_day)
            }),
            Property::always(P12, |_, s: &State| !s.ghost.p12),
            Property::always(P13, |_, s: &State| !s.ghost.p13),
            Property::always(P14, |_, s: &State| !s.ghost.p14),
            Property::always(EDGES, |_, s: &State| !s.ghost.edges),
            Property::always(F8, |_, s: &State| !s.ghost.f8),
            Property::sometimes(S_RECONFIRM, |_, s: &State| {
                s.bps.len() == 2 && s.bps[0].state == BpState::Dropped
            }),
            Property::sometimes(S_CLASSIFY_HELD, |_, s: &State| {
                s.bps.iter().enumerate().any(|(b, bp)| {
                    bp.state == BpState::HeldUnposted
                        && bp.auto == 0
                        && s.alerts.contains(&(b as u8, AlertKind::Held))
                        && s.obs.iter().any(|o| {
                            usize::from(o.bp) == b
                                && o.attempt == bp.seq
                                && o.state == ObState::Retired
                        })
                })
            }),
            Property::sometimes(S_CONFLICT_DONE, |_, s: &State| {
                s.bps.iter().any(|bp| {
                    bp.state == BpState::Acked
                        && bp.ask == Some(AskReason::F6)
                        && bp
                            .ack_ob
                            .is_some_and(|n| s.obs[usize::from(n)].state == ObState::Done)
                })
            }),
            Property::sometimes(S_DUP_ACKED, |_, s: &State| {
                s.bps
                    .iter()
                    .any(|bp| bp.state == BpState::Acked && bp.ask == Some(AskReason::Dup))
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

/// BFS over the bounded space. `Correct` and variants caught by a `sometimes` property explore it
/// all; a variant caught by an `always` property stops at its counterexample.
pub fn check(variant: Variant) -> Outcome {
    let mut builder = BookingModel::new(variant).checker();
    if let Some(p) = variant.caught_by().filter(|p| ALWAYS.contains(p)) {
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
    let unreachable =
        if checker.is_done() && variant.caught_by().is_none_or(|p| !ALWAYS.contains(&p)) {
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
