//! `PgDayStore`: `DayStore` over the pool; both reads in one read-only snapshot (module doc).

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_ports::{Error, ErrorCode, IstDate};
use toolaah_types::{Money, Qty};

use super::error::map;
use super::row::{date_text, net_paise, parse_date};
use crate::eod::{DayStore, DocKind, EodRow};

/// One read-only REPEATABLE READ txn, so the invoice and DO reads see one snapshot.
const BEGIN_READ_ONLY_SQL: &str = "BEGIN READ ONLY ISOLATION LEVEL REPEATABLE READ";

/// The CURRENT invoices dated `$1`: number, party name, date, bar weight sum, `net_paise` text.
const DAY_INVOICES_SQL: &str = "SELECT i.invoice_no, p.display_name, to_char(i.document_date, 'YYYY-MM-DD'), coalesce((SELECT sum(b.weight_e4) FROM invoice_bar b WHERE b.invoice_id = i.id), 0)::bigint, i.payload ->> 'net_paise' FROM invoice i JOIN party p ON p.id = i.party_id WHERE i.is_current AND i.document_date = $1::date";

/// The live DOs (current version ISSUED or SENT) whose current version was created on `$1` IST:
/// number, IST date, and the live linked invoice's id, party name, bar weight sum and `net_paise`.
const DAY_DOS_SQL: &str = "SELECT d.number, to_char((v.created_at AT TIME ZONE 'Asia/Kolkata')::date, 'YYYY-MM-DD'), i.id, p.display_name, coalesce((SELECT sum(b.weight_e4) FROM invoice_bar b WHERE b.invoice_id = i.id), 0)::bigint, i.payload ->> 'net_paise' FROM doc d JOIN doc_version v ON v.doc_id = d.id AND v.ver = d.current_ver LEFT JOIN invoice i ON i.do_id = d.id AND i.is_current LEFT JOIN party p ON p.id = i.party_id WHERE d.kind = 'DO' AND d.number IS NOT NULL AND v.state IN ('ISSUED', 'SENT') AND (v.created_at AT TIME ZONE 'Asia/Kolkata')::date = $1::date";

/// `invoice_no, display_name, document_date, qty_e4, net_paise`.
type InvoiceRow = (String, String, String, i64, Option<String>);
/// `number, ist_date, invoice_id, display_name, qty_e4, net_paise`.
type DoRow = (
    String,
    String,
    Option<i64>,
    Option<String>,
    i64,
    Option<String>,
);

/// `DayStore` over Postgres; reads only.
#[derive(Clone, Debug)]
pub struct PgDayStore {
    pool: PgPool,
}

impl PgDayStore {
    /// A store over `pool`.
    pub fn new(pool: PgPool) -> PgDayStore {
        PgDayStore { pool }
    }
}

#[async_trait]
impl DayStore for PgDayStore {
    async fn day_rows(&self, day: IstDate) -> Result<Vec<EodRow>, Error> {
        let day = date_text(day);
        let mut tx = self
            .pool
            .begin_with(BEGIN_READ_ONLY_SQL)
            .await
            .map_err(map)?;
        let invoices: Vec<InvoiceRow> = sqlx::query_as(DAY_INVOICES_SQL)
            .bind(&day)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
        let dos: Vec<DoRow> = sqlx::query_as(DAY_DOS_SQL)
            .bind(&day)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)?;

        let mut rows = Vec::with_capacity(invoices.len().saturating_add(dos.len()));
        for (number, party, date, qty, net) in invoices {
            rows.push(EodRow {
                kind: DocKind::Invoice,
                number,
                party,
                qty: Qty::from_e4(qty),
                date: parse_date(&date)?,
                lines: Vec::new(),
                total: net_paise(net.as_deref())?,
            });
        }
        for (number, date, invoice, party, qty, net) in dos {
            // No live linked invoice: no source for party, qty or total (CR-130 defects).
            let (party, qty, total) = match (invoice, party) {
                (Some(_), Some(party)) => (party, Qty::from_e4(qty), net_paise(net.as_deref())?),
                // 0206 `invoice_current_keys_check`: a CURRENT invoice always has a party.
                (Some(_), None) => {
                    return Err(Error::new(
                        ErrorCode::Internal,
                        "db: linked invoice has no party",
                    ));
                }
                (None, _) => (String::new(), Qty::from_e4(0), Money::from_paise(0)),
            };
            rows.push(EodRow {
                kind: DocKind::Do,
                number,
                party,
                qty,
                date: parse_date(&date)?,
                lines: Vec::new(),
                total,
            });
        }
        Ok(rows)
    }
}
