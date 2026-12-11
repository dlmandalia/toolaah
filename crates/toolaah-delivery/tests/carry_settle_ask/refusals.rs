//! Req 14.4 and Req 9: every refusal is 2030 `SHORT_PICK_REFUSED` (409) with zero writes and no
//! commit (txn.md §2). A lost claim fence is the existing `CLAIM_LEASE_LOST`.

use toolaah_delivery::carry_settle_ask::{
    ASK_ANSWER_CAS_SQL, MSG_CLAIM_FENCE_SQL, NOTE_OUTBOX_SQL, PickChannel, ShortPickError,
};
use toolaah_delivery::extra_short::closed_short_stamp::SETTLE_CLOSED_SHORT_STAMP_SQL;
use toolaah_ports::ErrorCode;

use crate::{
    FAKE_FINISH, FAKE_NOTE, Fake, Forced, NoteMode, World, assert_refused, assert_zero_writes,
    block_on, client, port_err, rates, req,
};

fn settle(
    fake: &Fake,
    key: &str,
    ch: PickChannel,
) -> Result<toolaah_ports::StoredResult, ShortPickError> {
    block_on(
        fake.picks(NoteMode::Issued)
            .settle(&req(key, ch), &rates(), &client()),
    )
}

fn carry(
    fake: &Fake,
    key: &str,
    ch: PickChannel,
) -> Result<toolaah_ports::StoredResult, ShortPickError> {
    block_on(fake.picks(NoteMode::Issued).carry(&req(key, ch)))
}

/// No statement that writes ran (reads and locks only).
fn assert_no_write_sql(fake: &Fake) {
    let sqls = fake.sqls();
    for w in [
        SETTLE_CLOSED_SHORT_STAMP_SQL,
        FAKE_NOTE,
        ASK_ANSWER_CAS_SQL,
        FAKE_FINISH,
        NOTE_OUTBOX_SQL,
    ] {
        assert!(
            !sqls.contains(&w),
            "no write before step 3 on this refusal: {w}"
        );
    }
}

#[test]
fn carry_settle_ask_error_constants() {
    assert_eq!(ShortPickError::CODE, 2030);
    assert_eq!(ShortPickError::NAME, "SHORT_PICK_REFUSED");
    assert_eq!(ShortPickError::HTTP_STATUS, 409);
}

#[test]
fn carry_settle_ask_refused_ask_not_open() {
    for ch in [PickChannel::Wa, PickChannel::Ui] {
        let mut w = World::with_open_ask();
        w.asks[0].state = "EXPIRED";
        let fake = Fake::new(w.clone());
        assert_refused(settle(&fake, "k1", ch));
        assert_no_write_sql(&fake);
        assert_zero_writes(&fake, &w);
        let fake = Fake::new(w.clone());
        assert_refused(carry(&fake, "k1", ch));
        assert_no_write_sql(&fake);
        assert_zero_writes(&fake, &w);
    }
}

#[test]
fn carry_settle_ask_refused_fill_then_settle_pending_zero() {
    let mut w = World::with_open_ask();
    w.pending = 0;
    let fake = Fake::new(w.clone());
    assert_refused(settle(&fake, "k1", PickChannel::Wa));
    assert_no_write_sql(&fake);
    assert_zero_writes(&fake, &w);
    let fake = Fake::new(w.clone());
    assert_refused(carry(&fake, "k1", PickChannel::Wa));
    assert_zero_writes(&fake, &w);
}

#[test]
fn carry_settle_ask_refused_stamp_false() {
    let w = World::with_open_ask();
    let fake = Fake::new(w.clone());
    fake.force(SETTLE_CLOSED_SHORT_STAMP_SQL, Forced::Rows(0));
    assert_refused(settle(&fake, "k1", PickChannel::Ui));
    assert_eq!(fake.note_calls(), 0, "no note after a 0-row stamp");
    assert!(!fake.sqls().contains(&ASK_ANSWER_CAS_SQL));
    assert_zero_writes(&fake, &w);
}

#[test]
fn carry_settle_ask_refused_cas_zero_rows_rolls_back_stamp_and_note() {
    let w = World::with_open_ask();
    let fake = Fake::new(w.clone());
    fake.force(ASK_ANSWER_CAS_SQL, Forced::Rows(0));
    assert_refused(settle(&fake, "k1", PickChannel::Wa));
    let sqls = fake.sqls();
    assert!(sqls.contains(&SETTLE_CLOSED_SHORT_STAMP_SQL), "stamp ran");
    assert!(sqls.contains(&FAKE_NOTE), "note issued");
    assert!(!sqls.contains(&FAKE_FINISH), "no finish after a failed CAS");
    assert_zero_writes(&fake, &w);
    assert!(!fake.world().stamped, "the stamp is undone");
    assert_eq!(fake.world().notes, 0, "the note is undone");

    let fake = Fake::new(w.clone());
    fake.force(ASK_ANSWER_CAS_SQL, Forced::Rows(0));
    assert_refused(carry(&fake, "k1", PickChannel::Ui));
    assert_zero_writes(&fake, &w);
}

#[test]
fn carry_settle_ask_refused_other_key_on_answered_ask() {
    let fake = Fake::new(World::with_open_ask());
    settle(&fake, "k1", PickChannel::Wa).unwrap();
    let after_first = fake.world();
    fake.clear_log();
    assert_refused(settle(&fake, "k2", PickChannel::Wa));
    assert_no_write_sql(&fake);
    assert_zero_writes(&fake, &after_first);
    assert_eq!(fake.world().notes, 1, "still one note");
    assert_refused(carry(&fake, "k3", PickChannel::Ui));
    assert_zero_writes(&fake, &after_first);
}

#[test]
fn carry_settle_ask_not_stamped_outcome_is_internal() {
    let w = World::with_open_ask();
    let fake = Fake::new(w.clone());
    let r = block_on(fake.picks(NoteMode::NotStamped).settle(
        &req("k1", PickChannel::Ui),
        &rates(),
        &client(),
    ));
    assert_eq!(port_err(r), ErrorCode::Internal);
    assert_zero_writes(&fake, &w);
}

#[test]
fn carry_settle_ask_wa_fence_mismatch_is_claim_lease_lost() {
    let w = World::with_open_ask();
    let fake = Fake::new(w.clone());
    fake.force(MSG_CLAIM_FENCE_SQL, Forced::Value(Some(2)));
    assert_eq!(
        port_err(settle(&fake, "k1", PickChannel::Wa)),
        ErrorCode::ClaimLeaseLost
    );
    assert_eq!(fake.sqls(), vec![MSG_CLAIM_FENCE_SQL]);
    assert_zero_writes(&fake, &w);
    let fake = Fake::new(w.clone());
    fake.force(MSG_CLAIM_FENCE_SQL, Forced::Value(None));
    assert_eq!(
        port_err(carry(&fake, "k1", PickChannel::Wa)),
        ErrorCode::ClaimLeaseLost
    );
    assert_zero_writes(&fake, &w);
}
