//! FR-74: add a WA number to a party; a party holds numbers 1..n.

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, FieldErr, Party, WriteCtx};
use toolaah_types::{PartyId, Version};

/// Storage seam for FR-74 number adding over `party` and `party_number`
/// (`contracts/sql/0002_party.sql`). Mocked in tests; the real store comes later.
pub trait NumberStore: Send + Sync {
    /// The party with its current `party.version`, `None` if the id is unknown
    /// (`contracts/sql/0002_party.sql`).
    fn get_party(&self, id: PartyId) -> impl Future<Output = Result<Option<Party>, Error>> + Send;

    /// The party holding a normalised `party_number.wa_number`, if any
    /// (`contracts/sql/0002_party.sql`, `wa_number` is unique).
    fn number_owner(
        &self,
        wa_number: &str,
    ) -> impl Future<Output = Result<Option<PartyId>, Error>> + Send;

    /// One write: inserts the `party_number` row and bumps `party.version` from
    /// `expected` together, returning the updated party (FR-74;
    /// `contracts/sql/0002_party.sql`).
    fn insert_number(
        &self,
        id: PartyId,
        expected: Version,
        wa_number: &str,
    ) -> impl Future<Output = Result<Party, Error>> + Send;
}

/// Normalises a WA number: drops ASCII spaces, `-`, `(`, `)` and one leading
/// `+`, then requires 8 to 15 ASCII digits; `None` if invalid. No country code is
/// added. Assumption pending a written rule (U1.8 normalisation rules).
pub fn normalize_number(raw: &str) -> Option<String> {
    let kept: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
        .collect();
    let digits = kept.strip_prefix('+').unwrap_or(&kept).to_string();
    let valid = (8..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    valid.then_some(digits)
}

/// FR-74 add-number with the argument types of `PartyService::add_number`.
/// Order: number valid, party known, `expected` current, number not on another
/// party; already on this party returns it unchanged with no write. Every `Err`
/// makes zero writes; store errors pass through unchanged.
// The port fixes `Result<Party, Error>`, as in contracts/ports/src/service.rs.
#[allow(clippy::result_large_err)]
pub async fn add_number<S: NumberStore>(
    store: &S,
    _ctx: &WriteCtx,
    id: PartyId,
    expected: Version,
    wa_number: String,
) -> Result<Party, Error> {
    let number = normalize_number(&wa_number)
        .ok_or_else(|| wa_number_err("WA number must be 8 to 15 digits", "format"))?;
    let party = store
        .get_party(id)
        .await?
        .ok_or_else(|| Error::new(ErrorCode::NotFound, "party not found"))?;
    if party.version != expected {
        return Err(Error::new(
            ErrorCode::VersionStale,
            "party version is stale",
        ));
    }
    match store.number_owner(&number).await? {
        Some(owner) if owner == id => Ok(party),
        Some(_) => Err(wa_number_err(
            "WA number belongs to another party",
            "unique",
        )),
        None => store.insert_number(id, expected, &number).await,
    }
}

fn wa_number_err(detail: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new("wa_number", rule));
    err
}
