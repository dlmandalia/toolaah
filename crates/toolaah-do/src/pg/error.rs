//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; mirrors `toolaah-db` `db/error.rs`).

use toolaah_ports::{Error, ErrorCode, FieldErr};

use crate::checks::INVOICE_UNLINKED;

/// `do_number`'s `unique (series_id, n, rev)` (sql/0201).
const DO_NUMBER_UNIQUE: &str = "do_number_series_id_n_rev_key";
/// `doc.vault_id references vault (id)` (sql/0004).
const DOC_VAULT_FKEY: &str = "doc_vault_id_fkey";
/// One live invoice per DO, `invoice (do_id) WHERE is_current` (sql/0221).
const LIVE_DO_UNIQUE: &str = "uq_inv_live_do";
/// Field rule of an ambiguous link: the DO's trades resolve to two or more invoices.
pub const INVOICE_AMBIGUOUS: &str = "invoice_ambiguous";
/// Field rule, event action and outbox `kind` of a link conflict.
pub const DO_INVOICE_CONFLICT: &str = "do_invoice_conflict";
/// Event action and payload `kind` of a pack (CR-094).
pub const DO_PACKED: &str = "do_packed";
/// Event action and payload `kind` of a `-Rk` reissue (CR-094).
pub const DO_REISSUED: &str = "do_reissued";

fn link_error(code: ErrorCode, detail: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(code, detail);
    e.fields.push(FieldErr::new("invoice_no", rule));
    e
}

/// `BLOCKED_DO`: no current invoice covers every trade of the DO (none, or partial).
pub(super) fn unlinked() -> Error {
    link_error(
        ErrorCode::BlockedDo,
        "DO has no linked invoice",
        INVOICE_UNLINKED,
    )
}

/// `BLOCKED_DO`: the DO's trades resolve to more than one current invoice.
pub(super) fn ambiguous() -> Error {
    link_error(
        ErrorCode::BlockedDo,
        "DO trades resolve to more than one invoice",
        INVOICE_AMBIGUOUS,
    )
}

/// The invoice is already linked to another DO: 2019 `INVOICE_STATE` (409; ADR-024 amended,
/// CR-095). The one error of the `invoice_no` conflict, the pack invoice step, a 0-row stamp and
/// `23505` on `uq_inv_live_do`.
pub(super) fn invoice_state_conflict() -> Error {
    link_error(
        ErrorCode::InvoiceState,
        "INVOICE_STATE: DO invoice is already linked to another DO",
        DO_INVOICE_CONFLICT,
    )
}

/// Whether `e` is the `23505` on `uq_inv_live_do` (the pack stamp raced another DO).
pub(super) fn is_live_do_unique(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(db)
        if db.code().as_deref() == Some("23505") && db.constraint() == Some(LIVE_DO_UNIQUE))
}

/// Maps a sqlx error to a port error with a fixed detail.
pub(super) fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "db: pool timed out"),
        sqlx::Error::Database(db) => classify(db.code().as_deref(), db.constraint()),
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

/// SQLSTATE and constraint name to code and detail.
fn classify(state: Option<&str>, constraint: Option<&str>) -> Error {
    match (state, constraint) {
        (Some("55P03"), _) => Error::new(ErrorCode::Busy, "db: lock timeout"),
        (Some("40001" | "40P01"), _) => {
            Error::new(ErrorCode::RetryExhausted, "db: serialization failure or deadlock")
        }
        (Some("23505"), Some(DO_NUMBER_UNIQUE)) => {
            Error::new(ErrorCode::SeriesConflict, "DO number is already used")
        }
        (Some("23503"), Some(DOC_VAULT_FKEY)) => Error::new(ErrorCode::NotFound, "vault not found"),
        (Some("23505"), Some(LIVE_DO_UNIQUE)) => invoice_state_conflict(),
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
        assert_eq!(map(sqlx::Error::RowNotFound).code, ErrorCode::Internal);
    }

    #[test]
    fn lock_timeout_is_busy() {
        assert_eq!(classify(Some("55P03"), None).code, ErrorCode::Busy);
    }

    #[test]
    fn serialization_and_deadlock_are_retry_exhausted() {
        assert_eq!(classify(Some("40001"), None).code, ErrorCode::RetryExhausted);
        assert_eq!(classify(Some("40P01"), None).code, ErrorCode::RetryExhausted);
    }

    #[test]
    fn do_number_unique_is_series_conflict() {
        let e = classify(Some("23505"), Some(DO_NUMBER_UNIQUE));
        assert_eq!(e.code, ErrorCode::SeriesConflict);
        assert_eq!(
            classify(Some("23505"), Some("asset_pkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn doc_vault_fkey_is_not_found() {
        let e = classify(Some("23503"), Some(DOC_VAULT_FKEY));
        assert_eq!((e.code, e.detail.as_ref()), (ErrorCode::NotFound, "vault not found"));
        assert_eq!(
            classify(Some("23503"), Some("doc_issuer_id_fkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn cr082_live_do_unique_is_invoice_state_conflict() {
        let e = classify(Some("23505"), Some(LIVE_DO_UNIQUE));
        assert_eq!(e.code, ErrorCode::InvoiceState);
        assert_eq!(e.code.num(), 2019);
        assert_eq!(invoice_state_conflict().code, ErrorCode::InvoiceState);
        assert!(e.detail.starts_with("INVOICE_STATE"), "{}", e.detail);
        let f: Vec<(&str, &str)> = e
            .fields
            .iter()
            .map(|f| (f.path.as_ref(), f.rule.as_ref()))
            .collect();
        assert_eq!(f, [("invoice_no", DO_INVOICE_CONFLICT)]);
        assert_eq!(e, invoice_state_conflict());
        assert_eq!(
            classify(Some("23505"), Some("uq_inv_live_booking")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn cr082_link_errors_carry_the_rule() {
        let u = unlinked();
        assert_eq!(
            (u.code, u.detail.as_ref()),
            (ErrorCode::BlockedDo, "DO has no linked invoice")
        );
        let rule = |e: &Error| e.fields.first().map(|f| f.rule.to_string());
        assert_eq!(rule(&u).as_deref(), Some(INVOICE_UNLINKED));
        let a = ambiguous();
        assert_eq!(a.code, ErrorCode::BlockedDo);
        assert_eq!(rule(&a).as_deref(), Some(INVOICE_AMBIGUOUS));
    }

    #[test]
    fn unknown_sqlstate_is_internal() {
        assert_eq!(classify(Some("22P02"), None).code, ErrorCode::Internal);
        assert_eq!(classify(None, None).code, ErrorCode::Internal);
    }
}
