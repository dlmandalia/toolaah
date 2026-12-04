//! Replication model, parameterised by `sync_mode` (NFR-8).
//!
//! Sources: 04-lld/02-w2-ops.md §4, 04-lld/02-w2-standby.md §2 and §6 (outage
//! state x event table), 03-hld-deploy.md §3 (fence+promote, unclean restart).
//!
//! WAL is modelled as the ordered list of txn ids each node has flushed; the LSN
//! of a record is its position. A standby only appends records while its WAL is a
//! prefix of the primary's, so a primary that lost its WAL tail and a standby that
//! kept it diverge instead of silently agreeing.

use stateright::{Model, Property};

use crate::check::{Described, Expectations};

/// `contracts/errors.toml` 3001: BEGIN refused outside streaming / recovered.
pub const QUORUM_LOST: u16 = 3001;
/// `contracts/errors.toml` 3006: in-flight COMMIT or client deadline outside streaming.
pub const HELD: u16 = 3006;

/// `db.sync_mode`. Shipped value is `Vps`; `Any1` / `Any2` are reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyncMode {
    Async,
    Vps,
    Any1,
    Any2,
}

impl SyncMode {
    pub const ALL: [SyncMode; 4] = [
        SyncMode::Vps,
        SyncMode::Any1,
        SyncMode::Any2,
        SyncMode::Async,
    ];

    /// (standbys, required standby flushes per ack). The only place the model
    /// holds topology numbers (M1, "topology is data").
    pub const fn topology(self) -> (u8, u8) {
        match self {
            SyncMode::Async => (1, 0),
            SyncMode::Vps => (1, 1),
            SyncMode::Any1 => (2, 1),
            SyncMode::Any2 => (2, 2),
        }
    }

    pub fn parse(s: &str) -> Option<SyncMode> {
        SyncMode::ALL.into_iter().find(|m| m.name() == s)
    }

    pub const fn name(self) -> &'static str {
        match self {
            SyncMode::Async => "async",
            SyncMode::Vps => "vps",
            SyncMode::Any1 => "any1",
            SyncMode::Any2 => "any2",
        }
    }
}

/// Primary-side outage state (02-w2-standby.md §6), plus the startup gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outage {
    /// Startup: replication not yet confirmed, no writes.
    Unknown,
    Streaming,
    Flap,
    Down,
    CatchingUp,
    Recovered,
}

impl Outage {
    /// BEGIN and `/readyz` 200 only here.
    pub const fn open(self) -> bool {
        matches!(self, Outage::Streaming | Outage::Recovered)
    }
}

/// One standby's link as seen by the primary. `Streaming` = connected and flush
/// lag within the 50 ms bound; `CatchingUp` = connected, lag over the bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Streaming,
    Flap,
    Down,
    CatchingUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Primary {
    Up,
    /// After an unclean restart: read-only until the restart check passes.
    Fenced,
    /// Site lost (or demoted by the restart check); fenced for good.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TxnPhase {
    Idle,
    /// BEGIN got 3001 QUORUM_LOST; the client may retry.
    Refused,
    Committing,
    /// COMMIT returned with the required flushes: DONE + outbox ack.
    Acked,
    /// 3006 HELD returned to the client.
    Held,
    /// The detached COMMIT returned after HELD.
    LateReturned,
}

impl TxnPhase {
    /// The error code the client sees in this phase.
    pub const fn error_code(self) -> Option<u16> {
        match self {
            TxnPhase::Refused => Some(QUORUM_LOST),
            TxnPhase::Held | TxnPhase::LateReturned => Some(HELD),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Txn {
    pub phase: TxnPhase,
    /// Outage state at BEGIN, for the gate property.
    pub began_in: Option<Outage>,
    pub done: bool,
    pub outbox_acked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Standby {
    pub link: Link,
    /// Flushed WAL; `flush_lsn` = `wal.len()`.
    pub wal: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub primary: Primary,
    /// Primary WAL; WAL end LSN = `wal.len()`.
    pub wal: Vec<u8>,
    pub standbys: Vec<Standby>,
    pub outage: Outage,
    pub txns: Vec<Txn>,
    pub crashes: u8,
    /// Promoted standby and whether the unclean-restart check chose it.
    pub promoted: Option<(u8, bool)>,
    /// Last `/readyz` probe: outage state and HTTP code.
    pub readyz: Option<(Outage, u16)>,
    /// Effective mode fell to async (broken variant only).
    pub degraded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// UNKNOWN -> streaming once the required standbys stream.
    ConfirmStreaming,
    /// BEGIN + local COMMIT write, or 3001 QUORUM_LOST when the gate is shut.
    Begin(u8),
    /// Standby receives and flushes the next primary WAL record.
    Ship(u8),
    /// COMMIT returns: DONE + outbox ack.
    Ack(u8),
    /// In-flight COMMIT outside streaming: 3006 HELD.
    InFlightHeld(u8),
    /// Client deadline: 3006 HELD.
    ClientDeadline(u8),
    /// The detached COMMIT returns after HELD.
    LateCommitReturn(u8),
    StandbyDown(u8),
    LinkFlap(u8),
    Reconnect(u8),
    CaughtUp(u8),
    ProbeReadyz,
    /// Crash / power loss; `lose_tail` = the disk lied and the last WAL record is gone.
    PrimaryCrash {
        lose_tail: bool,
    },
    /// `ops/restart-check`: resume if WAL end >= max reachable standby flush_lsn,
    /// else promote that standby.
    RestartCheck,
    LosePrimarySite,
    /// Fence the old primary and `pg_ctl promote` this standby.
    FencePromote(u8),
}

/// The one broken variant: when the quorum is lost, degrade to async (ADR-006).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplBroken {
    DegradeToAsync,
}

#[derive(Clone, Debug)]
pub struct ReplicationModel {
    pub mode: SyncMode,
    pub max_txns: u8,
    pub max_crashes: u8,
    pub broken: Option<ReplBroken>,
}

pub const RPO_ZERO: &str = "rpo_zero: no acked txn missing from the node taking writes";
pub const NEVER_DEGRADE: &str = "never_degrade: every ack has the required standby flushes";
pub const LATE_COMMIT: &str =
    "late_commit: a COMMIT after 3006 HELD never marks DONE or acks the outbox";
pub const GATES: &str = "gates: BEGIN and /readyz 200 only in streaming or recovered";
pub const ACKED_TXN_LOST: &str = "acked_txn_lost: promoted node misses an acked txn (RPO > 0)";
pub const QUORUM_LOST_REACHABLE: &str = "witness: BEGIN refused with 3001 QUORUM_LOST";
pub const HELD_REACHABLE: &str = "witness: in-flight COMMIT held with 3006 HELD";
pub const LATE_RETURN_REACHABLE: &str = "witness: late COMMIT return after HELD";
pub const RECOVERED_WRITE: &str = "witness: write accepted after outage recovery";
pub const ACKED_THEN_PROMOTED: &str = "witness: fence+promote after an acked txn";
pub const UNCLEAN_RESUMED: &str = "witness: unclean restart resumes writes";
pub const UNCLEAN_PROMOTED: &str = "witness: unclean restart promotes the standby";

impl ReplicationModel {
    pub fn new(mode: SyncMode) -> Self {
        ReplicationModel {
            mode,
            max_txns: 3,
            max_crashes: 1,
            broken: None,
        }
    }

    pub fn broken(mut self) -> Self {
        self.broken = Some(ReplBroken::DegradeToAsync);
        self
    }

    pub fn with_max_txns(mut self, n: u8) -> Self {
        self.max_txns = n;
        self
    }

    pub fn topology(&self) -> (u8, u8) {
        self.mode.topology()
    }

    fn required(&self) -> u8 {
        self.mode.topology().1
    }

    /// Reachable standbys the restart check and promote wait for: enough to
    /// intersect every ack quorum (n - k + 1), at most all of them.
    fn reachable_needed(&self) -> usize {
        let (n, k) = self.mode.topology();
        usize::from(n.min(n - k + 1))
    }

    /// Required flushes and gate for the current state. Correct model: the mode's
    /// own value and the streaming/recovered gate, always.
    fn effective(&self, s: &State) -> (u8, bool) {
        match self.broken {
            Some(ReplBroken::DegradeToAsync) if s.outage != Outage::Unknown && !s.outage.open() => {
                (0, true)
            }
            _ => (self.required(), s.outage.open()),
        }
    }

    fn flushed_on(s: &State, id: u8) -> u8 {
        s.standbys.iter().filter(|sb| sb.wal.contains(&id)).count() as u8
    }

    fn reachable(s: &State) -> impl Iterator<Item = (usize, &Standby)> {
        s.standbys
            .iter()
            .enumerate()
            .filter(|(_, sb)| sb.link != Link::Down)
    }

    /// Outage transitions of 02-w2-standby.md §6, from the standby links.
    fn recompute(&self, s: &mut State) {
        if s.outage == Outage::Unknown {
            return;
        }
        let count = |l: Link| s.standbys.iter().filter(|sb| sb.link == l).count() as u8;
        let healthy = count(Link::Streaming);
        let catching = count(Link::CatchingUp);
        let flapping = count(Link::Flap);
        let k = self.required();
        s.outage = if healthy >= k {
            if s.outage == Outage::Streaming {
                Outage::Streaming
            } else {
                Outage::Recovered
            }
        } else if healthy + catching >= k {
            Outage::CatchingUp
        } else if healthy + catching + flapping >= k {
            Outage::Flap
        } else {
            Outage::Down
        };
    }

    fn hold_in_flight(s: &mut State) {
        for t in &mut s.txns {
            if t.phase == TxnPhase::Committing {
                t.phase = TxnPhase::Held;
            }
        }
    }
}

impl Described for ReplicationModel {
    fn label(&self) -> String {
        let (n, k) = self.mode.topology();
        let broken = match self.broken {
            Some(ReplBroken::DegradeToAsync) => " BROKEN(degrade-to-async)",
            None => "",
        };
        format!(
            "replication sync_mode={} (standbys={n}, required={k}) txns={} crashes={}{broken}",
            self.mode.name(),
            self.max_txns,
            self.max_crashes
        )
    }
}

impl Expectations for ReplicationModel {
    fn expected_witnesses(&self) -> Vec<&'static str> {
        if self.broken.is_some() {
            return Vec::new();
        }
        let mut w = vec![
            HELD_REACHABLE,
            LATE_RETURN_REACHABLE,
            ACKED_THEN_PROMOTED,
            UNCLEAN_RESUMED,
            UNCLEAN_PROMOTED,
        ];
        if self.mode == SyncMode::Async {
            w.push(ACKED_TXN_LOST);
        } else {
            w.push(QUORUM_LOST_REACHABLE);
            w.push(RECOVERED_WRITE);
        }
        w
    }

    fn stop_on(&self) -> Vec<&'static str> {
        match self.broken {
            Some(_) => vec![RPO_ZERO, NEVER_DEGRADE],
            None => Vec::new(),
        }
    }
}

impl Model for ReplicationModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let (n, _) = self.mode.topology();
        vec![State {
            primary: Primary::Up,
            wal: Vec::new(),
            standbys: (0..n)
                .map(|_| Standby {
                    link: Link::CatchingUp,
                    wal: Vec::new(),
                })
                .collect(),
            outage: Outage::Unknown,
            txns: (0..self.max_txns)
                .map(|_| Txn {
                    phase: TxnPhase::Idle,
                    began_in: None,
                    done: false,
                    outbox_acked: false,
                })
                .collect(),
            crashes: 0,
            promoted: None,
            readyz: None,
            degraded: false,
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        if s.promoted.is_some() {
            return;
        }
        let up = s.primary == Primary::Up;
        let k = self.required();
        if s.outage == Outage::Unknown
            && s.standbys
                .iter()
                .filter(|sb| sb.link == Link::Streaming)
                .count() as u8
                >= k
        {
            actions.push(Action::ConfirmStreaming);
        }
        for (i, t) in s.txns.iter().enumerate() {
            let i = i as u8;
            match t.phase {
                TxnPhase::Idle | TxnPhase::Refused if up => actions.push(Action::Begin(i)),
                TxnPhase::Committing => {
                    let (need, _) = self.effective(s);
                    if up && (self.effective(s).1) && Self::flushed_on(s, i) >= need {
                        actions.push(Action::Ack(i));
                    }
                    if !s.outage.open() {
                        actions.push(Action::InFlightHeld(i));
                    }
                    actions.push(Action::ClientDeadline(i));
                }
                TxnPhase::Held if up && s.wal.contains(&i) && Self::flushed_on(s, i) >= k => {
                    actions.push(Action::LateCommitReturn(i));
                }
                _ => {}
            }
        }
        if s.primary != Primary::Lost {
            for (j, sb) in s.standbys.iter().enumerate() {
                let j = j as u8;
                let connected = matches!(sb.link, Link::Streaming | Link::CatchingUp);
                if connected && sb.wal.len() < s.wal.len() && s.wal.starts_with(&sb.wal) {
                    actions.push(Action::Ship(j));
                }
                if sb.link != Link::Down {
                    actions.push(Action::StandbyDown(j));
                }
                if connected {
                    actions.push(Action::LinkFlap(j));
                }
                if matches!(sb.link, Link::Flap | Link::Down) {
                    actions.push(Action::Reconnect(j));
                }
                if sb.link == Link::CatchingUp && sb.wal == s.wal {
                    actions.push(Action::CaughtUp(j));
                }
            }
            actions.push(Action::ProbeReadyz);
        }
        if up && s.crashes < self.max_crashes {
            actions.push(Action::PrimaryCrash { lose_tail: false });
            if !s.wal.is_empty() {
                actions.push(Action::PrimaryCrash { lose_tail: true });
            }
        }
        let enough_reachable = Self::reachable(s).count() >= self.reachable_needed();
        if s.primary == Primary::Fenced && enough_reachable {
            actions.push(Action::RestartCheck);
        }
        if s.primary != Primary::Lost {
            actions.push(Action::LosePrimarySite);
        }
        if s.primary == Primary::Lost && enough_reachable {
            let max = Self::reachable(s)
                .map(|(_, sb)| sb.wal.len())
                .max()
                .unwrap_or(0);
            for (j, sb) in Self::reachable(s) {
                if sb.wal.len() == max {
                    actions.push(Action::FencePromote(j as u8));
                }
            }
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::ConfirmStreaming => s.outage = Outage::Streaming,
            Action::Begin(i) => {
                let (_, gate) = self.effective(&s);
                let t = &mut s.txns[usize::from(i)];
                if gate {
                    t.phase = TxnPhase::Committing;
                    t.began_in = Some(s.outage);
                    s.wal.push(i);
                    if !s.outage.open() {
                        s.degraded = true;
                    }
                } else {
                    // 3001 QUORUM_LOST (HTTP 503); nothing written.
                    t.phase = TxnPhase::Refused;
                }
            }
            Action::Ship(j) => {
                let sb = &mut s.standbys[usize::from(j)];
                sb.wal.push(s.wal[sb.wal.len()]);
            }
            Action::Ack(i) => {
                if Self::flushed_on(&s, i) < self.required() {
                    s.degraded = true;
                }
                let t = &mut s.txns[usize::from(i)];
                t.phase = TxnPhase::Acked;
                t.done = true;
                t.outbox_acked = true;
            }
            Action::InFlightHeld(i) | Action::ClientDeadline(i) => {
                s.txns[usize::from(i)].phase = TxnPhase::Held;
            }
            Action::LateCommitReturn(i) => {
                // The late return is logged only: no DONE, no outbox ack.
                s.txns[usize::from(i)].phase = TxnPhase::LateReturned;
            }
            Action::StandbyDown(j) => s.standbys[usize::from(j)].link = Link::Down,
            Action::LinkFlap(j) => s.standbys[usize::from(j)].link = Link::Flap,
            Action::Reconnect(j) => s.standbys[usize::from(j)].link = Link::CatchingUp,
            Action::CaughtUp(j) => s.standbys[usize::from(j)].link = Link::Streaming,
            Action::ProbeReadyz => {
                let code = if s.primary == Primary::Up && s.outage.open() {
                    200
                } else {
                    503
                };
                s.readyz = Some((s.outage, code));
            }
            Action::PrimaryCrash { lose_tail } => {
                s.primary = Primary::Fenced;
                s.crashes += 1;
                if lose_tail {
                    s.wal.pop();
                }
                Self::hold_in_flight(&mut s);
            }
            Action::RestartCheck => {
                let best = Self::reachable(&s)
                    .max_by_key(|(j, sb)| (sb.wal.len(), std::cmp::Reverse(*j)))
                    .map(|(j, sb)| (j, sb.wal.len()));
                match best {
                    Some((j, max)) if s.wal.len() < max => {
                        s.primary = Primary::Lost;
                        s.promoted = Some((j as u8, true));
                    }
                    _ => s.primary = Primary::Up,
                }
            }
            Action::LosePrimarySite => {
                s.primary = Primary::Lost;
                Self::hold_in_flight(&mut s);
            }
            Action::FencePromote(j) => s.promoted = Some((j, false)),
        }
        self.recompute(&mut s);
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        let mut p = Vec::new();
        if self.mode != SyncMode::Async {
            // (a) RPO=0.
            p.push(Property::always(RPO_ZERO, |_, s: &State| {
                let writer: Option<&Vec<u8>> = match (s.promoted, s.primary) {
                    (Some((j, _)), _) => Some(&s.standbys[usize::from(j)].wal),
                    (None, Primary::Up) => Some(&s.wal),
                    _ => None,
                };
                writer.is_none_or(|wal| {
                    s.txns
                        .iter()
                        .enumerate()
                        .all(|(i, t)| !t.done || wal.contains(&(i as u8)))
                })
            }));
            // (b) Never degrade.
            p.push(Property::always(NEVER_DEGRADE, |m: &Self, s: &State| {
                !s.degraded
                    && s.txns
                        .iter()
                        .enumerate()
                        .all(|(i, t)| !t.done || Self::flushed_on(s, i as u8) >= m.required())
            }));
        }
        // (c) Late COMMIT.
        p.push(Property::always(LATE_COMMIT, |_, s: &State| {
            s.txns.iter().all(|t| {
                !matches!(t.phase, TxnPhase::Held | TxnPhase::LateReturned)
                    || (!t.done && !t.outbox_acked)
            })
        }));
        // (d) Gates.
        p.push(Property::always(GATES, |_, s: &State| {
            s.txns.iter().all(|t| t.began_in.is_none_or(Outage::open))
                && s.readyz.is_none_or(|(o, code)| code != 200 || o.open())
        }));
        // (e) Async loses data: a witness under async, never reachable otherwise.
        p.push(Property::sometimes(ACKED_TXN_LOST, |_, s: &State| {
            s.promoted.is_some_and(|(j, _)| {
                let wal = &s.standbys[usize::from(j)].wal;
                s.txns
                    .iter()
                    .enumerate()
                    .any(|(i, t)| t.done && !wal.contains(&(i as u8)))
            })
        }));
        p.push(Property::sometimes(
            QUORUM_LOST_REACHABLE,
            |_, s: &State| s.txns.iter().any(|t| t.phase == TxnPhase::Refused),
        ));
        p.push(Property::sometimes(HELD_REACHABLE, |_, s: &State| {
            s.txns
                .iter()
                .any(|t| t.phase == TxnPhase::Held && t.phase.error_code() == Some(HELD))
        }));
        p.push(Property::sometimes(
            LATE_RETURN_REACHABLE,
            |_, s: &State| s.txns.iter().any(|t| t.phase == TxnPhase::LateReturned),
        ));
        p.push(Property::sometimes(RECOVERED_WRITE, |_, s: &State| {
            s.txns
                .iter()
                .any(|t| t.done && t.began_in == Some(Outage::Recovered))
        }));
        p.push(Property::sometimes(ACKED_THEN_PROMOTED, |_, s: &State| {
            s.promoted.is_some_and(|(_, unclean)| !unclean) && s.txns.iter().any(|t| t.done)
        }));
        p.push(Property::sometimes(UNCLEAN_RESUMED, |_, s: &State| {
            s.crashes > 0 && s.primary == Primary::Up
        }));
        p.push(Property::sometimes(UNCLEAN_PROMOTED, |_, s: &State| {
            s.promoted.is_some_and(|(_, unclean)| unclean)
        }));
        p
    }
}
