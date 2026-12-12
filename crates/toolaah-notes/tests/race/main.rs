//! U3.23 F9 race suite (04-lld/05-delta-v027-txn.md §2, §4, §5; layout §2): G1 C-2 order, G2
//! handover-vs-cut, G11 two edits on one vN, G11-R single edit, and AT-FR-126-c. Real U2.26
//! `Notes` and U2.27 `Settle` run on a lock-aware fake store; each interleaving is forced with
//! pauses and lock waits, never left to the scheduler.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod fake;
mod handover;

use std::sync::Arc;
use std::thread;

use fake::{
    ASK, FakeDb, FakeSettings, Outcome, PREM_739, Q_SERIES, SELL_NET, SQLSTATE_UNIQUE, SQOFF_MCX,
    Store, TRADE, TestClock, TxView, actor, block_on, kg,
};
use handover::{Expect, handover};
use toolaah_notes::note::{NoteRecord, NoteStore, Notes};
use toolaah_notes::settle::{
    AskState, Confirmed, CutAsk, Hash32, LockKind, LockStep, Settle, SettleConfig, SettlePorts,
    check_lock_order, check_new_ask_order,
};
use toolaah_ports::{
    Db, Error, ErrorCode, NewEvent, Note, NoteService, NoteStatus, QtyCut, SettleService,
    Settlement, Source, WriteCtx,
};
use toolaah_types::{AskId, EventSeq, PartyId, Qty, Version};

use LockKind::{ForUpdate, Insert, Share, Update};

type Svc = Settle<Store, Store, Store, fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>>;

fn zero_hash(_prev: &Hash32, _seq: EventSeq, _event: &NewEvent) -> Result<Hash32, Error> {
    Ok([0; 32])
}

struct Rig {
    store: Store,
    db: FakeDb,
    svc: Svc,
    notes: Notes<Store>,
}

fn rig() -> Rig {
    let store = Store::new();
    let ports = SettlePorts {
        db: Arc::new(FakeDb {
            store: store.clone(),
        }),
        settings: Arc::new(FakeSettings),
        clock: Arc::new(TestClock),
    };
    let hash: fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> = zero_hash;
    let config = SettleConfig {
        bullion_jid: "bullion@g.us".to_owned(),
        delivery_jid: "delivery@g.us".to_owned(),
    };
    let svc = Settle::new(
        ports,
        store.clone(),
        store.clone(),
        store.clone(),
        hash,
        config,
    );
    let notes = Notes::new(
        Arc::new(FakeDb {
            store: store.clone(),
        }),
        Arc::new(FakeSettings),
        Arc::new(TestClock),
        store.clone(),
    );
    Rig {
        db: FakeDb {
            store: store.clone(),
        },
        store,
        svc,
        notes,
    }
}

/// The `settle_prem` ask payload: cut `qty` of trade 100 asked at `trade.version` 3.
fn cut_ask(qty: Qty) -> CutAsk {
    CutAsk {
        trade: TRADE,
        trade_version: Version::new(3),
        party: PartyId::new(9),
        booking_serial: 42,
        qty,
        sell_net: SELL_NET,
        sqoff_mcx: Some(SQOFF_MCX),
        cut_msg_id: Some("cut-msg".to_owned()),
        cut_sender: "x@s.whatsapp.net".to_owned(),
        chat_jid: "bullion@g.us".to_owned(),
    }
}

fn ctx(key: &str) -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "y@s.whatsapp.net");
    ctx.msg_id = Some(key.to_owned());
    ctx
}

impl Rig {
    /// U2.27 `confirm_in` of `ask` with the GC-16 premium, as the calling thread's actor.
    fn confirm(&self, key: &str, ask: AskId) -> Result<Confirmed, Error> {
        block_on(self.svc.confirm_in(&ctx(key), ask, PREM_739.to_owned()))
    }

    /// U2.26 `NoteService::edit` (own txn) of `id` with If-Match `expected`.
    fn edit(&self, id: toolaah_ports::NoteId, expected: Version) -> Result<Note, Error> {
        let reason = Some("rate typo".to_owned());
        block_on(self.notes.edit(&ctx("edit"), id, expected, reason))
    }

    /// Settles ask 700 (35 kg at version 3) so a DN vN exists; returns its settlement and note.
    fn issued(&self) -> (Settlement, Note) {
        self.store.put_ask(ASK, cut_ask(kg(35)));
        self.store.put_claim("answer-0", 1);
        match self.confirm("answer-0", ASK) {
            Ok(Confirmed::Settled(s, Some(n))) => (s, n),
            other => panic!("seed settle: {other:?}"),
        }
    }
}

fn tables(steps: &[LockStep]) -> Vec<&'static str> {
    steps.iter().map(|s| s.table).collect()
}

/// Every recorded txn keeps the canonical order (U2.27 checker; no copy of the list here).
fn assert_lock_order(txns: &[TxView]) {
    for t in txns {
        if let Err(e) = check_lock_order(&t.steps) {
            panic!("{} txn {}: {e}\n{:?}", t.actor, t.id, t.steps);
        }
    }
}

fn writes_of(txns: &[TxView]) -> usize {
    txns.iter().map(|t| t.writes.len()).sum()
}

fn expect_code<T: std::fmt::Debug>(r: Result<T, Error>, code: ErrorCode) -> Error {
    match r {
        Err(e) if e.code == code => e,
        other => panic!("expected {code}: {other:?}"),
    }
}

fn issued_notes(records: &[NoteRecord], s: &Settlement) -> Vec<NoteRecord> {
    records
        .iter()
        .filter(|r| r.note.settlement_id == Some(s.id) && r.note.status == NoteStatus::Issued)
        .cloned()
        .collect()
}

// ---------------------------------------------------------------- G1

/// G1 / txn §4: an F6 mismatch rolls the settle back and runs C-2 in the order fence -> Q series
/// -> CAS old ask OPEN->EXPIRED -> new ask; two racing C-2 on one old ask give one new ask and one
/// 2010 with 0 writes.
#[test]
fn g1_c2_order() {
    // (a) One C-2 through the real U2.27 path.
    let r = rig();
    r.store.put_ask(ASK, cut_ask(kg(35)));
    r.store.put_claim("answer-1", 1);
    r.store.set_trade_version(4);
    actor("w1");
    let next = match r.confirm("answer-1", ASK) {
        Ok(Confirmed::NewAsk(next)) => next,
        other => panic!("expected a C-2 new ask: {other:?}"),
    };
    let txns = r.store.txns_of("w1");
    assert_eq!(txns.len(), 2, "settle txn, then the C-2 txn");
    assert_eq!(txns[0].outcome, Outcome::RolledBack);
    assert_eq!(tables(&txns[0].steps), ["msg_claim", "trade"]);
    assert!(txns[0].writes.is_empty(), "the rolled-back settle wrote");
    let c2 = &txns[1];
    assert_eq!(c2.outcome, Outcome::Committed);
    check_new_ask_order(&c2.steps).unwrap();
    let kinds: Vec<(&str, LockKind)> = c2.steps.iter().map(|s| (s.table, s.kind)).collect();
    assert_eq!(
        kinds,
        [
            ("msg_claim", ForUpdate),
            ("series", ForUpdate),
            ("ask", Update),
            ("ask", Insert),
            ("series", Update),
        ]
    );
    assert_eq!(c2.steps[1].id, Q_SERIES, "the Q series row");
    assert_eq!(c2.steps[2].id, ASK.get(), "the CAS is on the old ask");
    assert_eq!(c2.steps[3].id, next.id.get());
    let t = r.store.tables();
    assert_eq!(t.ask(ASK).map(|a| a.state), Some(AskState::Expired));
    let new: Vec<_> = t.asks.iter().filter(|a| a.id != ASK).collect();
    assert_eq!(new.len(), 1, "exactly one new ask");
    assert_eq!(new[0].state, AskState::Open);
    assert_eq!(new[0].q_no, "Q-012");
    assert_eq!(new[0].cut.trade_version, Version::new(4));
    assert!(t.numbers.is_empty(), "no note_number taken");
    assert!(
        r.store
            .txns()
            .iter()
            .all(|t| t.steps.iter().all(|s| s.table != "note_number")),
        "a note_number lock was taken"
    );
    assert_lock_order(&r.store.txns());

    // (b) Two C-2 on the same old ask: w1 and w2 both pass the settle txn (ask OPEN, F6 mismatch)
    // and stop in their C-2 txn after the fence; w1 runs to COMMIT while w2 waits on the Q series.
    let r = rig();
    r.store.put_ask(ASK, cut_ask(kg(35)));
    r.store.put_claim("answer-1", 1);
    r.store.put_claim("answer-2", 1);
    r.store.set_trade_version(4);
    let (out1, out2) = thread::scope(|s| {
        let p1 = r.store.pause("w1", "ask_series_lock");
        let h1 = s.spawn(|| {
            actor("w1");
            r.confirm("answer-1", ASK)
        });
        p1.arrived();
        let p2 = r.store.pause("w2", "ask_series_lock");
        let h2 = s.spawn(|| {
            actor("w2");
            r.confirm("answer-2", ASK)
        });
        p2.arrived();
        let c1 = r.store.pause("w1", "commit");
        p1.release();
        c1.arrived();
        p2.release();
        r.store.wait_blocked("w2", "series");
        c1.release();
        (h1.join().unwrap(), h2.join().unwrap())
    });
    assert!(matches!(out1, Ok(Confirmed::NewAsk(_))), "{out1:?}");
    expect_code(out2, ErrorCode::AskCasFailed);
    let t = r.store.tables();
    assert_eq!(t.ask(ASK).map(|a| a.state), Some(AskState::Expired));
    assert_eq!(t.asks.iter().filter(|a| a.id != ASK).count(), 1);
    assert!(t.numbers.is_empty());
    let loser = r.store.txns_of("w2");
    assert_eq!(loser.len(), 2);
    assert!(loser.iter().all(|t| t.outcome == Outcome::RolledBack));
    assert_eq!(writes_of(&loser), 0, "the 2010 loser wrote: {loser:?}");
    assert_eq!(
        tables(&loser[1].steps),
        ["msg_claim", "series", "ask"],
        "loser: fence, Q series, CAS (0 rows), no insert"
    );
    for t in r.store.txns() {
        check_new_ask_order(&t.steps).unwrap();
    }
    assert_lock_order(&r.store.txns());

    // (c) Broken orders: ask before series, and no EXPIRED CAS, are both rejected.
    let ask_first = [
        LockStep::new("msg_claim", 1, ForUpdate),
        LockStep::new("ask", ASK.get(), Update),
        LockStep::new("series", Q_SERIES, ForUpdate),
        LockStep::new("ask", 2000, Insert),
    ];
    assert!(check_lock_order(&ask_first).is_err());
    assert!(check_new_ask_order(&ask_first).is_err());
    let no_cas = [
        LockStep::new("msg_claim", 1, ForUpdate),
        LockStep::new("series", Q_SERIES, ForUpdate),
        LockStep::new("ask", 2000, Insert),
        LockStep::new("series", Q_SERIES, Update),
    ];
    assert!(check_new_ask_order(&no_cas).is_err());
}

// ---------------------------------------------------------------- G2

/// G2 / layout §2: a handover waits on a live settle's `trade FOR UPDATE`; after the cut commits its
/// recheck gives 2005 with no write. Reverse order: the handover commits first and the cut is
/// refused below the delivered qty (2005). The handover never writes the trade row.
#[test]
fn g2_handover_vs_cut() {
    // Cut first: settle holds the trade while the handover arrives.
    let r = rig();
    r.store.put_ask(ASK, cut_ask(kg(35)));
    r.store.put_claim("answer-1", 1);
    let (version, delivered, rows) = r.store.fence_read();
    let expect = Expect {
        version,
        delivered,
        row: rows[0],
    };
    let (settled, handed) = thread::scope(|s| {
        let held = r.store.pause("settle", "commit");
        let hs = s.spawn(|| {
            actor("settle");
            r.confirm("answer-1", ASK)
        });
        held.arrived();
        let hh = s.spawn(|| {
            actor("handover");
            handover(&r.db, &expect)
        });
        r.store.wait_blocked("handover", "trade");
        let waiting = r.store.txns_of("handover");
        assert_eq!(waiting.len(), 1);
        assert!(
            waiting[0].steps.is_empty(),
            "handover got past trade FOR SHARE"
        );
        assert_eq!(waiting[0].outcome, Outcome::Open);
        held.release();
        (hs.join().unwrap(), hh.join().unwrap())
    });
    assert!(matches!(settled, Ok(Confirmed::Settled(..))), "{settled:?}");
    let e = expect_code(handed, ErrorCode::ReleasedLocked);
    assert!(e.detail.contains("version"), "{e}");
    let h = r.store.txns_of("handover");
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].outcome, Outcome::RolledBack);
    assert_eq!(
        h[0].steps,
        [
            LockStep::new("trade", TRADE.get(), Share),
            LockStep::new("allocation", 201, ForUpdate),
            LockStep::new("allocation", 202, ForUpdate),
        ]
    );
    assert!(
        h[0].writes.is_empty(),
        "stale handover wrote: {:?}",
        h[0].writes
    );
    let t = r.store.tables();
    assert_eq!(t.trade.version, Version::new(4));
    assert_eq!(t.trade.qty, kg(25));
    assert_eq!(t.delivered(), kg(0), "nothing delivered");
    assert_lock_order(&r.store.txns());

    // Handover first: it holds `trade FOR SHARE` while the settle's `trade FOR UPDATE` waits.
    let r = rig();
    r.store.put_ask(ASK, cut_ask(kg(35)));
    r.store.put_claim("answer-1", 1);
    let (version, delivered, rows) = r.store.fence_read();
    let expect = Expect {
        version,
        delivered,
        row: rows[0],
    };
    let (handed, settled) = thread::scope(|s| {
        let held = r.store.pause("handover", "commit");
        let hh = s.spawn(|| {
            actor("handover");
            handover(&r.db, &expect)
        });
        held.arrived();
        let hs = s.spawn(|| {
            actor("settle");
            r.confirm("answer-1", ASK)
        });
        r.store.wait_blocked("settle", "trade");
        held.release();
        (hh.join().unwrap(), hs.join().unwrap())
    });
    handed.unwrap();
    let e = expect_code(settled, ErrorCode::ReleasedLocked);
    assert!(e.detail.contains("below delivered"), "{e}");
    let t = r.store.tables();
    assert_eq!(
        t.trade.version,
        Version::new(3),
        "refused cut left the trade"
    );
    assert_eq!(t.trade.qty, kg(60));
    assert_eq!(t.delivered(), kg(30));
    assert!(t.settlements.is_empty() && t.notes.is_empty() && t.numbers.is_empty());
    assert_eq!(t.ask(ASK).map(|a| a.state), Some(AskState::Open));
    let settle = r.store.txns_of("settle");
    assert_eq!(settle.len(), 1);
    assert_eq!(settle[0].outcome, Outcome::RolledBack);
    assert!(settle[0].writes.is_empty(), "refused cut wrote");
    let h = r.store.txns_of("handover");
    assert_eq!(h[0].outcome, Outcome::Committed);
    assert_eq!(h[0].writes.len(), 1);
    assert_lock_order(&r.store.txns());

    // In both orders the handover never wrote the trade row.
    for t in r.store.txns_of("handover").iter().chain(&h) {
        assert!(
            t.writes.iter().all(|w| w.table != "trade"),
            "{:?}",
            t.writes
        );
        assert!(
            t.steps
                .iter()
                .all(|s| s.table != "trade" || s.kind == Share),
            "handover took more than trade FOR SHARE: {:?}",
            t.steps
        );
    }
}

// ---------------------------------------------------------------- G11

/// G11 / txn §2: two edits of one ISSUED vN with the same If-Match; the second waits on `note FOR
/// UPDATE` until the first commits, then gets 2001 with no write and no `note_number`. Never two
/// ISSUED notes for one settlement.
#[test]
fn g11_two_edits_one_winner() {
    let r = rig();
    let (settlement, vn) = r.issued();
    assert_eq!(vn.status, NoteStatus::Issued);
    assert_eq!(vn.version, Version::INITIAL);
    let (won, lost) = thread::scope(|s| {
        let c1 = r.store.pause("e1", "commit");
        let h1 = s.spawn(|| {
            actor("e1");
            r.edit(vn.id, Version::INITIAL)
        });
        c1.arrived();
        let h2 = s.spawn(|| {
            actor("e2");
            r.edit(vn.id, Version::INITIAL)
        });
        r.store.wait_blocked("e2", "note");
        let mid = r.store.tables();
        assert_eq!(
            mid.issued_for(settlement.id),
            1,
            "two ISSUED while e1 is open"
        );
        assert!(
            r.store.txns_of("e2")[0].steps.is_empty(),
            "e2 got the note lock"
        );
        c1.release();
        (h1.join().unwrap(), h2.join().unwrap())
    });
    let r1 = won.unwrap();
    let e = expect_code(lost, ErrorCode::VersionStale);
    assert!(e.detail.contains("stale"), "If-Match under the lock: {e}");
    let base = vn.note_number.clone().unwrap();
    assert_eq!(r1.note_number, Some(format!("{base}-R1")));
    assert_eq!(r1.supersedes, Some(vn.id));
    let t = r.store.tables();
    let issued = issued_notes(&t.notes, &settlement);
    assert_eq!(issued.len(), 1);
    assert_eq!(issued[0].note.id, r1.id);
    let old = t.notes.iter().find(|n| n.note.id == vn.id).unwrap();
    assert_eq!(old.note.status, NoteStatus::Superseded);
    assert_eq!(old.note.version, Version::new(2));
    let revs: Vec<i16> = t.numbers.iter().map(|n| n.number.rev).collect();
    assert_eq!(revs, [0, 1], "one -R1 number only");
    let loser = r.store.txns_of("e2");
    assert_eq!(loser.len(), 1);
    assert_eq!(loser[0].outcome, Outcome::RolledBack);
    assert!(
        loser[0].writes.is_empty(),
        "loser wrote: {:?}",
        loser[0].writes
    );
    assert_eq!(
        loser[0].steps,
        [LockStep::new("note", vn.id.get(), ForUpdate)]
    );

    // The `status='ISSUED'` recheck: If-Match at the new version of the SUPERSEDED vN is 2001.
    actor("e3");
    let e = expect_code(r.edit(vn.id, Version::new(2)), ErrorCode::VersionStale);
    assert!(e.detail.contains("not ISSUED"), "{e}");
    assert_eq!(writes_of(&r.store.txns_of("e3")), 0);

    assert!(r.store.max_issued_seen() <= 1, "two ISSUED seen at once");
    assert!(
        r.store.violations().is_empty(),
        "{:?}",
        r.store.violations()
    );
    assert_lock_order(&r.store.txns());
}

/// G11-R / txn §2 step 6: one edit of vN succeeds with the partial unique active and no 23505:
/// UPDATE vN -> SUPERSEDED (version + 1) before the INSERT of the ISSUED `-R1` and its number.
#[test]
fn g11r_single_edit_no_23505() {
    let r = rig();
    let (settlement, vn) = r.issued();
    actor("e1");
    let r1 = r.edit(vn.id, Version::INITIAL).unwrap();
    assert!(
        r.store.violations().is_empty(),
        "{:?}",
        r.store.violations()
    );
    let edit = r.store.txns_of("e1");
    assert_eq!(edit.len(), 1);
    assert_eq!(edit[0].outcome, Outcome::Committed);
    let writes: Vec<(&str, String)> = edit[0]
        .writes
        .iter()
        .map(|w| (w.table, w.what.clone()))
        .collect();
    let base = vn.note_number.clone().unwrap();
    assert_eq!(
        writes,
        [
            ("note", format!("{} SUPERSEDED version 2", vn.id.get())),
            ("note", format!("{} Issued {base}-R1", r1.id.get())),
            ("note_number", format!("{} n 1 rev 1", writes_number_id(&r))),
        ]
    );
    assert_eq!(
        edit[0].steps.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [ForUpdate, Update, Insert, Insert]
    );
    assert_eq!(issued_notes(&r.store.tables().notes, &settlement).len(), 1);
    assert_lock_order(&r.store.txns());

    // The partial unique is live: an ISSUED insert while `-R1` is ISSUED (insert-first) is 23505.
    actor("probe");
    let mut tx = block_on(r.db.tx()).unwrap();
    let mut dup = r.store.tables().notes.last().cloned().unwrap();
    dup.note.note_number = Some(format!("{base}-R2"));
    let e = block_on(r.store.note_insert(&mut tx, &dup)).unwrap_err();
    assert!(e.detail.contains(SQLSTATE_UNIQUE), "{e}");
    assert!(e.detail.contains("note_settlement_issued_uq"), "{e}");
    drop(tx);
    assert_eq!(r.store.violations().len(), 1);
    assert_eq!(r.store.violations()[0].0, "probe");
    assert_eq!(issued_notes(&r.store.tables().notes, &settlement).len(), 1);
}

/// The id of the `note_number` row the edit inserted (rev 1).
fn writes_number_id(r: &Rig) -> i64 {
    r.store
        .tables()
        .numbers
        .iter()
        .find(|n| n.number.rev == 1)
        .map(|n| n.id)
        .unwrap()
}

// ---------------------------------------------------------------- AT-FR-126-c

const NOTE_PATH: [&str; 5] = ["settlement", "note", "note_number", "outbox", "event"];

/// AT-FR-126-c: after a first settle commits, a second settle on the same party/book opens a new
/// ask; the first confirm is not reused; until the new ask is answered there are 0 writes to
/// settlement, note, note_number, outbox and event. Also raced against the first commit.
#[test]
fn at_fr_126_c() {
    let cut = QtyCut {
        qty: kg(10),
        sqoff_mcx_paise: SQOFF_MCX,
    };

    // Sequential: first settle committed, then the second starts.
    let r = rig();
    r.store.put_claim("answer-1", 1);
    actor("s1");
    let a1 = block_on(r.svc.qty_cut(&ctx("cut-1"), TRADE, None, cut)).unwrap();
    let first = match r.confirm("answer-1", a1.id) {
        Ok(Confirmed::Settled(s, Some(n))) => (s, n),
        other => panic!("first settle: {other:?}"),
    };
    let mark = r.store.next_tx();
    actor("s2");
    let a2 = block_on(r.svc.qty_cut(&ctx("cut-2"), TRADE, None, cut)).unwrap();
    assert_ne!(a2.id, a1.id, "second settle reused the first ask");
    let t = r.store.tables();
    assert_eq!(t.ask(a2.id).map(|a| a.state), Some(AskState::Open));
    assert_eq!(t.ask(a1.id).map(|a| a.state), Some(AskState::Answered));
    assert_eq!(
        t.ask(a2.id).map(|a| a.cut.trade_version),
        Some(Version::new(4))
    );
    // The first confirm is not reused for the new ask: re-sending it returns the first result for
    // the first ask only, and on the new ask it does not settle.
    match r.confirm("answer-1", a1.id) {
        Ok(Confirmed::Stored(s, _)) => assert_eq!(s, first.0),
        other => panic!("replay of the first answer: {other:?}"),
    }
    let e = r.confirm("answer-1", a2.id).unwrap_err();
    assert_eq!(e.code, ErrorCode::ClaimLeaseLost, "{e}");
    let since = r.store.committed_writes_since(mark);
    assert!(
        since.iter().all(|(_, w)| !NOTE_PATH.contains(&w.table)),
        "writes before the new ask is answered: {since:?}"
    );
    let t = r.store.tables();
    assert_eq!(t.settlements.len(), 1);
    assert_eq!(t.settlements[0].ask_id, a1.id);
    assert_eq!(t.ask(a2.id).map(|a| a.state), Some(AskState::Open));
    assert_lock_order(&r.store.txns());

    // Raced: the second settle starts while the first is held just before COMMIT.
    let r = rig();
    r.store.put_claim("answer-1", 1);
    actor("main");
    let a1 = block_on(r.svc.qty_cut(&ctx("cut-1"), TRADE, None, cut)).unwrap();
    let (first, a2) = thread::scope(|s| {
        let held = r.store.pause("s1", "commit");
        let h1 = s.spawn(|| {
            actor("s1");
            r.confirm("answer-1", a1.id)
        });
        held.arrived();
        let h2 = s.spawn(|| {
            actor("s2");
            block_on(r.svc.qty_cut(&ctx("cut-2"), TRADE, None, cut))
        });
        let a2 = h2.join().unwrap();
        assert_eq!(
            r.store.txns_of("s1")[0].outcome,
            Outcome::Open,
            "the first settle committed before the second started"
        );
        held.release();
        (h1.join().unwrap(), a2)
    });
    let a2 = a2.unwrap();
    assert!(matches!(first, Ok(Confirmed::Settled(..))), "{first:?}");
    assert_ne!(a2.id, a1.id);
    let t = r.store.tables();
    assert_eq!(t.ask(a2.id).map(|a| a.state), Some(AskState::Open));
    assert_eq!(t.settlements.len(), 1);
    assert_eq!(t.settlements[0].ask_id, a1.id);
    let s2 = r.store.txns_of("s2");
    assert!(
        s2.iter()
            .flat_map(|t| &t.writes)
            .all(|w| !NOTE_PATH.contains(&w.table)),
        "second settle wrote on the note path: {s2:?}"
    );
    assert_lock_order(&r.store.txns());
}
