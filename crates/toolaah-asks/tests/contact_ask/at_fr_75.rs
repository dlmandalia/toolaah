//! AT-FR-75-a: no number gives a group ask; the reply is saved; the caller is told to send.

use toolaah_asks::contact_ask::{
    CONTACT_ASK_TEXT, ContactAskStart, answer_contact_ask, open_contact_ask,
};
use toolaah_ports::{AskKind, AskOpen, AskRef};

use crate::{
    A1, CHAT, MockAsks, MockPartyService, P1, T1, V3, ask, asks_untouched, block_on, ctx, party,
};

#[test]
fn contact_ask_at_fr_75_a() {
    assert_eq!(
        CONTACT_ASK_TEXT,
        "Give me a contact number for this booking to save"
    );

    // No saved number: exactly one group ask with the fixed text.
    let mut asks = MockAsks::new();
    asks.expect_open()
        .times(1)
        .withf(|a: &AskOpen| {
            a.kind == AskKind::File
                && a.chat_jid == CHAT
                && a.claim_key.is_none()
                && a.payload.contains("\"contact\":true")
                && a.payload
                    .contains("\"text\":\"Give me a contact number for this booking to save\"")
        })
        .returning(|_| Ok(AskRef::new(A1, "Q-012")));
    asks.expect_answer().never();
    let start = block_on(open_contact_ask(&asks, P1, &[], T1, CHAT, AskKind::File)).unwrap();
    assert_eq!(start, ContactAskStart::Asked(ask()));

    // The reply "98000 00001" is answered, saved as +919800000001, and the caller may send.
    let mut asks = MockAsks::new();
    asks.expect_open().never();
    asks.expect_answer().times(1).returning(|_, _, _| Ok(()));
    let mut parties = MockPartyService::new();
    parties
        .expect_add_number()
        .times(1)
        .withf(|_, id, v, n| *id == P1 && *v == V3 && n == "+919800000001")
        .returning(|_, _, _, _| Ok(party(V3)));
    let saved = block_on(answer_contact_ask(
        &asks,
        &parties,
        &ctx(),
        &ask(),
        V3,
        "98000 00001",
    ))
    .unwrap();
    assert_eq!(saved.wa_number, "+919800000001");
    assert_eq!(saved.party, party(V3));

    // A party with a saved number: send now, no ask.
    let asks = asks_untouched();
    let saved_numbers = vec!["+919800000001".to_string()];
    let start = block_on(open_contact_ask(
        &asks,
        P1,
        &saved_numbers,
        T1,
        CHAT,
        AskKind::File,
    ))
    .unwrap();
    assert_eq!(start, ContactAskStart::SendNow);
}
