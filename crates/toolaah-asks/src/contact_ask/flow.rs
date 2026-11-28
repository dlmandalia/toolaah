//! Open and answer the contact ask through the `Asks` and `PartyService` ports (FR-75).

use toolaah_ports::{AskKind, AskOpen, AskRef, Asks, Error, Party, PartyService, WriteCtx};
use toolaah_types::{PartyId, TradeId, Version};

use super::number::parse_contact_number;

/// The group ask text (02-prd-channels FR-75).
pub const CONTACT_ASK_TEXT: &str = "Give me a contact number for this booking to save";

/// An open contact ask: the ask, and the party and booking it saves a number for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactAsk {
    /// The ask `Asks::open` returned (sql/0005 `ask.id`, `q_no`).
    pub ask_ref: AskRef,
    /// The party the number is saved to.
    pub party_id: PartyId,
    /// The booking (`trade` row) that needs the number.
    pub booking_id: TradeId,
    /// The group the ask was opened in.
    pub chat_jid: String,
}

/// Outcome of `open_contact_ask`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContactAskStart {
    /// The party has a saved number; no ask was opened.
    SendNow,
    /// One ask was opened; the reply goes to `answer_contact_ask`.
    Asked(ContactAsk),
}

/// The number was saved; the caller may send now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactSaved {
    /// The saved number, `+<cc><digits>`.
    pub wa_number: String,
    /// The party as `add_number` returned it.
    pub party: Party,
}

/// Opens the contact ask in `chat_jid` when `saved_numbers` is empty; otherwise returns `SendNow`.
/// An `Asks::open` error is returned unchanged.
pub async fn open_contact_ask(
    asks: &impl Asks,
    party_id: PartyId,
    saved_numbers: &[String],
    booking_id: TradeId,
    chat_jid: &str,
    kind: AskKind,
) -> Result<ContactAskStart, Error> {
    if !saved_numbers.is_empty() {
        return Ok(ContactAskStart::SendNow);
    }
    // Every value is a fixed string or an integer, so nothing needs escaping; well under 4 KB.
    let payload = format!(
        "{{\"contact\":true,\"text\":\"{CONTACT_ASK_TEXT}\",\"party_id\":{},\"booking_id\":{}}}",
        party_id.get(),
        booking_id.get()
    );
    let ask_ref = asks.open(AskOpen::new(kind, chat_jid, payload)).await?;
    Ok(ContactAskStart::Asked(ContactAsk {
        ask_ref,
        party_id,
        booking_id,
        chat_jid: chat_jid.to_owned(),
    }))
}

/// Parses `reply`, answers the ask with `{"wa_number":"<number>"}`, then saves the number to the party
/// at `expected`. A parse error makes no port call; an `answer` error skips `add_number`; port errors
/// are returned unchanged.
pub async fn answer_contact_ask(
    asks: &impl Asks,
    parties: &impl PartyService,
    ctx: &WriteCtx,
    ask: &ContactAsk,
    expected: Version,
    reply: &str,
) -> Result<ContactSaved, Error> {
    let wa_number = parse_contact_number(reply)?;
    asks.answer(
        ctx,
        ask.ask_ref.id,
        format!("{{\"wa_number\":\"{wa_number}\"}}"),
    )
    .await?;
    let party = parties
        .add_number(ctx, ask.party_id, expected, wa_number.clone())
        .await?;
    Ok(ContactSaved { wa_number, party })
}
