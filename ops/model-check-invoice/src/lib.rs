//! U3.30 model of the invoice bind and adjust transactions (M14+M21; 04-lld/09-delta-v048-table.md
//! §1, §3, §4, -txn.md §1-§3 and §6, -data.md §1-§2).
//!
//! Up to `MAX_INV` ingested invoices of one party (or of no party), each with a booking key, a DO
//! key or neither; first-CURRENT and confirm as two-step transactions (a read at BEGIN, the writes
//! at COMMIT) so that at most `MAX_PENDING` of them interleave; the FR-156 prompt (the 23505 arm of
//! first-CURRENT); one ISSUED DN on the booking chain; the posted ledger amount of every invoice
//! that became CURRENT. The model is the app transactions plus the one DB guard the design leans on
//! as the arbiter (the live-key unique behind the first-CURRENT SAVEPOINT); a broken variant is the
//! app or that guard doing the wrong thing, and the properties judge the committed state.

use std::fmt;

use stateright::{Checker, HasDiscoveries, Model, Path, Property};

/// Ingested invoices (enough for a second supersede on one chain).
pub const MAX_INV: usize = 3;
/// Transactions between BEGIN and COMMIT at once (two concurrent actors).
pub const MAX_PENDING: usize = 2;

/// At most one CURRENT per live key (party+booking, party+DO) and per `chain_root_id`.
pub const ONE_CURRENT: &str = "ONE_CURRENT";
/// Never a CURRENT with neither key or a null party (R3-1).
pub const KEYS: &str = "KEYS";
/// `is_current` equals `status = CURRENT`.
pub const DRIFT: &str = "DRIFT";
/// At most one `invoice_adjust` per (old, new).
pub const ONE_ADJUST: &str = "ONE_ADJUST";
/// A DN `adjusted_in_invoice_id` is never rewritten.
pub const DN_POINTER: &str = "DN_POINTER";
/// Posted ledger, sheet, settlement and DN amounts are never rewritten.
pub const POSTED: &str = "POSTED";
/// No supersede without a confirm whose bind token names the pair (FR-155).
pub const FR155: &str = "FR155";
/// A confirm whose token names another pair does 0 CAS (409 2023).
pub const TOKEN: &str = "TOKEN";
/// `sometimes`: a first-CURRENT loser stays RECEIVED with an FR-156 prompt.
pub const S_LOSER_PROMPT: &str = "S_LOSER_PROMPT";
/// `sometimes`: a chain is superseded twice and its DN stays adjusted in the first new invoice.
pub const S_SECOND_SUPERSEDE: &str = "S_SECOND_SUPERSEDE";

pub const ALWAYS: [&str; 8] = [
    ONE_CURRENT,
    KEYS,
    DRIFT,
    ONE_ADJUST,
    DN_POINTER,
    POSTED,
    FR155,
    TOKEN,
];
pub const SOMETIMES: [&str; 2] = [S_LOSER_PROMPT, S_SECOND_SUPERSEDE];

/// The design and the invoice broken variants of table §4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// First-CURRENT trusts its BEGIN read; no live-key unique behind the SAVEPOINT.
    FirstCurrentRace,
    /// No R3-1 CHECK: a neither-key first-CURRENT commits.
    NeitherKeyCurrent,
    /// Confirm trusts its BEGIN read: no `FOR UPDATE` on both rows, no CAS at COMMIT.
    ConfirmNoLock,
    /// Confirm commits new RECEIVED -> CURRENT first; old CURRENT -> SUPERSEDED in a later txn.
    NewCurrentFirst,
    /// The supersede leaves `is_current` true on the SUPERSEDED row.
    IsCurrentDrift,
    /// A repeated confirm of the same pair inserts the adjust again (no NFR-17 first result).
    DupAdjust,
    /// A second supersede re-points every DN of the booking, not ISSUED DNs by stored ref.
    DnPointerRewrite,
    /// The FR-156 prompt binds at once (supersede CAS) instead of waiting for a confirm.
    AutoBind,
    /// The token check is skipped: a confirm naming another pair than its token still binds.
    TokenMismatchBinds,
    /// The confirm rewrites the old invoice's posted amount to the new net.
    AmountRewrite,
}

impl Variant {
    pub const ALL: [Variant; 11] = [
        Variant::Correct,
        Variant::FirstCurrentRace,
        Variant::NeitherKeyCurrent,
        Variant::ConfirmNoLock,
        Variant::NewCurrentFirst,
        Variant::IsCurrentDrift,
        Variant::DupAdjust,
        Variant::DnPointerRewrite,
        Variant::AutoBind,
        Variant::TokenMismatchBinds,
        Variant::AmountRewrite,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::FirstCurrentRace => "first-current-race",
            Variant::NeitherKeyCurrent => "neither-key-current",
            Variant::ConfirmNoLock => "confirm-no-lock",
            Variant::NewCurrentFirst => "new-current-first",
            Variant::IsCurrentDrift => "is-current-drift",
            Variant::DupAdjust => "dup-adjust",
            Variant::DnPointerRewrite => "dn-pointer-rewrite",
            Variant::AutoBind => "auto-bind",
            Variant::TokenMismatchBinds => "token-mismatch-binds",
            Variant::AmountRewrite => "amount-rewrite",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The properties of which the checker must report at least one as failing (empty for
    /// `Correct`).
    pub fn caught_by(self) -> &'static [&'static str] {
        match self {
            Variant::Correct => &[],
            Variant::FirstCurrentRace => &[ONE_CURRENT],
            Variant::NeitherKeyCurrent => &[KEYS],
            Variant::ConfirmNoLock => &[ONE_CURRENT, ONE_ADJUST],
            Variant::NewCurrentFirst => &[ONE_CURRENT],
            Variant::IsCurrentDrift => &[DRIFT],
            Variant::DupAdjust => &[ONE_ADJUST],
            Variant::DnPointerRewrite => &[DN_POINTER],
            Variant::AutoBind => &[FR155],
            Variant::TokenMismatchBinds => &[TOKEN],
            Variant::AmountRewrite => &[POSTED],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Booking,
    Do,
    Neither,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Received,
    Current,
    Superseded,
}

/// One invoice row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Inv {
    /// `party_id` is set (one party in the model).
    pub party: bool,
    pub key: Key,
    pub status: Status,
    pub is_current: bool,
    pub chain_root: Option<u8>,
    pub supersedes: Option<u8>,
}

impl Inv {
    /// The live key the partial uniques index, if any.
    fn live_key(&self) -> Option<Key> {
        (self.party && self.key != Key::Neither).then_some(self.key)
    }
}

/// The invoice's net amount (each invoice differs, so a rewrite is visible).
pub fn net(inv: u8) -> u8 {
    10 + inv
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DnStatus {
    Issued,
    Adjusted,
}

/// The one ISSUED DN on the booking-key chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dn {
    pub status: DnStatus,
    pub adjusted_in: Option<u8>,
}

/// A transaction between BEGIN and COMMIT, with what it read at BEGIN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pending {
    /// First-CURRENT of `inv`; `free`: no CURRENT on its live key at BEGIN.
    FirstCurrent { inv: u8, free: bool },
    /// Confirm of (old, new) with the token of prompt `token`; `ok`: at BEGIN old was CURRENT, new
    /// RECEIVED and the pair had no adjust.
    Confirm {
        old: u8,
        new: u8,
        token: u8,
        ok: bool,
    },
    /// New-CURRENT-first variant only: the later txn that supersedes `old`.
    FinishSupersede { old: u8 },
}

/// A committed supersede: the pair and the pair the confirm's token named (`None`: no confirm).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bind {
    pub old: u8,
    pub new: u8,
    pub token_pair: Option<(u8, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub invs: Vec<Inv>,
    /// `invoice_bind_prompt` rows (old, new); the token is the index.
    pub prompts: Vec<(u8, u8)>,
    pub adjusts: Vec<(u8, u8)>,
    pub dn: Dn,
    /// Set when a committed txn changed an already set DN `adjusted_in_invoice_id`.
    pub dn_rewritten: bool,
    /// Posted ledger rows (invoice, amount), written when the invoice became CURRENT.
    pub ledger: Vec<(u8, u8)>,
    pub binds: Vec<Bind>,
    /// Set when a confirm whose token named another pair did a CAS.
    pub mismatch_cas: bool,
    pub pending: Vec<Pending>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Ingest RECEIVED (txn §1): no CAS.
    Ingest { party: bool, key: Key },
    /// First-CURRENT BEGIN: the invoice row is locked and read.
    FirstCurrentBegin(u8),
    /// Confirm BEGIN (UI or WA) of (old, new) with the token of prompt `token`.
    ConfirmBegin { old: u8, new: u8, token: u8 },
    /// COMMIT of pending txn `n`.
    Commit(u8),
}

pub struct InvoiceModel {
    pub variant: Variant,
}

impl InvoiceModel {
    pub fn new(variant: Variant) -> Self {
        InvoiceModel { variant }
    }

    fn is(&self, v: Variant) -> bool {
        self.variant == v
    }

    fn first_current(&self, s: &mut State, i: u8, free: bool) {
        let inv = s.invs[usize::from(i)];
        if inv.status != Status::Received {
            return;
        }
        // R3-1 CHECK: neither key or null party never commits CURRENT (2020).
        if inv.live_key().is_none() && !self.is(Variant::NeitherKeyCurrent) {
            return;
        }
        let holder = inv.live_key().and_then(|k| {
            s.invs
                .iter()
                .position(|o| o.status == Status::Current && o.live_key() == Some(k))
        });
        // The live-key unique (23505) is the arbiter; the race variant trusts the BEGIN read.
        let clash = if self.is(Variant::FirstCurrentRace) {
            !free
        } else {
            holder.is_some()
        };
        if clash {
            let Some(old) = holder.map(|o| o as u8) else {
                return;
            };
            if self.is(Variant::AutoBind) {
                self.supersede(s, old, i, None);
            } else if !s.prompts.contains(&(old, i)) {
                // ROLLBACK TO SAVEPOINT: stays RECEIVED, FR-156 prompt, 409 2019.
                s.prompts.push((old, i));
            }
            return;
        }
        let row = &mut s.invs[usize::from(i)];
        row.status = Status::Current;
        row.is_current = true;
        row.chain_root = Some(i);
        s.ledger.push((i, net(i)));
    }

    fn supersede(&self, s: &mut State, old: u8, new: u8, token_pair: Option<(u8, u8)>) {
        let root = s.invs[usize::from(old)].chain_root;
        if !self.is(Variant::NewCurrentFirst) {
            self.supersede_old(s, old);
        }
        let n = &mut s.invs[usize::from(new)];
        n.status = Status::Current;
        n.is_current = true;
        n.chain_root = root;
        n.supersedes = Some(old);
        s.ledger.push((new, net(new)));
        if self.is(Variant::NewCurrentFirst) {
            s.pending.push(Pending::FinishSupersede { old });
        }
        s.adjusts.push((old, new));
        s.binds.push(Bind {
            old,
            new,
            token_pair,
        });
        if self.is(Variant::AmountRewrite)
            && let Some(e) = s.ledger.iter_mut().find(|(inv, _)| *inv == old)
        {
            e.1 = net(new);
        }
        // DNs by stored ref: only an ISSUED DN of the booking chain is adjusted, once.
        if s.invs[usize::from(new)].key == Key::Booking {
            match s.dn.status {
                DnStatus::Issued => {
                    s.dn = Dn {
                        status: DnStatus::Adjusted,
                        adjusted_in: Some(new),
                    };
                }
                DnStatus::Adjusted if self.is(Variant::DnPointerRewrite) => {
                    s.dn.adjusted_in = Some(new);
                    s.dn_rewritten = true;
                }
                DnStatus::Adjusted => {}
            }
        }
    }

    fn supersede_old(&self, s: &mut State, old: u8) {
        let o = &mut s.invs[usize::from(old)];
        o.status = Status::Superseded;
        o.is_current = self.is(Variant::IsCurrentDrift);
    }

    fn confirm(&self, s: &mut State, old: u8, new: u8, token: u8, ok: bool) {
        let token_pair = s.prompts[usize::from(token)];
        // Token checked after both invoice locks, before any CAS: a mismatch is 409 2023, 0 CAS.
        if token_pair != (old, new) && !self.is(Variant::TokenMismatchBinds) {
            return;
        }
        if s.adjusts.contains(&(old, new)) && !self.is(Variant::ConfirmNoLock) {
            // NFR-17: the first result, no second adjust.
            if self.is(Variant::DupAdjust) {
                s.adjusts.push((old, new));
            }
            return;
        }
        let cas = if self.is(Variant::ConfirmNoLock) {
            ok
        } else {
            s.invs[usize::from(old)].status == Status::Current
                && s.invs[usize::from(new)].status == Status::Received
        };
        if !cas {
            return;
        }
        if token_pair != (old, new) {
            s.mismatch_cas = true;
        }
        self.supersede(s, old, new, Some(token_pair));
    }
}

impl Model for InvoiceModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            invs: Vec::new(),
            prompts: Vec::new(),
            adjusts: Vec::new(),
            dn: Dn {
                status: DnStatus::Issued,
                adjusted_in: None,
            },
            dn_rewritten: false,
            ledger: Vec::new(),
            binds: Vec::new(),
            mismatch_cas: false,
            pending: Vec::new(),
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        if s.invs.len() < MAX_INV {
            for (party, key) in [
                (true, Key::Booking),
                (true, Key::Do),
                (true, Key::Neither),
                (false, Key::Booking),
            ] {
                actions.push(Action::Ingest { party, key });
            }
        }
        if s.pending.len() < MAX_PENDING {
            for (i, inv) in s.invs.iter().enumerate() {
                let i = i as u8;
                let busy = s
                    .pending
                    .iter()
                    .any(|p| matches!(p, Pending::FirstCurrent { inv, .. } if *inv == i));
                if inv.status == Status::Received && !busy {
                    actions.push(Action::FirstCurrentBegin(i));
                }
            }
            for (t, &(po, pn)) in s.prompts.iter().enumerate() {
                let t = t as u8;
                // The pair the token names, and any other pair on the same live key.
                for (o, oi) in s.invs.iter().enumerate() {
                    for (n, ni) in s.invs.iter().enumerate() {
                        let (o, n) = (o as u8, n as u8);
                        let named = (o, n) == (po, pn);
                        let other = o != n
                            && oi.status == Status::Current
                            && ni.status == Status::Received
                            && oi.live_key().is_some()
                            && oi.live_key() == ni.live_key();
                        if named || other {
                            actions.push(Action::ConfirmBegin {
                                old: o,
                                new: n,
                                token: t,
                            });
                        }
                    }
                }
            }
        }
        for n in 0..s.pending.len() {
            actions.push(Action::Commit(n as u8));
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::Ingest { party, key } => s.invs.push(Inv {
                party,
                key,
                status: Status::Received,
                is_current: false,
                chain_root: None,
                supersedes: None,
            }),
            Action::FirstCurrentBegin(i) => {
                let inv = s.invs[usize::from(i)];
                let free = !s.invs.iter().any(|o| {
                    o.status == Status::Current
                        && o.live_key().is_some()
                        && o.live_key() == inv.live_key()
                });
                s.pending.push(Pending::FirstCurrent { inv: i, free });
            }
            Action::ConfirmBegin { old, new, token } => {
                let ok = s.invs[usize::from(old)].status == Status::Current
                    && s.invs[usize::from(new)].status == Status::Received
                    && !s.adjusts.contains(&(old, new));
                s.pending.push(Pending::Confirm {
                    old,
                    new,
                    token,
                    ok,
                });
            }
            Action::Commit(n) => match s.pending.remove(usize::from(n)) {
                Pending::FirstCurrent { inv, free } => self.first_current(&mut s, inv, free),
                Pending::Confirm {
                    old,
                    new,
                    token,
                    ok,
                } => self.confirm(&mut s, old, new, token, ok),
                Pending::FinishSupersede { old } => self.supersede_old(&mut s, old),
            },
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(ONE_CURRENT, |_, s: &State| {
                let current = || s.invs.iter().filter(|i| i.status == Status::Current);
                [Key::Booking, Key::Do]
                    .into_iter()
                    .all(|k| current().filter(|i| i.live_key() == Some(k)).count() <= 1)
                    && (0..s.invs.len() as u8)
                        .all(|r| current().filter(|i| i.chain_root == Some(r)).count() <= 1)
            }),
            Property::always(KEYS, |_, s: &State| {
                s.invs
                    .iter()
                    .all(|i| !i.is_current || i.live_key().is_some())
            }),
            Property::always(DRIFT, |_, s: &State| {
                s.invs
                    .iter()
                    .all(|i| i.is_current == (i.status == Status::Current))
            }),
            Property::always(ONE_ADJUST, |_, s: &State| {
                s.adjusts
                    .iter()
                    .all(|p| s.adjusts.iter().filter(|q| *q == p).count() == 1)
            }),
            Property::always(DN_POINTER, |_, s: &State| !s.dn_rewritten),
            Property::always(POSTED, |_, s: &State| {
                s.ledger.iter().all(|&(inv, amount)| amount == net(inv))
            }),
            Property::always(FR155, |_, s: &State| {
                s.binds.iter().all(|b| b.token_pair == Some((b.old, b.new)))
            }),
            Property::always(TOKEN, |_, s: &State| !s.mismatch_cas),
            Property::sometimes(S_LOSER_PROMPT, |_, s: &State| {
                s.prompts
                    .iter()
                    .any(|&(_, n)| s.invs[usize::from(n)].status == Status::Received)
            }),
            Property::sometimes(S_SECOND_SUPERSEDE, |_, s: &State| {
                s.binds.len() == 2
                    && s.dn.status == DnStatus::Adjusted
                    && s.dn.adjusted_in == Some(s.binds[0].new)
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
/// counterexample for one of the properties it names.
pub fn check(variant: Variant) -> Outcome {
    let mut builder = InvoiceModel::new(variant).checker();
    if variant.caught_by().is_empty() {
        builder = builder.finish_when(HasDiscoveries::AllFailures);
    } else {
        builder = builder.finish_when(HasDiscoveries::AnyOf(
            variant.caught_by().iter().copied().collect(),
        ));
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
    let unreachable = if checker.is_done() && variant.caught_by().is_empty() {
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
