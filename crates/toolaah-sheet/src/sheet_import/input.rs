//! The four input files (ADR-052 ruling 3): read with the shared `csv` reader, columns found by
//! header name, cells trimmed, each row parsed and hashed. A bad row is a [`Rejection`]; a file
//! that cannot be read, has no header, misses a column or holds an oversize record is an error.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};
use toolaah_party::numbers_alias::{normalize_alias, normalize_number};
use toolaah_ports::ErrorCode;

use super::args::InputFiles;
use super::report::InputFile;
use crate::csv;
use crate::import::{self, OldExcessNote, SheetBooking, SheetRow};

/// `parties.csv` columns.
pub const PARTY_COLUMNS: [&str; 7] = [
    "party_code",
    "display_name",
    "legal_entity",
    "gstin",
    "role",
    "aliases",
    "tds_rate_bp",
];
/// `contacts.csv` columns.
pub const CONTACT_COLUMNS: [&str; 3] = ["party_code", "number", "nickname"];
/// `vaults.csv` columns.
pub const VAULT_COLUMNS: [&str; 3] = ["name", "delivery_method", "active"];
/// The bookings export columns (`packaging/IMPORT.md`), named as the `SheetRow` fields.
pub const BOOKING_COLUMNS: [&str; 10] = [
    "row_key",
    "booking_ref",
    "legal_entity",
    "party",
    "commodity",
    "side",
    "qty",
    "rate",
    "date",
    "old_excess",
];

/// `tds_rate_bp` when the cell is blank (`contracts/sql/0002_party.sql` default).
const TDS_DEFAULT: i32 = 10;

/// One rejected row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejection {
    /// The input file name.
    pub file: String,
    /// The record number in the file (the header is record 1).
    pub record: usize,
    /// The row key, or empty when the row has none.
    pub row_key: String,
    /// The column at fault, or `row` for the whole row.
    pub field: String,
    /// The error code.
    pub code: ErrorCode,
    /// The rule broken; never a cell value.
    pub detail: String,
}

/// One input file: its name, SHA-256 and records, each with its cells in the column order the
/// parser asked for.
#[derive(Clone, Debug)]
pub struct Table {
    /// The file name (no directory).
    pub file: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
    /// Cells in the header.
    pub width: usize,
    /// Data records.
    pub records: Vec<Record>,
}

/// One data record.
#[derive(Clone, Debug)]
pub struct Record {
    /// Record number (the header is 1).
    pub number: usize,
    /// Cells the record has.
    pub width: usize,
    /// The trimmed cells, in the parser's column order (empty when the record lacks the cell).
    pub cells: Vec<String>,
}

impl Table {
    /// Reads `path`, finding each of `columns` in the header.
    pub fn read(path: &Path, columns: &[&str]) -> Result<Table, String> {
        let shown = path.display();
        let bytes = fs::read(path).map_err(|e| format!("cannot read input {shown}: {e}"))?;
        let sha256 = hex(&Sha256::digest(&bytes));
        let mut input = bytes.as_slice();
        let (mut text, mut cells) = (String::new(), Vec::new());
        let err = |e: csv::CsvError| format!("input {shown}: {e}");
        if !csv::read_record(&mut input, &mut text, &mut cells, 1).map_err(err)? {
            return Err(format!("input {shown} is empty: expected a header row"));
        }
        let mut at = Vec::with_capacity(columns.len());
        for name in columns {
            at.push(
                csv::column(&cells, name)
                    .ok_or_else(|| format!("input {shown}: header has no `{name}` column"))?,
            );
        }
        let width = cells.len();
        let mut records = Vec::new();
        let mut number = 2;
        while csv::read_record(&mut input, &mut text, &mut cells, number).map_err(err)? {
            records.push(Record {
                number,
                width: cells.len(),
                cells: at
                    .iter()
                    .map(|&i| cells.get(i).map_or("", |c| c.trim()).to_owned())
                    .collect(),
            });
            number += 1;
        }
        Ok(Table {
            file: path
                .file_name()
                .map_or_else(|| shown.to_string(), |n| n.to_string_lossy().into_owned()),
            sha256,
            width,
            records,
        })
    }

    fn reject(
        &self,
        record: &Record,
        key: &str,
        field: &str,
        code: ErrorCode,
        detail: &str,
    ) -> Rejection {
        Rejection {
            file: self.file.clone(),
            record: record.number,
            row_key: key.to_owned(),
            field: field.to_owned(),
            code,
            detail: detail.to_owned(),
        }
    }

    /// The whole-row rejection for a record with the wrong number of cells.
    fn width_check(&self, record: &Record, key: &str) -> Result<(), Rejection> {
        if record.width == self.width {
            return Ok(());
        }
        let detail = format!("row has {} cells, header has {}", record.width, self.width);
        Err(self.reject(record, key, "row", ErrorCode::Validation, &detail))
    }
}

/// The parsed rows of one input, the rejected ones and every row key the input names.
#[derive(Clone, Debug)]
pub struct Parsed<T> {
    /// Rows that passed every file-level rule, in file order.
    pub rows: Vec<T>,
    /// Rows rejected by a file-level rule.
    pub rejected: Vec<Rejection>,
    /// Every non-empty row key in the input (for bookings: rows with a `booking_ref`).
    pub keys: Vec<String>,
    /// Source rows (for bookings: rows with a `booking_ref`).
    pub source: usize,
}

impl<T> Default for Parsed<T> {
    fn default() -> Parsed<T> {
        Parsed {
            rows: Vec::new(),
            rejected: Vec::new(),
            keys: Vec::new(),
            source: 0,
        }
    }
}

/// A `parties.csv` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyRow {
    /// Record number.
    pub record: usize,
    /// `party_code`, the row key.
    pub code: String,
    /// `display_name`.
    pub display_name: String,
    /// `legal_entity` name.
    pub legal_entity: String,
    /// `gstin`.
    pub gstin: String,
    /// `client` or `supplier`.
    pub role: String,
    /// `normalize_alias` of each alias, without blanks or repeats.
    pub aliases: Vec<String>,
    /// `tds_rate_bp`.
    pub tds_rate_bp: i32,
    /// Content hash of the row.
    pub hash: [u8; 32],
}

/// A `contacts.csv` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactRow {
    /// Record number.
    pub record: usize,
    /// `<party_code>|<normalized number>`.
    pub key: String,
    /// `party_code`.
    pub party_code: String,
    /// `normalize_number(number)`.
    pub number: String,
    /// `nickname`; empty is NULL.
    pub nickname: String,
    /// Content hash of the row (with the normalized number).
    pub hash: [u8; 32],
}

/// A `vaults.csv` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultRow {
    /// Record number.
    pub record: usize,
    /// `name`, the row key.
    pub name: String,
    /// `email`, `whatsapp` or `manual`; empty is NULL.
    pub delivery_method: String,
    /// `active`.
    pub active: bool,
    /// Content hash of the row.
    pub hash: [u8; 32],
}

/// A bookings export row: a booking, an old-excess note, or both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookingRow {
    /// Record number.
    pub record: usize,
    /// `row_key`.
    pub row_key: String,
    /// The booking, when the row has a `booking_ref`.
    pub booking: Option<SheetBooking>,
    /// The note, when the row has `old_excess`.
    pub note: Option<OldExcessNote>,
    /// Content hash of the row.
    pub hash: [u8; 32],
}

/// Every given input, parsed.
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    /// The files read, for the report header.
    pub files: Vec<InputFile>,
    /// `parties.csv`.
    pub parties: Parsed<PartyRow>,
    /// `contacts.csv`.
    pub contacts: Parsed<ContactRow>,
    /// `vaults.csv`.
    pub vaults: Parsed<VaultRow>,
    /// The bookings export (bookings).
    pub bookings: Parsed<BookingRow>,
    /// Row keys of the export rows with `old_excess`.
    pub note_keys: Vec<String>,
}

/// Reads and parses every given file.
pub fn load_inputs(files: &InputFiles) -> Result<Inputs, String> {
    let mut inputs = Inputs::default();
    let mut add = |entity: &'static str, table: &Table| {
        inputs.files.push(InputFile {
            entity,
            file: table.file.clone(),
            sha256: table.sha256.clone(),
        });
    };
    let parties = files
        .parties
        .as_deref()
        .map(|p| Table::read(p, &PARTY_COLUMNS))
        .transpose()?;
    let contacts = files
        .contacts
        .as_deref()
        .map(|p| Table::read(p, &CONTACT_COLUMNS))
        .transpose()?;
    let vaults = files
        .vaults
        .as_deref()
        .map(|p| Table::read(p, &VAULT_COLUMNS))
        .transpose()?;
    let bookings = files
        .bookings
        .as_deref()
        .map(|p| Table::read(p, &BOOKING_COLUMNS))
        .transpose()?;
    for (entity, table) in [
        ("parties", &parties),
        ("contacts", &contacts),
        ("vaults", &vaults),
        ("bookings", &bookings),
    ] {
        if let Some(t) = table {
            add(entity, t);
        }
    }
    if let Some(t) = &parties {
        inputs.parties = parse_parties(t);
    }
    if let Some(t) = &contacts {
        inputs.contacts = parse_contacts(t);
    }
    if let Some(t) = &vaults {
        inputs.vaults = parse_vaults(t);
    }
    if let Some(t) = &bookings {
        (inputs.bookings, inputs.note_keys) = parse_bookings(t);
    }
    Ok(inputs)
}

/// SHA-256 over `cells` in order, each as its byte length (u64, big-endian) then its bytes.
pub fn content_hash(cells: &[&str]) -> [u8; 32] {
    let mut h = Sha256::new();
    for cell in cells {
        h.update((cell.len() as u64).to_be_bytes());
        h.update(cell.as_bytes());
    }
    h.finalize().into()
}

/// Lowercase hex.
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn cell(record: &Record, i: usize) -> &str {
    record.cells.get(i).map_or("", String::as_str)
}

fn cells(record: &Record) -> Vec<&str> {
    record.cells.iter().map(String::as_str).collect()
}

/// `parties.csv` (requirement 8). Two rows naming one legal entity with two GSTINs are both
/// rejected.
pub fn parse_parties(t: &Table) -> Parsed<PartyRow> {
    let mut out = Parsed::default();
    let mut seen = HashSet::new();
    for r in &t.records {
        let code = cell(r, 0);
        out.source += 1;
        if !code.is_empty() {
            out.keys.push(code.to_owned());
        }
        let bad = |field: &str, ec: ErrorCode, detail: &str| t.reject(r, code, field, ec, detail);
        let row = (|| {
            t.width_check(r, code)?;
            for (i, name) in PARTY_COLUMNS.iter().enumerate().take(4) {
                if cell(r, i).is_empty() {
                    return Err(bad(name, ErrorCode::Validation, "must not be empty"));
                }
            }
            if !seen.insert(code.to_owned()) {
                return Err(bad(
                    "party_code",
                    ErrorCode::DuplicateHeld,
                    "repeats an earlier row",
                ));
            }
            let role = cell(r, 4);
            if role != "client" && role != "supplier" {
                return Err(bad(
                    "role",
                    ErrorCode::Validation,
                    "must be client or supplier",
                ));
            }
            let tds_rate_bp = match cell(r, 6) {
                "" => TDS_DEFAULT,
                v if v.bytes().all(|b| b.is_ascii_digit()) => v
                    .parse()
                    .map_err(|_| bad("tds_rate_bp", ErrorCode::Validation, "out of range"))?,
                _ => {
                    return Err(bad(
                        "tds_rate_bp",
                        ErrorCode::Validation,
                        "must be blank or a non-negative whole number",
                    ));
                }
            };
            let mut aliases: Vec<String> = Vec::new();
            for alias in cell(r, 5).split('|').map(normalize_alias) {
                if !alias.is_empty() && !aliases.contains(&alias) {
                    aliases.push(alias);
                }
            }
            Ok(PartyRow {
                record: r.number,
                code: code.to_owned(),
                display_name: cell(r, 1).to_owned(),
                legal_entity: cell(r, 2).to_owned(),
                gstin: cell(r, 3).to_owned(),
                role: role.to_owned(),
                aliases,
                tds_rate_bp,
                hash: content_hash(&cells(r)),
            })
        })();
        match row {
            Ok(row) => out.rows.push(row),
            Err(rej) => out.rejected.push(rej),
        }
    }
    let mut gstins: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for row in &out.rows {
        gstins
            .entry(row.legal_entity.as_str())
            .or_default()
            .insert(row.gstin.as_str());
    }
    let split: HashSet<String> = gstins
        .into_iter()
        .filter(|(_, g)| g.len() > 1)
        .map(|(name, _)| name.to_owned())
        .collect();
    let (rows, conflicted): (Vec<_>, Vec<_>) = std::mem::take(&mut out.rows)
        .into_iter()
        .partition(|row| !split.contains(&row.legal_entity));
    out.rows = rows;
    for row in conflicted {
        out.rejected.push(Rejection {
            file: t.file.clone(),
            record: row.record,
            row_key: row.code,
            field: "gstin".to_owned(),
            code: ErrorCode::Ambiguous,
            detail: "another row gives this legal_entity a different gstin".to_owned(),
        });
    }
    out.rejected.sort_by_key(|r| r.record);
    out
}

/// `contacts.csv` (requirement 9).
pub fn parse_contacts(t: &Table) -> Parsed<ContactRow> {
    let mut out = Parsed::default();
    let mut seen = HashSet::new();
    for r in &t.records {
        out.source += 1;
        let party_code = cell(r, 0);
        let number = normalize_number(cell(r, 1));
        let key = match &number {
            Some(n) if !party_code.is_empty() => format!("{party_code}|{n}"),
            _ => String::new(),
        };
        if !key.is_empty() {
            out.keys.push(key.clone());
        }
        let bad =
            |field: &str, code: ErrorCode, detail: &str| t.reject(r, &key, field, code, detail);
        let row = (|| {
            t.width_check(r, &key)?;
            if party_code.is_empty() {
                return Err(bad(
                    "party_code",
                    ErrorCode::Validation,
                    "must not be empty",
                ));
            }
            if cell(r, 1).is_empty() {
                return Err(bad("number", ErrorCode::Validation, "must not be empty"));
            }
            let Some(number) = number.clone() else {
                return Err(bad(
                    "number",
                    ErrorCode::Validation,
                    "must be 8 to 15 digits",
                ));
            };
            if !seen.insert(key.clone()) {
                return Err(bad(
                    "number",
                    ErrorCode::DuplicateHeld,
                    "repeats an earlier row",
                ));
            }
            let nickname = cell(r, 2);
            Ok(ContactRow {
                record: r.number,
                key: key.clone(),
                party_code: party_code.to_owned(),
                hash: content_hash(&[party_code, &number, nickname]),
                number,
                nickname: nickname.to_owned(),
            })
        })();
        match row {
            Ok(row) => out.rows.push(row),
            Err(rej) => out.rejected.push(rej),
        }
    }
    out
}

/// `vaults.csv` (requirement 10).
pub fn parse_vaults(t: &Table) -> Parsed<VaultRow> {
    let mut out = Parsed::default();
    let mut seen = HashSet::new();
    for r in &t.records {
        out.source += 1;
        let name = cell(r, 0);
        if !name.is_empty() {
            out.keys.push(name.to_owned());
        }
        let bad =
            |field: &str, code: ErrorCode, detail: &str| t.reject(r, name, field, code, detail);
        let row = (|| {
            t.width_check(r, name)?;
            if name.is_empty() {
                return Err(bad("name", ErrorCode::Validation, "must not be empty"));
            }
            if !seen.insert(name.to_owned()) {
                return Err(bad(
                    "name",
                    ErrorCode::DuplicateHeld,
                    "repeats an earlier row",
                ));
            }
            let method = cell(r, 1);
            if !matches!(method, "" | "email" | "whatsapp" | "manual") {
                return Err(bad(
                    "delivery_method",
                    ErrorCode::Validation,
                    "must be email, whatsapp, manual or blank",
                ));
            }
            let active = match cell(r, 2) {
                "" | "true" => true,
                "false" => false,
                _ => {
                    return Err(bad(
                        "active",
                        ErrorCode::Validation,
                        "must be true, false or blank",
                    ));
                }
            };
            Ok(VaultRow {
                record: r.number,
                name: name.to_owned(),
                delivery_method: method.to_owned(),
                active,
                hash: content_hash(&cells(r)),
            })
        })();
        match row {
            Ok(row) => out.rows.push(row),
            Err(rej) => out.rejected.push(rej),
        }
    }
    out
}

/// The bookings export (requirements 11 and 14), through `import::parse_booking`. Returns the
/// bookings and the row keys of the rows with old excess.
pub fn parse_bookings(t: &Table) -> (Parsed<BookingRow>, Vec<String>) {
    let mut out = Parsed::default();
    let mut note_keys = Vec::new();
    let mut seen = HashSet::new();
    for r in &t.records {
        let row_key = cell(r, 0);
        if !cell(r, 1).is_empty() {
            out.source += 1;
            if !row_key.is_empty() {
                out.keys.push(row_key.to_owned());
            }
        }
        if !cell(r, 9).is_empty() && !row_key.is_empty() {
            note_keys.push(row_key.to_owned());
        }
        let bad =
            |field: &str, code: ErrorCode, detail: &str| t.reject(r, row_key, field, code, detail);
        let row = (|| {
            t.width_check(r, row_key)?;
            let sheet = SheetRow {
                row_key: cell(r, 0).to_owned(),
                booking_ref: cell(r, 1).to_owned(),
                legal_entity: cell(r, 2).to_owned(),
                party: cell(r, 3).to_owned(),
                commodity: cell(r, 4).to_owned(),
                side: cell(r, 5).to_owned(),
                qty: cell(r, 6).to_owned(),
                rate: cell(r, 7).to_owned(),
                date: cell(r, 8).to_owned(),
                old_excess: cell(r, 9).to_owned(),
            };
            let (booking, note) = import::parse_booking(&sheet)
                .map_err(|e| bad(e.field, ErrorCode::Validation, e.rule))?;
            if !seen.insert(row_key.to_owned()) {
                return Err(bad(
                    "row_key",
                    ErrorCode::DuplicateHeld,
                    "repeats an earlier row",
                ));
            }
            Ok(BookingRow {
                record: r.number,
                row_key: row_key.to_owned(),
                booking,
                note,
                hash: content_hash(&cells(r)),
            })
        })();
        match row {
            Ok(row) => out.rows.push(row),
            Err(rej) => out.rejected.push(rej),
        }
    }
    (out, note_keys)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::import::ImportSide;

    fn table(columns: &[&str], text: &str) -> Table {
        let dir = std::env::temp_dir().join(format!("cr208-input-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("t{}.csv", content_hash(&[text])[0]));
        fs::write(&path, text).unwrap();
        Table::read(&path, columns).unwrap()
    }

    fn fields(rejected: &[Rejection]) -> Vec<(String, String, u16)> {
        rejected
            .iter()
            .map(|r| (r.row_key.clone(), r.field.clone(), r.code.num()))
            .collect()
    }

    #[test]
    fn parties_accept_and_reject() {
        let t = table(
            &PARTY_COLUMNS,
            "\u{feff}party_code, display_name ,legal_entity,gstin,role,aliases,tds_rate_bp\r\n\
             P1 , Example Party A ,Example Ltd,27AAAAA0000A1Z5,client,\"Ex  A|ex a| \",\r\n\
             P2,Example Party B,Example Ltd,27AAAAA0000A1Z5,supplier,,25\r\n\
             P3,,Example Ltd,27AAAAA0000A1Z5,client,,\r\n\
             P4,Example Party D,Example Ltd,27AAAAA0000A1Z5,buyer,,\r\n\
             P5,Example Party E,Example Ltd,27AAAAA0000A1Z5,client,,-1\r\n\
             P1,Example Party F,Example Ltd,27AAAAA0000A1Z5,client,,\r\n\
             P7,Example Party G,Example Ltd\r\n\
             P8,Example Party H,Example Two Ltd,27BBBBB0000B1Z5,client,,\r\n\
             P9,Example Party I,Example Two Ltd,27CCCCC0000C1Z5,client,,\r\n",
        );
        let p = parse_parties(&t);
        assert_eq!(p.source, 9);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.rows[0].code, "P1");
        assert_eq!(p.rows[0].display_name, "Example Party A");
        assert_eq!(p.rows[0].aliases, vec!["ex a".to_owned()]);
        assert_eq!(p.rows[0].tds_rate_bp, 10);
        assert_eq!(p.rows[1].tds_rate_bp, 25);
        assert_eq!(
            fields(&p.rejected),
            vec![
                ("P3".into(), "display_name".into(), 1001),
                ("P4".into(), "role".into(), 1001),
                ("P5".into(), "tds_rate_bp".into(), 1001),
                ("P1".into(), "party_code".into(), 2002),
                ("P7".into(), "row".into(), 1001),
                ("P8".into(), "gstin".into(), 1002),
                ("P9".into(), "gstin".into(), 1002),
            ]
        );
        assert_eq!(t.records[0].number, 2);
    }

    #[test]
    fn parties_blank_code_or_gstin_rejected() {
        let t = table(
            &PARTY_COLUMNS,
            "party_code,display_name,legal_entity,gstin,role,aliases,tds_rate_bp\n\
             ,Example Party A,Example Ltd,27AAAAA0000A1Z5,client,,\n\
             P2,Example Party B,Example Ltd,,client,,\n",
        );
        let p = parse_parties(&t);
        assert!(p.rows.is_empty());
        assert_eq!(
            fields(&p.rejected),
            vec![
                (String::new(), "party_code".into(), 1001),
                ("P2".into(), "gstin".into(), 1001)
            ]
        );
    }

    #[test]
    fn contacts_accept_and_reject() {
        let t = table(
            &CONTACT_COLUMNS,
            "nickname,party_code,number\n\
             Desk,P1,+91 98000-000 01\n\
             ,P1,919800000002\n\
             x,P1,12ab\n\
             y,,919800000003\n\
             z,P1,91980000 0001\n",
        );
        let c = parse_contacts(&t);
        assert_eq!(c.rows.len(), 2);
        assert_eq!(c.rows[0].key, "P1|919800000001");
        assert_eq!(c.rows[0].number, "919800000001");
        assert_eq!(c.rows[0].nickname, "Desk");
        assert_eq!(c.rows[1].nickname, "");
        assert_eq!(
            fields(&c.rejected),
            vec![
                (String::new(), "number".into(), 1001),
                (String::new(), "party_code".into(), 1001),
                ("P1|919800000001".into(), "number".into(), 2002),
            ]
        );
        // The hash uses the normalized number.
        assert_eq!(
            c.rows[0].hash,
            content_hash(&["P1", "919800000001", "Desk"])
        );
    }

    #[test]
    fn vaults_accept_and_reject() {
        let t = table(
            &VAULT_COLUMNS,
            "active,name,delivery_method\n\
             ,Example Vault A,\n\
             false,Example Vault B,email\n\
             yes,Example Vault C,\n\
             true,Example Vault D,fax\n\
             true,,manual\n\
             true,Example Vault A,manual\n",
        );
        let v = parse_vaults(&t);
        assert_eq!(v.rows.len(), 2);
        assert!(v.rows[0].active);
        assert_eq!(v.rows[0].delivery_method, "");
        assert!(!v.rows[1].active);
        assert_eq!(v.rows[1].delivery_method, "email");
        assert_eq!(
            fields(&v.rejected),
            vec![
                ("Example Vault C".into(), "active".into(), 1001),
                ("Example Vault D".into(), "delivery_method".into(), 1001),
                (String::new(), "name".into(), 1001),
                ("Example Vault A".into(), "name".into(), 2002),
            ]
        );
    }

    #[test]
    fn bookings_integer_ref_and_blank_rate() {
        let t = table(
            &BOOKING_COLUMNS,
            "row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess\n\
             T!2,1,Example Ltd,Example Party A,Gold,buy,10.1234,71500.50,2026-04-01,\n\
             T!3,2,Example Ltd,Example Party A,Silver,sell,30.5,,2026-04-02,0.5 kg\n\
             N!4,,Example Ltd,,Gold,,,,,12.5 kg\n\
             T!5,B1,Example Ltd,Example Party A,Gold,buy,1,1,2026-04-01,\n\
             T!6,0,Example Ltd,Example Party A,Gold,buy,1,1,2026-04-01,\n\
             T!7,2147483648,Example Ltd,Example Party A,Gold,buy,1,1,2026-04-01,\n\
             T!8,-3,Example Ltd,Example Party A,Gold,buy,1,1,2026-04-01,\n\
             T!2,9,Example Ltd,Example Party A,Gold,buy,1,1,2026-04-01,\n\
             ,,Example Ltd,,Gold,,,,,\n",
        );
        let (b, notes) = parse_bookings(&t);
        assert_eq!(b.rows.len(), 3);
        let priced = b.rows[0].booking.as_ref().unwrap();
        assert_eq!(priced.serial, 1);
        assert_eq!(priced.qty.e4(), 101_234);
        assert_eq!(priced.rate.unwrap().paise(), 7_150_050);
        assert_eq!(priced.side, ImportSide::Buy);
        let blank = b.rows[1].booking.as_ref().unwrap();
        assert_eq!(blank.rate, None);
        assert_eq!(b.rows[1].note.as_ref().unwrap().text, "0.5 kg");
        assert!(b.rows[2].booking.is_none());
        assert!(!b.rows[2].note.as_ref().unwrap().cleared);
        assert_eq!(
            fields(&b.rejected),
            vec![
                ("T!5".into(), "booking_ref".into(), 1001),
                ("T!6".into(), "booking_ref".into(), 1001),
                ("T!7".into(), "booking_ref".into(), 1001),
                ("T!8".into(), "booking_ref".into(), 1001),
                ("T!2".into(), "row_key".into(), 2002),
                (String::new(), "row_key".into(), 1001),
            ]
        );
        assert_eq!(b.source, 7);
        assert_eq!(notes, vec!["T!3".to_owned(), "N!4".to_owned()]);
    }

    #[test]
    fn missing_column_and_oversize_are_file_errors() {
        let dir = std::env::temp_dir().join(format!("cr208-file-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("v.csv");
        fs::write(&p, "name,active\nA,true\n").unwrap();
        let e = Table::read(&p, &VAULT_COLUMNS).unwrap_err();
        assert!(e.contains("`delivery_method`"), "{e}");
        fs::write(
            &p,
            format!("name,delivery_method,active\n{}\n", "x".repeat(5000)),
        )
        .unwrap();
        let e = Table::read(&p, &VAULT_COLUMNS).unwrap_err();
        assert!(
            e.contains("record 2 is over the 4096-byte record limit"),
            "{e}"
        );
        fs::write(&p, "").unwrap();
        assert!(Table::read(&p, &VAULT_COLUMNS).is_err());
        assert!(Table::read(&dir.join("none.csv"), &VAULT_COLUMNS).is_err());
    }

    #[test]
    fn content_hash_is_stable_and_changes_with_any_cell() {
        let base = ["T!2", "1", "Example Ltd", "Example Party A", "Gold"];
        let h = content_hash(&base);
        assert_eq!(h, content_hash(&base));
        for i in 0..base.len() {
            let mut changed = base;
            changed[i] = "other";
            assert_ne!(content_hash(&changed), h, "cell {i}");
        }
        // Length-prefixed: moving a character between cells changes the hash.
        assert_ne!(content_hash(&["ab", "c"]), content_hash(&["a", "bc"]));
        assert_ne!(content_hash(&["a", ""]), content_hash(&["a"]));
        assert_eq!(
            hex(&content_hash(&[])),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
