//! The import transaction (`postgres` feature): one `PgTx`, every write in the order of the module
//! doc, then the reconciliation inside the txn. Only a clean apply commits.
//!
//! The `Tx` port binds only `bigint`, `text` and `boolean` and reads one column, so the hash is
//! lowercase hex through `decode(.., 'hex')`, a NULL is `nullif(.., '')` or a `CASE` on a `Bool`,
//! rows come back as `json_build_object(..)::text`, and the row-key lists are one JSON array.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ledger::pg::PgLedger;
use toolaah_party::numbers_alias::normalize_alias;
use toolaah_ports::{Clock, Db, Error, ErrorCode, Ledger, NewEvent, Param, Source, Tx};
use toolaah_types::Version;

use super::args::Mode;
use super::config::ImportConfig;
use super::input::{Inputs, Rejection, content_hash, hex};
use super::report::{Report, RunResult};
use crate::import::{ImportSide, SheetBooking};

/// Txn deadline: the M27 worst case for up to 20k rows (04-lld/01-budgets-edge.md).
pub const TX_DEADLINE: Duration = Duration::from_secs(180);

const KEY_HASH_SQL: &str = "SELECT encode(content_sha256, 'hex') FROM sheet_import_row \
     WHERE entity = $1 AND row_key = $2";

const INSERT_KEY_SQL: &str = "INSERT INTO sheet_import_row (entity, row_key, content_sha256, \
     target_id) VALUES ($1, $2, decode($3, 'hex'), $4)";

const PARTY_BY_CODE_SQL: &str = "SELECT id FROM party WHERE code = $1";

const LEGAL_ENTITIES_SQL: &str = "SELECT coalesce(json_agg(json_build_object('id', id, \
     'gstin', gstin) ORDER BY id), '[]')::text FROM legal_entity WHERE name = $1";

const INSERT_LEGAL_ENTITY_SQL: &str =
    "INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id";

const ALIAS_OWNER_SQL: &str = "SELECT party_id FROM party_alias WHERE alias_norm = $1";

const INSERT_PARTY_SQL: &str = "INSERT INTO party (code, display_name, legal_entity_id, \
     tds_rate_bp) VALUES ($1, $2, $3, $4::int) RETURNING id";

const INSERT_ROLE_SQL: &str = "INSERT INTO party_role (party_id, role) VALUES ($1, $2)";

const INSERT_ALIAS_SQL: &str = "INSERT INTO party_alias (party_id, alias_norm) VALUES ($1, $2)";

const CONTACT_EXISTS_SQL: &str = "SELECT id FROM party_contact WHERE party_id = $1 AND number = $2";

const INSERT_CONTACT_SQL: &str = "INSERT INTO party_contact (party_id, number, nickname, \
     source_msg_id) VALUES ($1, $2, nullif($3, ''), 'import:' || $4) RETURNING id";

const INSERT_VAULT_SQL: &str = "INSERT INTO vault (name, delivery_method, active) \
     VALUES ($1, nullif($2, ''), $3) RETURNING id";

/// Parties with alias `$1` whose legal entity is named `$2`.
const PARTY_BY_ALIAS_SQL: &str = "SELECT coalesce(json_agg(json_build_object('id', p.id, \
     'code', p.code) ORDER BY p.id), '[]')::text FROM party_alias a \
     JOIN party p ON p.id = a.party_id JOIN legal_entity l ON l.id = p.legal_entity_id \
     WHERE a.alias_norm = $1 AND l.name = $2";

/// Parties with display name `$1` whose legal entity is named `$2`.
const PARTY_BY_NAME_SQL: &str = "SELECT coalesce(json_agg(json_build_object('id', p.id, \
     'code', p.code) ORDER BY p.id), '[]')::text FROM party p \
     JOIN legal_entity l ON l.id = p.legal_entity_id WHERE p.display_name = $1 AND l.name = $2";

const COMMODITY_SQL: &str = "SELECT coalesce(json_agg(json_build_object('id', c.id, \
     'code', c.code, 'to_gram', u.to_gram) ORDER BY c.id), '[]')::text FROM commodity c \
     JOIN unit u ON u.unit_code = c.base_unit WHERE lower(c.code) = lower($1) \
     OR lower(c.name) = lower($1)";

const TRADE_EXISTS_SQL: &str =
    "SELECT id FROM trade WHERE commodity_id = $1 AND side = $2 AND serial = $3::int";

/// ADR-052 ruling 1. `$2` is "the rate is present": `NORMAL` / `OPEN_PRICED` with
/// `mcx_paise` = rate and `premium_paise` = 0, else `INCOMPLETE` / `OPEN_UNPRICED` with both
/// NULL (FR-7). The `ref` placeholder is unique per row key until `SET_REF_SQL`.
const INSERT_TRADE_SQL: &str = "INSERT INTO trade (side, trade_type, pricing_type, \
     counterparty_id, commodity_id, qty, premium_paise, mcx_paise, tax_profile, price_state, \
     serial, ref, source, src_msg_id, trade_day) \
     VALUES ($1, CASE WHEN $2 THEN 'NORMAL' ELSE 'INCOMPLETE' END, 'FIXED_MCX', $3, $4, $5, \
     CASE WHEN $2 THEN 0::bigint END, CASE WHEN $2 THEN $6::bigint END, \
     jsonb_build_object('tds_rate_bp', (SELECT tds_rate_bp FROM party WHERE id = $3)), \
     CASE WHEN $2 THEN 'OPEN_PRICED' ELSE 'OPEN_UNPRICED' END, $7::int, \
     'T-tmp-import:' || $8, 'ui', 'import:' || $8, make_date($9::int, $10::int, $11::int)) \
     RETURNING id";

/// `T-` plus the id, zero-padded to 4 digits, as `toolaah-trade` `SET_REF_SQL`.
const SET_REF_SQL: &str = "UPDATE trade SET ref = 'T-' || lpad(id::text, greatest(length(id::text), 4), '0') \
     WHERE id = $1 RETURNING ref";

const AFTER_SQL: &str = "SELECT to_jsonb(t)::text FROM trade t WHERE t.id = $1";

const NOTE_EXISTS_SQL: &str = "SELECT id FROM sheet_old_excess_note WHERE row_key = $1";

const INSERT_NOTE_SQL: &str = "INSERT INTO sheet_old_excess_note (row_key, legal_entity, \
     commodity, note_text) VALUES ($1, $2, $3, $4) RETURNING id";

/// Import keys of entity `$1` among the JSON array of row keys `$2`.
const KEY_COUNT_SQL: &str = "SELECT count(*) FROM sheet_import_row WHERE entity = $1 \
     AND row_key IN (SELECT jsonb_array_elements_text($2::jsonb))";

/// Per (party_code, commodity): the trades the booking keys among `$1` point to, and their qty
/// in 1e-8 g.
const BOOKING_GROUPS_SQL: &str = "SELECT coalesce(json_agg(json_build_object('party_code', \
     g.party_code, 'commodity', g.commodity, 'rows', g.n, 'e8g', g.e8g::text)), '[]')::text \
     FROM (SELECT p.code AS party_code, c.code AS commodity, count(*) AS n, \
     sum(t.qty::numeric * u.to_gram) AS e8g FROM sheet_import_row k \
     JOIN trade t ON t.id = k.target_id JOIN party p ON p.id = t.counterparty_id \
     JOIN commodity c ON c.id = t.commodity_id JOIN unit u ON u.unit_code = c.base_unit \
     WHERE k.entity = 'booking' AND k.row_key IN (SELECT jsonb_array_elements_text($1::jsonb)) \
     GROUP BY p.code, c.code) g";

/// A database failure. The text is fixed: never a sqlx message, SQL text or connection string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbFailure(pub &'static str);

impl fmt::Display for DbFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// The fixed text for a port error, by its code only.
fn failure(e: &Error) -> DbFailure {
    DbFailure(match e.code {
        ErrorCode::Busy => "database unreachable or busy (BUSY)",
        ErrorCode::QuorumLost => "database standby quorum lost (QUORUM_LOST)",
        ErrorCode::Deadline => "database txn deadline passed (DEADLINE)",
        ErrorCode::Held => "database COMMIT outcome unknown (HELD); check before re-running",
        ErrorCode::RetryExhausted => "database deadlock or serialization failure",
        _ => "database error",
    })
}

const BAD_ROW: DbFailure = DbFailure("database returned an unexpected row");

/// The `PgDb` config for `cfg`: its URL and `standbys_needed`, deadline `TX_DEADLINE`.
pub fn db_config(cfg: &ImportConfig) -> DbConfig {
    let mut db = DbConfig::new(cfg.db_url());
    db.standbys_needed = cfg.standbys_needed;
    db.tx_deadline = TX_DEADLINE;
    db
}

/// Runs the import over `db` in one txn and returns the report (exit 0, 4 or 5), or a database
/// failure (exit 3). The txn commits only for a clean `Mode::Apply`.
pub async fn run(
    db: DbConfig,
    clock: Arc<dyn Clock>,
    inputs: &Inputs,
    mode: Mode,
) -> Result<Report, DbFailure> {
    let db = PgDb::new(db, clock.clone()).map_err(|_| DbFailure("database URL is not valid"))?;
    let tx = db.tx().await.map_err(|e| failure(&e))?;
    let mut run = Import {
        tx,
        inputs,
        report: Report::new(mode, inputs.files.clone()),
        keys: Vec::new(),
        trades: Vec::new(),
        rejected_rows: HashSet::new(),
    };
    for rej in [
        &inputs.parties.rejected,
        &inputs.contacts.rejected,
        &inputs.vaults.rejected,
        &inputs.bookings.rejected,
    ]
    .into_iter()
    .flatten()
    {
        run.report.rejected.push(rej.clone());
    }
    run.parties().await?;
    run.contacts().await?;
    run.vaults().await?;
    run.bookings().await?;
    run.notes().await?;
    run.write_keys().await?;
    run.events(&PgLedger::new(db.reads().clone()), clock.as_ref())
        .await?;
    run.reconcile().await?;
    let Import { tx, mut report, .. } = run;
    if mode == Mode::Apply && report.result() == RunResult::Ok {
        tx.commit().await.map_err(|e| failure(&e))?;
        report.committed = true;
    } else {
        // Dropping the txn rolls it back: nothing this run wrote stays.
        drop(tx);
    }
    Ok(report)
}

/// What an import key says about a row.
enum Prior {
    /// Not imported before.
    New,
    /// Imported before with the same content: skip.
    Same,
    /// Imported before with other content: reject.
    Changed,
}

/// A row-level rule broken in the DB stage.
type Bad = (&'static str, ErrorCode, &'static str);

struct Import<'a> {
    tx: Box<dyn Tx>,
    inputs: &'a Inputs,
    report: Report,
    /// `sheet_import_row` keys to write: entity, row key, hash, target id.
    keys: Vec<(&'static str, String, [u8; 32], i64)>,
    /// Trades this run created: id and row key.
    trades: Vec<(i64, String)>,
    /// Booking rows rejected in this stage (their notes are not imported).
    rejected_rows: HashSet<String>,
}

fn text(s: &str) -> Param {
    Param::Text(s.to_owned().into())
}

fn json(s: Option<String>) -> Result<Value, DbFailure> {
    s.and_then(|s| serde_json::from_str(&s).ok()).ok_or(BAD_ROW)
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn id_of(v: &Value) -> Result<i64, DbFailure> {
    v["id"].as_i64().ok_or(BAD_ROW)
}

fn side_text(side: ImportSide) -> &'static str {
    match side {
        ImportSide::Buy => "buy",
        ImportSide::Sell => "sell",
    }
}

impl Import<'_> {
    async fn exec(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, DbFailure> {
        self.tx.execute(sql, params).await.map_err(|e| failure(&e))
    }

    async fn int(&mut self, sql: &'static str, params: &[Param]) -> Result<Option<i64>, DbFailure> {
        self.tx
            .fetch_i64(sql, params)
            .await
            .map_err(|e| failure(&e))
    }

    async fn str(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<String>, DbFailure> {
        self.tx
            .fetch_text(sql, params)
            .await
            .map_err(|e| failure(&e))
    }

    async fn new_id(&mut self, sql: &'static str, params: &[Param]) -> Result<i64, DbFailure> {
        self.int(sql, params).await?.ok_or(BAD_ROW)
    }

    async fn prior(
        &mut self,
        entity: &str,
        key: &str,
        hash: &[u8; 32],
    ) -> Result<Prior, DbFailure> {
        Ok(
            match self.str(KEY_HASH_SQL, &[text(entity), text(key)]).await? {
                None => Prior::New,
                Some(h) if h == hex(hash) => Prior::Same,
                Some(_) => Prior::Changed,
            },
        )
    }

    fn reject(&mut self, entity: &str, record: usize, key: &str, (field, code, detail): Bad) {
        let file = self
            .inputs
            .files
            .iter()
            .find(|f| f.entity == entity)
            .map_or_else(String::new, |f| f.file.clone());
        self.report.rejected.push(Rejection {
            file,
            record,
            row_key: key.to_owned(),
            field: field.to_owned(),
            code,
            detail: detail.to_owned(),
        });
    }

    /// Step 1: legal entities and parties, with their roles and aliases (requirement 8).
    async fn parties(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        self.report.parties.source = inputs.parties.source as u64;
        for row in &inputs.parties.rows {
            match self.prior("party", &row.code, &row.hash).await? {
                Prior::Same => {
                    self.report.parties.skipped += 1;
                    continue;
                }
                Prior::Changed => {
                    self.reject("parties", row.record, &row.code, CHANGED);
                    continue;
                }
                Prior::New => {}
            }
            if let Err(bad) = self.party_checks(row).await? {
                self.reject("parties", row.record, &row.code, bad);
                continue;
            }
            let entities = json(
                self.str(LEGAL_ENTITIES_SQL, &[text(&row.legal_entity)])
                    .await?,
            )?;
            let le_id = match rows(&entities).first() {
                Some(le) => id_of(le)?,
                None => {
                    let id = self
                        .new_id(
                            INSERT_LEGAL_ENTITY_SQL,
                            &[text(&row.legal_entity), text(&row.gstin)],
                        )
                        .await?;
                    let hash = content_hash(&[&row.legal_entity, &row.gstin]);
                    self.keys
                        .push(("legal_entity", row.legal_entity.clone(), hash, id));
                    id
                }
            };
            let id = self
                .new_id(
                    INSERT_PARTY_SQL,
                    &[
                        text(&row.code),
                        text(&row.display_name),
                        Param::I64(le_id),
                        Param::I64(i64::from(row.tds_rate_bp)),
                    ],
                )
                .await?;
            self.exec(INSERT_ROLE_SQL, &[Param::I64(id), text(&row.role)])
                .await?;
            for alias in &row.aliases {
                self.exec(INSERT_ALIAS_SQL, &[Param::I64(id), text(alias)])
                    .await?;
            }
            self.keys.push(("party", row.code.clone(), row.hash, id));
            self.report.parties.created += 1;
        }
        Ok(())
    }

    /// The DB rules a new party row must pass before anything is written for it.
    async fn party_checks(
        &mut self,
        row: &super::input::PartyRow,
    ) -> Result<Result<(), Bad>, DbFailure> {
        if self
            .int(PARTY_BY_CODE_SQL, &[text(&row.code)])
            .await?
            .is_some()
        {
            return Ok(Err((
                "party_code",
                ErrorCode::DuplicateHeld,
                "party_code is already in the database; nothing is merged",
            )));
        }
        let entities = json(
            self.str(LEGAL_ENTITIES_SQL, &[text(&row.legal_entity)])
                .await?,
        )?;
        match rows(&entities) {
            [] => {}
            [le] if le["gstin"].as_str() == Some(row.gstin.as_str()) => {}
            [_] => {
                return Ok(Err((
                    "gstin",
                    ErrorCode::Validation,
                    "the legal_entity exists with a different gstin",
                )));
            }
            _ => {
                return Ok(Err((
                    "legal_entity",
                    ErrorCode::Ambiguous,
                    "more than one legal_entity has this name",
                )));
            }
        }
        for alias in &row.aliases {
            if self.int(ALIAS_OWNER_SQL, &[text(alias)]).await?.is_some() {
                return Ok(Err((
                    "aliases",
                    ErrorCode::DuplicateHeld,
                    "an alias belongs to another party",
                )));
            }
        }
        Ok(Ok(()))
    }

    /// Step 2: contacts (requirement 9). `party_send_switch` is never written.
    async fn contacts(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        self.report.contacts.source = inputs.contacts.source as u64;
        for row in &inputs.contacts.rows {
            match self.prior("contact", &row.key, &row.hash).await? {
                Prior::Same => {
                    self.report.contacts.skipped += 1;
                    continue;
                }
                Prior::Changed => {
                    self.reject("contacts", row.record, &row.key, CHANGED);
                    continue;
                }
                Prior::New => {}
            }
            let Some(party) = self
                .int(PARTY_BY_CODE_SQL, &[text(&row.party_code)])
                .await?
            else {
                let bad = (
                    "party_code",
                    ErrorCode::NotFound,
                    "no party has this party_code",
                );
                self.reject("contacts", row.record, &row.key, bad);
                continue;
            };
            let exists = self
                .int(CONTACT_EXISTS_SQL, &[Param::I64(party), text(&row.number)])
                .await?;
            if exists.is_some() {
                let bad = (
                    "number",
                    ErrorCode::DuplicateHeld,
                    "the party already has this number",
                );
                self.reject("contacts", row.record, &row.key, bad);
                continue;
            }
            let id = self
                .new_id(
                    INSERT_CONTACT_SQL,
                    &[
                        Param::I64(party),
                        text(&row.number),
                        text(&row.nickname),
                        text(&row.key),
                    ],
                )
                .await?;
            self.keys.push(("contact", row.key.clone(), row.hash, id));
            self.report.contacts.created += 1;
        }
        Ok(())
    }

    /// Step 3: vaults (requirement 10); no template rows.
    async fn vaults(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        self.report.vaults.source = inputs.vaults.source as u64;
        for row in &inputs.vaults.rows {
            match self.prior("vault", &row.name, &row.hash).await? {
                Prior::Same => {
                    self.report.vaults.skipped += 1;
                    continue;
                }
                Prior::Changed => {
                    self.reject("vaults", row.record, &row.name, CHANGED);
                    continue;
                }
                Prior::New => {}
            }
            let id = self
                .new_id(
                    INSERT_VAULT_SQL,
                    &[
                        text(&row.name),
                        text(&row.delivery_method),
                        Param::Bool(row.active),
                    ],
                )
                .await?;
            self.keys.push(("vault", row.name.clone(), row.hash, id));
            self.report.vaults.created += 1;
        }
        Ok(())
    }

    /// The one party a booking names (by alias, else by display name) within its legal entity.
    async fn booking_party(
        &mut self,
        b: &SheetBooking,
    ) -> Result<Result<(i64, String), Bad>, DbFailure> {
        let le = text(&b.legal_entity);
        let mut found = json(
            self.str(
                PARTY_BY_ALIAS_SQL,
                &[text(&normalize_alias(&b.party)), le.clone()],
            )
            .await?,
        )?;
        if rows(&found).is_empty() {
            found = json(self.str(PARTY_BY_NAME_SQL, &[text(&b.party), le]).await?)?;
        }
        Ok(match rows(&found) {
            [p] => Ok((id_of(p)?, p["code"].as_str().ok_or(BAD_ROW)?.to_owned())),
            [] => Err((
                "party",
                ErrorCode::NotFound,
                "no party of this legal_entity matches the party",
            )),
            _ => Err((
                "party",
                ErrorCode::Ambiguous,
                "more than one party of this legal_entity matches the party",
            )),
        })
    }

    /// The commodity a booking names, by code or name (any case): id, code and `unit.to_gram`.
    async fn booking_commodity(
        &mut self,
        b: &SheetBooking,
    ) -> Result<Result<(i64, String, i64), Bad>, DbFailure> {
        let found = json(self.str(COMMODITY_SQL, &[text(&b.commodity)]).await?)?;
        Ok(match rows(&found) {
            [c] => Ok((
                id_of(c)?,
                c["code"].as_str().ok_or(BAD_ROW)?.to_owned(),
                c["to_gram"].as_i64().ok_or(BAD_ROW)?,
            )),
            [] => Err(("commodity", ErrorCode::NotFound, "no commodity matches")),
            _ => Err((
                "commodity",
                ErrorCode::Ambiguous,
                "more than one commodity matches",
            )),
        })
    }

    /// Step 4: bookings as trades (requirements 11 and 12).
    async fn bookings(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        self.report.bookings.source = inputs.bookings.source as u64;
        for row in &inputs.bookings.rows {
            let Some(b) = &row.booking else { continue };
            if let Err(bad) = self.booking(row.row_key.as_str(), &row.hash, b).await? {
                self.reject("bookings", row.record, &row.row_key, bad);
                self.rejected_rows.insert(row.row_key.clone());
            }
        }
        Ok(())
    }

    async fn booking(
        &mut self,
        row_key: &str,
        hash: &[u8; 32],
        b: &SheetBooking,
    ) -> Result<Result<(), Bad>, DbFailure> {
        let prior = self.prior("booking", row_key, hash).await?;
        if let Prior::Changed = prior {
            return Ok(Err(CHANGED));
        }
        let (party, party_code) = match self.booking_party(b).await? {
            Ok(p) => p,
            Err(bad) => return Ok(Err(bad)),
        };
        let (commodity, commodity_code, to_gram) = match self.booking_commodity(b).await? {
            Ok(c) => c,
            Err(bad) => return Ok(Err(bad)),
        };
        if let Prior::New = prior {
            let side = side_text(b.side);
            let exists = self
                .int(
                    TRADE_EXISTS_SQL,
                    &[
                        Param::I64(commodity),
                        text(side),
                        Param::I64(i64::from(b.serial)),
                    ],
                )
                .await?;
            if exists.is_some() {
                return Ok(Err((
                    "booking_ref",
                    ErrorCode::DuplicateHeld,
                    "a trade with this serial, commodity and side exists",
                )));
            }
            let day = b.trade_day;
            let id = self
                .new_id(
                    INSERT_TRADE_SQL,
                    &[
                        text(side),
                        Param::Bool(b.rate.is_some()),
                        Param::I64(party),
                        Param::I64(commodity),
                        Param::I64(b.qty.e4()),
                        Param::I64(b.rate.map_or(0, |r| r.paise())),
                        Param::I64(i64::from(b.serial)),
                        text(row_key),
                        Param::I64(i64::from(day.year)),
                        Param::I64(i64::from(day.month)),
                        Param::I64(i64::from(day.day)),
                    ],
                )
                .await?;
            self.str(SET_REF_SQL, &[Param::I64(id)])
                .await?
                .ok_or(BAD_ROW)?;
            self.keys.push(("booking", row_key.to_owned(), *hash, id));
            self.trades.push((id, row_key.to_owned()));
            self.report.bookings.created += 1;
        } else {
            self.report.bookings.skipped += 1;
        }
        let group = self
            .report
            .by_party_commodity
            .entry((party_code, commodity_code))
            .or_default();
        group.source_rows += 1;
        group.source_e8g += i128::from(b.qty.e4()) * i128::from(to_gram);
        Ok(Ok(()))
    }

    /// Step 5: FR-87 old-excess notes, `cleared = false`, no quantity or money.
    async fn notes(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        self.report.old_excess.source = inputs.note_keys.len() as u64;
        for row in &inputs.bookings.rows {
            let Some(note) = &row.note else { continue };
            if self.rejected_rows.contains(&row.row_key) {
                continue;
            }
            match self.prior("old_excess", &row.row_key, &row.hash).await? {
                Prior::Same => {
                    self.report.old_excess.skipped += 1;
                    continue;
                }
                Prior::Changed => {
                    self.reject("bookings", row.record, &row.row_key, CHANGED);
                    continue;
                }
                Prior::New => {}
            }
            if self
                .int(NOTE_EXISTS_SQL, &[text(&row.row_key)])
                .await?
                .is_some()
            {
                let bad = (
                    "old_excess",
                    ErrorCode::DuplicateHeld,
                    "a note with this row_key exists",
                );
                self.reject("bookings", row.record, &row.row_key, bad);
                continue;
            }
            let id = self
                .new_id(
                    INSERT_NOTE_SQL,
                    &[
                        text(&note.row_key),
                        text(&note.legal_entity),
                        text(&note.commodity),
                        text(&note.text),
                    ],
                )
                .await?;
            self.keys
                .push(("old_excess", row.row_key.clone(), row.hash, id));
            self.report.old_excess.created += 1;
        }
        Ok(())
    }

    /// Step 6: the `sheet_import_row` keys.
    async fn write_keys(&mut self) -> Result<(), DbFailure> {
        for (entity, key, hash, id) in std::mem::take(&mut self.keys) {
            self.exec(
                INSERT_KEY_SQL,
                &[text(entity), text(&key), text(&hex(&hash)), Param::I64(id)],
            )
            .await?;
        }
        Ok(())
    }

    /// Step 7: one `trade.import` event per created trade, last (`ledger_head` last, ADR-003).
    async fn events(&mut self, ledger: &PgLedger, clock: &dyn Clock) -> Result<(), DbFailure> {
        for (id, row_key) in std::mem::take(&mut self.trades) {
            let after = self
                .str(AFTER_SQL, &[Param::I64(id)])
                .await?
                .ok_or(BAD_ROW)?;
            let mut event = NewEvent::new(
                clock.now_utc(),
                "sheet_import",
                Source::System,
                "trade.import",
                "trade",
                id.to_string(),
                Version::new(1),
            );
            event.after = Some(after);
            event.msg_id = Some(format!("import:{row_key}"));
            ledger
                .append(&mut self.tx, event)
                .await
                .map_err(|e| failure(&e))?;
        }
        Ok(())
    }

    /// Step 8: DB counts and booking totals inside the txn, then the comparison.
    async fn reconcile(&mut self) -> Result<(), DbFailure> {
        let inputs = self.inputs;
        for (entity, keys) in [
            ("party", &inputs.parties.keys),
            ("contact", &inputs.contacts.keys),
            ("vault", &inputs.vaults.keys),
            ("booking", &inputs.bookings.keys),
            ("old_excess", &inputs.note_keys),
        ] {
            let list = serde_json::to_string(keys).map_err(|_| BAD_ROW)?;
            let n = self
                .int(KEY_COUNT_SQL, &[text(entity), text(&list)])
                .await?
                .ok_or(BAD_ROW)?;
            let n = u64::try_from(n).map_err(|_| BAD_ROW)?;
            let counts = match entity {
                "party" => &mut self.report.parties,
                "contact" => &mut self.report.contacts,
                "vault" => &mut self.report.vaults,
                "booking" => &mut self.report.bookings,
                _ => &mut self.report.old_excess,
            };
            counts.db = n;
        }
        let list = serde_json::to_string(&inputs.bookings.keys).map_err(|_| BAD_ROW)?;
        let groups = json(self.str(BOOKING_GROUPS_SQL, &[text(&list)]).await?)?;
        for g in rows(&groups) {
            let party = g["party_code"].as_str().ok_or(BAD_ROW)?.to_owned();
            let commodity = g["commodity"].as_str().ok_or(BAD_ROW)?.to_owned();
            let n = g["rows"].as_u64().ok_or(BAD_ROW)?;
            let e8g: i128 = g["e8g"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .ok_or(BAD_ROW)?;
            let group = self
                .report
                .by_party_commodity
                .entry((party, commodity))
                .or_default();
            group.db_rows = n;
            group.db_e8g = e8g;
        }
        self.report.reconcile();
        Ok(())
    }
}

/// The same row key was imported before with other content.
const CHANGED: Bad = (
    "row_key",
    ErrorCode::DuplicateHeld,
    "row_key was imported before with different content; nothing is changed",
);

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use toolaah_clock::{FakeClock, UtcTime};

    use super::*;

    #[test]
    fn failures_are_fixed_text() {
        let e = Error::new(ErrorCode::Internal, "db: secret-host password=S3ntinel");
        assert_eq!(failure(&e).to_string(), "database error");
        let e = Error::new(ErrorCode::Busy, "S3ntinel");
        assert!(!failure(&e).to_string().contains("S3ntinel"));
    }

    #[tokio::test]
    async fn unreachable_database_is_a_fixed_failure() {
        // Port 1 on loopback: nothing listens, so the acquire times out as BUSY.
        let mut cfg = DbConfig::new("postgres://toolaah_app:S3ntinel@127.0.0.1:1/none");
        cfg.standbys_needed = 0;
        cfg.tx_deadline = TX_DEADLINE;
        let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(UtcTime::from_unix_micros(0)));
        let err = run(cfg, clock, &Inputs::default(), Mode::DryRun)
            .await
            .unwrap_err();
        let shown = format!("{err} {err:?}");
        assert!(!shown.contains("S3ntinel"), "{shown}");
        assert_eq!(err, DbFailure("database unreachable or busy (BUSY)"));
    }
}
