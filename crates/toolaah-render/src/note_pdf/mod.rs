//! U2.35 M15 minimal credit / debit note PDF (FR-127, FR-129 / B6;
//! 04-lld/05-delta-v027-notes §3, §5; 04-lld/05-delta-v027-budgets M15).
//!
//! Rendered post-COMMIT: the outbox job hands one committed note to
//! [`render`] after the M38 transaction commits, so a render failure never
//! rolls back the note. The renderer never decides the type or direction and
//! never allocates a number; it prints what it is given.
//!
//! # Document
//! A "Credit Note" or "Debit Note" title, the 14 FR-127 fields with fixed
//! labels, and one `Total` line equal to `Amount`. There is no GST line, no
//! TDS line and no tax figure (FR-129, ruling B6).
//!
//! # Pure
//! [`note_source`] builds the Typst markup and [`render`] compiles it in a
//! sealed world: one bundled font (Libertinus Serif, SIL OFL 1.1, see
//! `fonts/OFL.txt`), no disk, network, environment, system fonts or clock
//! (`today()` is `None`), and no PDF timestamp. Supplied strings reach Typst
//! only as escaped string literals, never as markup.

use toolaah_types::{Money, Qty};
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_pdf::PdfOptions;

/// The only font the note world holds (Libertinus Serif Regular, OFL 1.1).
const FONT: &[u8] = include_bytes!("fonts/LibertinusSerif-Regular.otf");

/// Virtual path of the generated source.
const MAIN_PATH: &str = "/note.typ";

/// Credit or debit note (FR-127 `Type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Credit note, printed `CN`.
    Cn,
    /// Debit note, printed `DN`.
    Dn,
}

/// Unit the quantity was booked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QtyUnit {
    /// Kilograms, printed `kg`.
    Kg,
    /// Grams, printed `g`.
    G,
}

/// Note status (04-lld/05-delta-v027-notes §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteStatus {
    /// Printed `ISSUED`.
    Issued,
    /// Printed `SUPERSEDED`.
    Superseded,
    /// Printed `CANCELLED`.
    Cancelled,
}

/// One committed note, the 14 FR-127 fields. Local to M15 until the M38 note
/// type lands (U2.37); the caller maps onto it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePdf {
    /// Note date, already formatted for display.
    pub date: String,
    /// CN or DN.
    pub kind: NoteKind,
    /// Party name.
    pub party: String,
    /// Booking serial.
    pub booking_serial: String,
    /// Reason text.
    pub reason: String,
    /// Quantity, in 1e-4 of `unit`.
    pub qty: Qty,
    /// Unit of `qty`, as booked.
    pub unit: QtyUnit,
    /// Booked MCX rate.
    pub booked_mcx: Money,
    /// Square-off MCX rate.
    pub sqoff_mcx: Money,
    /// Difference per kg; may be negative.
    pub diff_per_kg: Money,
    /// Signed whole rupees, already rounded by M38. Printed as its magnitude.
    pub amount_rupee: i64,
    /// Direction text, printed verbatim.
    pub direction: String,
    /// Source text, printed verbatim.
    pub source: String,
    /// Note number as allocated, `n` or `n-Rk`, printed verbatim.
    pub note_no: String,
    /// Note status.
    pub status: NoteStatus,
}

/// Why [`render`] failed. Local to M15, not a port error code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotePdfError {
    /// The world could not be built or the source failed to compile.
    Compile(String),
    /// The compiled document failed to export as PDF.
    Export(String),
}

/// The Typst markup for `note`. The same note always gives the same string.
pub fn note_source(note: &NotePdf) -> String {
    let (title, kind) = match note.kind {
        NoteKind::Cn => ("Credit Note", "CN"),
        NoteKind::Dn => ("Debit Note", "DN"),
    };
    let status = match note.status {
        NoteStatus::Issued => "ISSUED",
        NoteStatus::Superseded => "SUPERSEDED",
        NoteStatus::Cancelled => "CANCELLED",
    };
    let amount = amount(note.amount_rupee);
    let rows = [
        ("Date", literal(&note.date)),
        ("Type", literal(kind)),
        ("Party", literal(&note.party)),
        ("Booking serial", literal(&note.booking_serial)),
        ("Reason", literal(&note.reason)),
        ("Qty", literal(&qty(note.qty, note.unit))),
        ("Booked MCX", literal(&money(note.booked_mcx))),
        ("Sq-off MCX", literal(&money(note.sqoff_mcx))),
        ("Diff/kg", literal(&money(note.diff_per_kg))),
        ("Amount", literal(&amount)),
        ("Direction", literal(&note.direction)),
        ("Source", literal(&note.source)),
        ("Note no.", literal(&note.note_no)),
        ("Status", literal(status)),
    ];
    let mut out = String::new();
    out.push_str("#set page(paper: \"a4\", margin: 2cm)\n");
    out.push_str("#set text(font: \"Libertinus Serif\", size: 11pt)\n");
    out.push_str(&format!(
        "#align(center, text(size: 18pt, {}))\n",
        literal(title)
    ));
    out.push_str("#v(1em)\n");
    out.push_str("#table(\n  columns: (auto, 1fr),\n  stroke: none,\n");
    for (label, value) in rows {
        out.push_str(&format!("  {}, {value},\n", literal(label)));
    }
    out.push_str(")\n");
    out.push_str("#line(length: 17cm)\n");
    out.push_str("#table(\n  columns: (auto, 1fr),\n  stroke: none,\n");
    out.push_str(&format!("  \"Total\", {},\n", literal(&amount)));
    out.push_str(")\n");
    out
}

/// Compiles [`note_source`] in the sealed note world and exports it as PDF.
pub fn render(note: &NotePdf) -> Result<Vec<u8>, NotePdfError> {
    let font = Font::new(Bytes::new(FONT), 0)
        .ok_or_else(|| NotePdfError::Compile("bundled font does not parse".to_owned()))?;
    let vpath = VirtualPath::new(MAIN_PATH).map_err(|e| NotePdfError::Compile(e.to_string()))?;
    let main = RootedPath::new(VirtualRoot::Project, vpath).intern();
    let world = NoteWorld {
        library: LazyHash::new(Library::builder().build()),
        book: LazyHash::new(FontBook::from_fonts(std::slice::from_ref(&font))),
        font,
        main,
        source: Source::new(main, note_source(note)),
    };
    let document = typst::compile(&world)
        .output
        .map_err(|errors| NotePdfError::Compile(messages(&errors)))?;
    typst_pdf::pdf(&document, &PdfOptions::default())
        .map_err(|errors| NotePdfError::Export(messages(&errors)))
}

/// The world for one render: the generated source and the bundled font only.
struct NoteWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    font: Font,
    main: FileId,
    source: Source,
}

impl World for NoteWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            return Ok(self.source.clone());
        }
        Err(not_found(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        Err(not_found(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        (index == 0).then(|| self.font.clone())
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn not_found(id: FileId) -> FileError {
    FileError::NotFound(id.vpath().get_with_slash().into())
}

fn messages(errors: &[SourceDiagnostic]) -> String {
    errors
        .iter()
        .map(|e| e.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

/// A Typst string literal of `s`: markup characters stay text.
fn literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `n` with Indian digit grouping: `153752` gives `1,53,752`.
fn group(n: u64) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 2);
    for (i, c) in digits.chars().enumerate() {
        let rest = len - i;
        if i > 0 && rest >= 3 && rest % 2 == 1 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `Rs ` and the magnitude of whole rupees: Amount and Total (FR-127).
fn amount(rupees: i64) -> String {
    format!("Rs {}", group(rupees.unsigned_abs()))
}

/// `Rs `, a `-` when negative, grouped rupees, and `.pp` only when the paise
/// part is not zero.
fn money(m: Money) -> String {
    let sign = if m.paise() < 0 { "-" } else { "" };
    let abs = m.paise().unsigned_abs();
    let (rupees, paise) = (abs / 100, abs % 100);
    if paise == 0 {
        format!("Rs {sign}{}", group(rupees))
    } else {
        format!("Rs {sign}{}.{paise:02}", group(rupees))
    }
}

/// The decimal value of `q` (1e-4 units) without trailing zeros, then the unit.
fn qty(q: Qty, unit: QtyUnit) -> String {
    let sign = if q.e4() < 0 { "-" } else { "" };
    let abs = q.e4().unsigned_abs();
    let (whole, frac) = (abs / 10_000, abs % 10_000);
    let unit = match unit {
        QtyUnit::Kg => "kg",
        QtyUnit::G => "g",
    };
    if frac == 0 {
        format!("{sign}{whole} {unit}")
    } else {
        let frac = format!("{frac:04}");
        format!("{sign}{whole}.{} {unit}", frac.trim_end_matches('0'))
    }
}
