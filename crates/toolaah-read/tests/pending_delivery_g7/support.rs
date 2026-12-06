//! Shared pieces: the FR-2 audit recorder, report reads through the CR-056 adapter, row
//! selectors and the evidence directory.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use sqlx::PgPool;
use toolaah_read::pending_delivery::{Entry, GroupRow, ReportAudit, ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

/// `ReportAudit` that records every `(entry, code_num)`.
#[derive(Clone, Default)]
pub struct Audits(pub Arc<Mutex<Vec<(Entry, u16)>>>);

impl ReportAudit for Audits {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.0.lock().unwrap().push((entry, code_num));
    }
}

/// One committed report transaction on `pool`: the rows for `party` (None = all parties).
pub async fn rows(pool: &PgPool, party: Option<i64>) -> Vec<GroupRow> {
    let store = PgReportStore::new(pool.clone());
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(party).await.unwrap();
    tx.commit().await.unwrap();
    rows
}

/// The grand row of `side` (`g_party`).
pub fn grand<'a>(rows: &'a [GroupRow], side: &str) -> &'a GroupRow {
    rows.iter()
        .find(|r| r.g_party && r.side == side)
        .unwrap_or_else(|| panic!("no grand row for {side}"))
}

/// The party-section rows of `side` (`(party, side)` set).
pub fn sections<'a>(rows: &'a [GroupRow], side: &str) -> Vec<&'a GroupRow> {
    rows.iter()
        .filter(|r| !r.g_party && r.g_commodity && r.side == side)
        .collect()
}

/// The date rows (dated and 'No date') of `party`, `side`, `commodity`.
pub fn date_rows<'a>(
    rows: &'a [GroupRow],
    party: i64,
    side: &str,
    commodity: i64,
) -> Vec<&'a GroupRow> {
    rows.iter()
        .filter(|r| {
            !r.g_party
                && !r.g_commodity
                && !r.g_date
                && r.party_id == Some(party)
                && r.side == side
                && r.commodity_id == Some(commodity)
        })
        .collect()
}

/// The working line (`(party, commodity, side)` set) of `party`, `side`, `commodity`.
pub fn working<'a>(rows: &'a [GroupRow], party: i64, side: &str, commodity: i64) -> &'a GroupRow {
    rows.iter()
        .find(|r| {
            !r.g_party
                && !r.g_commodity
                && r.g_date
                && r.party_id == Some(party)
                && r.side == side
                && r.commodity_id == Some(commodity)
        })
        .unwrap_or_else(|| panic!("no working line for party {party} {side} {commodity}"))
}

/// `evidence/U3.31/<file>` in this checkout.
pub fn evidence(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../evidence/U3.31")
        .join(file)
}
