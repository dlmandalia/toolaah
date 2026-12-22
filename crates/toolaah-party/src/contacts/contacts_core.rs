//! `ContactsCore`: add, list, rename and remove a party's WA numbers (02-prd-channels FR-74).
//! Every check runs before the first store write, so each `Err` leaves zero writes.

use toolaah_ports::{Error, ErrorCode, FieldErr, WriteCtx};
use toolaah_types::PartyId;

use super::store::{Contact, ContactId, ContactInsert, ContactStore, NewContact};
use crate::numbers_alias::normalize_number;

/// M05 contacts logic over a store. Numbers are stored and compared in the FR-74 normalized form
/// of `normalize_number`, the form the WA sender lookup searches for.
#[derive(Debug)]
pub struct ContactsCore<S> {
    store: S,
}

impl<S: ContactStore> ContactsCore<S> {
    /// Core over `store`.
    pub fn new(store: S) -> ContactsCore<S> {
        ContactsCore { store }
    }

    /// Adds one number to `party_id`, normalized. Blank fields, a number that does not normalize
    /// and a number the party already has are `VALIDATION`; the same number under another party is
    /// accepted as its own row.
    pub async fn add(
        &self,
        _ctx: &WriteCtx,
        party_id: PartyId,
        body: NewContact,
    ) -> Result<Contact, Error> {
        let mut body = NewContact {
            number: body.number.trim().to_owned(),
            nickname: body.nickname.trim().to_owned(),
            source_msg_id: body.source_msg_id.trim().to_owned(),
        };
        let mut fields = Vec::new();
        check_text(&mut fields, "number", &body.number);
        if !body.number.is_empty() {
            match normalize_number(&body.number) {
                Some(number) => body.number = number,
                None => fields.push(FieldErr::new("number", "format")),
            }
        }
        check_text(&mut fields, "nickname", &body.nickname);
        check_text(&mut fields, "source_msg_id", &body.source_msg_id);
        if !fields.is_empty() {
            return Err(validation("contact is invalid", fields));
        }
        match self.store.insert_contact(party_id, body.clone()).await? {
            ContactInsert::Inserted(id) => Ok(Contact {
                id,
                party_id,
                number: body.number,
                nickname: body.nickname,
                source_msg_id: body.source_msg_id,
            }),
            ContactInsert::Duplicate => Err(validation(
                "number is already a contact of the party",
                vec![FieldErr::new("number", "taken")],
            )),
        }
    }

    /// The contacts of `party_id`. Never writes.
    pub async fn list(&self, party_id: PartyId) -> Result<Vec<Contact>, Error> {
        self.store.list_contacts(party_id).await
    }

    /// Renames contact `id` of `party_id` and returns it.
    pub async fn set_nickname(
        &self,
        _ctx: &WriteCtx,
        party_id: PartyId,
        id: ContactId,
        nickname: String,
    ) -> Result<Contact, Error> {
        let nickname = nickname.trim().to_owned();
        let mut fields = Vec::new();
        check_text(&mut fields, "nickname", &nickname);
        if !fields.is_empty() {
            return Err(validation("contact nickname is invalid", fields));
        }
        if !self.store.update_nickname(party_id, id, nickname).await? {
            return Err(not_found());
        }
        self.store
            .get_contact(party_id, id)
            .await?
            .ok_or_else(not_found)
    }

    /// Deletes contact `id` of `party_id`.
    pub async fn remove(
        &self,
        _ctx: &WriteCtx,
        party_id: PartyId,
        id: ContactId,
    ) -> Result<(), Error> {
        if self.store.delete_contact(party_id, id).await? {
            Ok(())
        } else {
            Err(not_found())
        }
    }
}

fn check_text(fields: &mut Vec<FieldErr>, path: &'static str, value: &str) {
    if value.is_empty() {
        fields.push(FieldErr::new(path, "blank"));
    }
}

fn validation(detail: &'static str, fields: Vec<FieldErr>) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.extend(fields);
    err
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "contact not found")
}
