//! G11 / G11-R: `-Rn` edits of one ISSUED note vN (txn §2 edit, notes §5). Each editor reads vN
//! unlocked (its If-Match is the version it read), then `note FOR UPDATE` + If-Match (2001) + the
//! `status='ISSUED'` recheck under the lock (2001), then UPDATE vN -> SUPERSEDED (+version) FIRST,
//! then INSERT the new ISSUED `-Rn` against the non-deferrable partial `UNIQUE (settlement_id)
//! WHERE status='ISSUED'` (23505), then its `note_number`, then COMMIT. One settlement.

use stateright::{Model, Property};

pub const P_ONE_ISSUED: &str = "never two ISSUED revisions for one settlement";
pub const P_ONE_WINNER: &str = "exactly one edit commits, every other ends 2001";
pub const P_NO_23505: &str = "no edit hits 23505";

/// Most editors a configuration runs.
pub const MAX_EDITORS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    Correct,
    /// No `status='ISSUED'` recheck under the lock and no partial unique index.
    NoRecheckNoUnique,
    /// INSERT the new ISSUED `-Rn` before the UPDATE of vN to SUPERSEDED.
    InsertFirst,
}

impl Variant {
    pub const BROKEN: [Variant; 2] = [Variant::NoRecheckNoUnique, Variant::InsertFirst];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Correct => "correct",
            Variant::NoRecheckNoUnique => "no-recheck-no-unique",
            Variant::InsertFirst => "insert-first",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::BROKEN.into_iter().find(|v| v.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Unlocked read of vN; the version read is the If-Match.
    Read,
    /// `note FOR UPDATE` on vN.
    Lock,
    /// If-Match and (unless broken) the `status='ISSUED'` recheck, under the lock.
    Check,
    /// UPDATE vN -> SUPERSEDED, version + 1.
    Supersede,
    /// INSERT the ISSUED `-Rn` (partial unique checked here, not deferred).
    Insert,
    /// INSERT its `note_number` (same n, rev = max + 1).
    Number,
    Commit,
}

const CORRECT: &[Step] = &[
    Step::Read,
    Step::Lock,
    Step::Check,
    Step::Supersede,
    Step::Insert,
    Step::Number,
    Step::Commit,
];
const INSERT_FIRST: &[Step] = &[
    Step::Read,
    Step::Lock,
    Step::Check,
    Step::Insert,
    Step::Supersede,
    Step::Number,
    Step::Commit,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Committed,
    /// 2001 VERSION_STALE (If-Match or the ISSUED recheck).
    VersionStale,
    /// SQLSTATE 23505 on the partial unique: rollback.
    Unique23505,
    /// The slot has no editor in this configuration.
    NotRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Issued,
    Superseded,
}

/// vN's (status, version).
pub type VnRow = (Status, u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pending {
    /// vN as this editor's txn has written it.
    vn: Option<VnRow>,
    /// An ISSUED `-Rn` inserted.
    rev: bool,
    number: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub pc: [u8; MAX_EDITORS],
    pub end: [Option<End>; MAX_EDITORS],
    /// Committed vN.
    pub vn: VnRow,
    /// Committed ISSUED revisions `-Rn`.
    pub issued_revs: u8,
    /// Committed `note_number` revisions above rev 0.
    pub numbers: u8,
    /// Holder of the vN row lock.
    pub lock: Option<u8>,
    pub expected: [Option<u8>; MAX_EDITORS],
    pub pending: [Pending; MAX_EDITORS],
}

impl State {
    fn issued(&self) -> u8 {
        u8::from(self.vn.0 == Status::Issued) + self.issued_revs
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Action {
    pub editor: u8,
    pub step: Step,
}

pub struct EditModel {
    pub variant: Variant,
    /// 1 (G11-R) or 2 (G11).
    pub editors: usize,
}

impl EditModel {
    fn program(&self) -> &'static [Step] {
        match self.variant {
            Variant::InsertFirst => INSERT_FIRST,
            _ => CORRECT,
        }
    }

    fn next(&self, s: &State, e: usize) -> Option<Step> {
        if s.end[e].is_some() {
            return None;
        }
        self.program().get(usize::from(s.pc[e])).copied()
    }

    fn all_ended(&self, s: &State) -> bool {
        s.end.iter().take(self.editors).all(Option::is_some)
    }

    fn one_winner(&self, s: &State) -> bool {
        let ends = &s.end[..self.editors];
        let won = ends.iter().filter(|e| **e == Some(End::Committed)).count();
        let stale = ends
            .iter()
            .filter(|e| **e == Some(End::VersionStale))
            .count();
        won == 1 && won + stale == self.editors
    }
}

fn finish(s: &mut State, e: usize, end: End) {
    if s.lock == Some(e as u8) {
        s.lock = None;
    }
    s.pending[e] = Pending::default();
    s.end[e] = Some(end);
}

impl Model for EditModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        let mut end = [None; MAX_EDITORS];
        for slot in end.iter_mut().skip(self.editors) {
            *slot = Some(End::NotRun);
        }
        vec![State {
            pc: [0; MAX_EDITORS],
            end,
            vn: (Status::Issued, 1),
            issued_revs: 0,
            numbers: 0,
            lock: None,
            expected: [None; MAX_EDITORS],
            pending: [Pending::default(); MAX_EDITORS],
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        for e in 0..self.editors {
            if let Some(step) = self.next(s, e) {
                let editor = e as u8;
                if step != Step::Lock || s.lock.is_none_or(|h| h == editor) {
                    actions.push(Action { editor, step });
                }
            }
        }
    }

    fn next_state(&self, last: &State, a: Action) -> Option<State> {
        let mut s = last.clone();
        let e = usize::from(a.editor);
        s.pc[e] += 1;
        // This txn's view of vN: its own pending write, else the committed row.
        let vn = s.pending[e].vn.unwrap_or(s.vn);
        match a.step {
            Step::Read => s.expected[e] = Some(s.vn.1),
            Step::Lock => s.lock = Some(a.editor),
            Step::Check => {
                let if_match = s.expected[e] == Some(vn.1);
                let recheck = self.variant == Variant::NoRecheckNoUnique || vn.0 == Status::Issued;
                if !(if_match && recheck) {
                    finish(&mut s, e, End::VersionStale);
                }
            }
            Step::Supersede => s.pending[e].vn = Some((Status::Superseded, vn.1 + 1)),
            Step::Insert => {
                let issued_now = u8::from(vn.0 == Status::Issued) + s.issued_revs;
                if self.variant != Variant::NoRecheckNoUnique && issued_now >= 1 {
                    finish(&mut s, e, End::Unique23505);
                } else {
                    s.pending[e].rev = true;
                }
            }
            Step::Number => s.pending[e].number = true,
            Step::Commit => {
                let p = s.pending[e];
                if let Some(row) = p.vn {
                    s.vn = row;
                }
                s.issued_revs += u8::from(p.rev);
                s.numbers += u8::from(p.number);
                finish(&mut s, e, End::Committed);
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(P_ONE_ISSUED, |_, s: &State| s.issued() <= 1),
            Property::always(P_ONE_WINNER, |m: &EditModel, s: &State| {
                !m.all_ended(s) || m.one_winner(s)
            }),
            Property::always(P_NO_23505, |_, s: &State| {
                !s.end.contains(&Some(End::Unique23505))
            }),
        ]
    }
}
