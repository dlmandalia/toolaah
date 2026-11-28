//! The contact ask drives `Asks` and `PartyService` with exact arguments, in order: answer, then save.

use mockall::Sequence;
use toolaah_asks::contact_ask::{
    ContactAskStart, answer_contact_ask, open_contact_ask, parse_contact_number,
};
use toolaah_ports::{AskKind, AskOpen, AskRef, WriteCtx};
use toolaah_types::{AskId, PartyId, Version};

use crate::{
    A1, CHAT, MockAsks, MockPartyService, P1, T1, V3, ask, assert_number_invalid, block_on, ctx,
    party,
};

#[test]
fn contact_ask_implements_port_against_mock() {
    // ---- open: exact AskOpen ----
    let mut asks = MockAsks::new();
    asks.expect_open()
        .times(1)
        .withf(|a: &AskOpen| {
            a.kind == AskKind::Do
                && a.chat_jid == CHAT
                && a.claim_key.is_none()
                && a.payload
                    == "{\"contact\":true,\"text\":\"Give me a contact number for this booking to save\",\"party_id\":7,\"booking_id\":42}"
                && a.payload.len() <= 4096
        })
        .returning(|_| Ok(AskRef::new(A1, "Q-012")));
    asks.expect_answer().never();
    let start = block_on(open_contact_ask(&asks, P1, &[], T1, CHAT, AskKind::Do)).unwrap();
    let ContactAskStart::Asked(opened) = start else {
        panic!("expected Asked, got {start:?}");
    };
    assert_eq!(opened, ask());
    assert_eq!(opened.ask_ref.q_no, "Q-012");

    // ---- answer then add_number, in sequence, with exact arguments ----
    let mut seq = Sequence::new();
    let mut asks = MockAsks::new();
    asks.expect_open().never();
    asks.expect_answer()
        .times(1)
        .in_sequence(&mut seq)
        .withf(|c: &WriteCtx, id: &AskId, answer: &String| {
            *c == ctx() && *id == A1 && answer == "{\"wa_number\":\"+919800000001\"}"
        })
        .returning(|_, _, _| Ok(()));
    let mut parties = MockPartyService::new();
    parties
        .expect_add_number()
        .times(1)
        .in_sequence(&mut seq)
        .withf(|c: &WriteCtx, id: &PartyId, v: &Version, n: &String| {
            *c == ctx() && *id == P1 && *v == V3 && n == "+919800000001"
        })
        .returning(|_, _, _, _| Ok(party(Version::new(4))));
    let saved = block_on(answer_contact_ask(
        &asks,
        &parties,
        &ctx(),
        &ask(),
        V3,
        "my number is 98000 00001 thanks",
    ))
    .unwrap();
    assert_eq!(saved.wa_number, "+919800000001");
    assert_eq!(saved.party, party(Version::new(4)));

    // ---- R4 normalising: accepted forms ----
    for (reply, want) in [
        ("9800000001", "+919800000001"),
        ("98000 00001", "+919800000001"),
        ("98000-00001", "+919800000001"),
        ("(98000) 00001", "+919800000001"),
        ("919800000001", "+919800000001"),
        ("91 98000 00001", "+919800000001"),
        ("09800000001", "+919800000001"),
        ("+919800000001", "+919800000001"),
        ("+91 98000-00001", "+919800000001"),
        ("(+91) 98000 00001", "+919800000001"),
        ("6000000001", "+916000000001"),
        ("+14155552671", "+14155552671"),
        ("+44 20 7946 0958", "+442079460958"),
        ("+12345678", "+12345678"),
        ("+123456789012345", "+123456789012345"),
        ("call - 98000 00001 -", "+919800000001"),
        ("Q-012: 9800000001, 3 bars", "+919800000001"),
        ("  9800000001\n", "+919800000001"),
    ] {
        assert_eq!(
            parse_contact_number(reply).as_deref(),
            Ok(want),
            "reply {reply:?}"
        );
    }

    // ---- R4 normalising: rejected forms ----
    for reply in [
        "5800000001",        // 10 digits not starting 6-9
        "980000000",         // 9 digits
        "98000000011",       // 11 digits, not 0-prefixed
        "919800000001 1",    // 13 digits in one run
        "915800000001",      // 91 then a non-mobile
        "05800000001",       // 0 then a non-mobile
        "+91980000000",      // +91 with 9 digits
        "+9198000000011",    // +91 with 11 digits
        "+915800000001",     // +91 then a non-mobile
        "+0123456789",       // + then 0
        "+1234567",          // 7 digits after +
        "+1234567890123456", // 16 digits after +
        "98+00000001",       // + not first
        "9800000001+",       // + not first
        "++919800000001",    // two +
    ] {
        let err = parse_contact_number(reply).unwrap_err();
        assert_number_invalid(&err, reply);
    }
}
