//! `PartyCore`: create, edit, add_gst_co and the FR-105 trade GST company (02-prd FR-105, FR-4).
//! Every check runs before the first store write, so each `Err` leaves zero writes.

use toolaah_ports::{
    Error, ErrorCode, FieldErr, Party, PartyCreate, PartyPatch, PartyRole, WriteCtx,
};
use toolaah_types::{LegalEntityId, PartyId, Version};

use super::store::{CondWrite, PartyRecord, PartyStore};

/// M05 `PartyService` logic over a store. FR-4: every caller is a master, so `WriteCtx` is never
/// used to allow or refuse anything.
#[derive(Debug)]
pub struct PartyCore<S> {
    store: S,
}

impl<S: PartyStore> PartyCore<S> {
    /// Core over `store`.
    pub fn new(store: S) -> PartyCore<S> {
        PartyCore { store }
    }

    /// `POST /parties`: validates `body`, inserts it, returns it at `Version::INITIAL`.
    pub async fn create(&self, _ctx: &WriteCtx, body: PartyCreate) -> Result<Party, Error> {
        let mut fields = Vec::new();
        check_text(&mut fields, "code", &body.code);
        check_text(&mut fields, "display_name", &body.display_name);
        check_tds(&mut fields, body.tds_rate_bp);
        check_roles(&mut fields, &body.roles);
        self.check_entity(&mut fields, body.legal_entity_id).await?;
        if !is_blank(&body.code) {
            self.check_code(&mut fields, &body.code, None).await?;
        }
        if !fields.is_empty() {
            return Err(validation("party create is invalid", fields));
        }
        let id = self.store.insert_party(body.clone()).await?;
        Ok(Party::new(id, Version::INITIAL, body))
    }

    /// `PATCH /parties/{id}`: changes the fields set in `patch` and returns the party at `expected.next()`.
    pub async fn edit(
        &self,
        _ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        patch: PartyPatch,
    ) -> Result<Party, Error> {
        let rec = self.load(id, expected).await?;
        let mut fields = Vec::new();
        if patch == PartyPatch::default() {
            fields.push(FieldErr::new("patch", "empty"));
        }
        if let Some(code) = &patch.code {
            check_text(&mut fields, "code", code);
        }
        if let Some(name) = &patch.display_name {
            check_text(&mut fields, "display_name", name);
        }
        check_tds(&mut fields, patch.tds_rate_bp);
        if let Some(roles) = &patch.roles {
            check_roles(&mut fields, roles);
        }
        if let Some(le) = patch.legal_entity_id {
            self.check_entity(&mut fields, le).await?;
        }
        if let Some(code) = &patch.code
            && !is_blank(code)
        {
            self.check_code(&mut fields, code, Some(id)).await?;
        }
        if !fields.is_empty() {
            return Err(validation("party patch is invalid", fields));
        }
        let mut party = rec.party;
        party.version = next(expected)?;
        if let Some(code) = patch.code {
            party.code = code;
        }
        if let Some(name) = patch.display_name {
            party.display_name = name;
        }
        if let Some(le) = patch.legal_entity_id {
            party.legal_entity_id = le;
        }
        if let Some(tds) = patch.tds_rate_bp {
            party.tds_rate_bp = Some(tds);
        }
        if let Some(roles) = patch.roles {
            party.roles = roles;
        }
        match self.store.update_party(expected, party.clone()).await? {
            CondWrite::Applied => Ok(party),
            CondWrite::Stale => Err(stale()),
        }
    }

    /// `POST /parties/{id}/gst-cos`: links one more GST company and returns the party at `expected.next()`.
    pub async fn add_gst_co(
        &self,
        _ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        legal_entity_id: LegalEntityId,
    ) -> Result<Party, Error> {
        let rec = self.load(id, expected).await?;
        if gst_cos(&rec).contains(&legal_entity_id) {
            return Err(validation(
                "GST company is already linked to the party",
                vec![FieldErr::new("legal_entity_id", "already_linked")],
            ));
        }
        let mut fields = Vec::new();
        self.check_entity(&mut fields, legal_entity_id).await?;
        if !fields.is_empty() {
            return Err(validation("GST company is unknown", fields));
        }
        let mut party = rec.party;
        party.version = next(expected)?;
        match self
            .store
            .insert_gst_co(id, expected, party.version, legal_entity_id)
            .await?
        {
            CondWrite::Applied => Ok(party),
            CondWrite::Stale => Err(stale()),
        }
    }

    /// FR-105: the one GST company a trade of party `id` uses. With one company and no `pick` it is
    /// that company; otherwise `pick` must be one of the party's companies. Never writes.
    pub async fn trade_gst_co(
        &self,
        id: PartyId,
        pick: Option<LegalEntityId>,
    ) -> Result<LegalEntityId, Error> {
        let rec = self.store.get_party(id).await?.ok_or_else(not_found)?;
        let cos = gst_cos(&rec);
        match (pick, cos.as_slice()) {
            (Some(le), _) if cos.contains(&le) => Ok(le),
            (Some(_), _) => Err(validation(
                "picked GST company is not the party's",
                vec![FieldErr::new("legal_entity_id", "not_of_party")],
            )),
            (None, [only]) => Ok(*only),
            (None, _) => Err(validation(
                "party has more than one GST company; pick one",
                vec![FieldErr::new("legal_entity_id", "pick_required")],
            )),
        }
    }

    /// Reads party `id`: `NOT_FOUND` if unknown, `VERSION_STALE` if not at `expected`.
    async fn load(&self, id: PartyId, expected: Version) -> Result<PartyRecord, Error> {
        let rec = self.store.get_party(id).await?.ok_or_else(not_found)?;
        if rec.party.version != expected {
            return Err(stale());
        }
        Ok(rec)
    }

    async fn check_entity(
        &self,
        fields: &mut Vec<FieldErr>,
        le: LegalEntityId,
    ) -> Result<(), Error> {
        if !self.store.legal_entity_exists(le).await? {
            fields.push(FieldErr::new("legal_entity_id", "unknown"));
        }
        Ok(())
    }

    async fn check_code(
        &self,
        fields: &mut Vec<FieldErr>,
        code: &str,
        exclude: Option<PartyId>,
    ) -> Result<(), Error> {
        if self.store.code_in_use(code.to_owned(), exclude).await? {
            fields.push(FieldErr::new("code", "taken"));
        }
        Ok(())
    }
}

/// The party's own GST company, then each `party_gst_co` link, each once.
fn gst_cos(rec: &PartyRecord) -> Vec<LegalEntityId> {
    let mut cos = vec![rec.party.legal_entity_id];
    for le in &rec.gst_cos {
        if !cos.contains(le) {
            cos.push(*le);
        }
    }
    cos
}

fn is_blank(s: &str) -> bool {
    s.trim().is_empty()
}

fn check_text(fields: &mut Vec<FieldErr>, path: &'static str, value: &str) {
    if is_blank(value) {
        fields.push(FieldErr::new(path, "blank"));
    }
}

fn check_tds(fields: &mut Vec<FieldErr>, tds_rate_bp: Option<i32>) {
    if tds_rate_bp.is_some_and(|bp| bp < 0) {
        fields.push(FieldErr::new("tds_rate_bp", "negative"));
    }
}

fn check_roles(fields: &mut Vec<FieldErr>, roles: &[PartyRole]) {
    if roles
        .iter()
        .enumerate()
        .any(|(i, r)| roles.iter().skip(i + 1).any(|o| o == r))
    {
        fields.push(FieldErr::new("roles", "duplicate"));
    }
}

/// `expected.next()`; overflow is a bug or corrupt data, so `INTERNAL`.
fn next(expected: Version) -> Result<Version, Error> {
    expected
        .next()
        .map_err(|_| Error::new(ErrorCode::Internal, "party version overflow"))
}

fn validation(detail: &'static str, fields: Vec<FieldErr>) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.extend(fields);
    err
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "party not found")
}

fn stale() -> Error {
    Error::new(ErrorCode::VersionStale, "party version is stale")
}
