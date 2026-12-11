//! sqlx errors to port `Error`s (04-lld/00-error-codes.md §1-§3), and the fixed errors the stores
//! return themselves. No detail carries a DB message, SQL text or bound value.

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// `party_id` foreign keys of the M05 tables (default constraint names of 0002 and 0202).
const PARTY_FKEYS: &[&str] = &[
    "party_role_party_id_fkey",
    "party_alias_party_id_fkey",
    "party_number_party_id_fkey",
    "party_gst_co_party_id_fkey",
    "party_contact_party_id_fkey",
    "party_send_switch_party_id_fkey",
];

/// Maps a sqlx error to a port error. Unique and `party_id` foreign-key violations give the same
/// result as the core's pre-checks, so a race looks the same to the caller.
pub(super) fn map(e: sqlx::Error) -> Error {
    let sqlx::Error::Database(db) = &e else {
        return match e {
            sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "database is busy"),
            _ => internal("database error"),
        };
    };
    match (db.code().as_deref(), db.constraint()) {
        (Some("55P03"), _) => Error::new(ErrorCode::Busy, "database is busy"),
        (Some("40001" | "40P01"), _) => {
            Error::new(ErrorCode::RetryExhausted, "database transaction conflicted")
        }
        (Some("23503"), Some(c)) if PARTY_FKEYS.contains(&c) => not_found(),
        (Some("23505"), Some("party_code_key")) => {
            validation("party code is taken", "code", "taken")
        }
        (Some("23505"), Some("party_number_wa_number_key")) => {
            validation("WA number belongs to another party", "wa_number", "unique")
        }
        (Some("23505"), Some("party_alias_alias_norm_key")) => {
            validation("alias belongs to another party", "alias", "unique")
        }
        _ => internal("database error"),
    }
}

/// `VALIDATION` with one field error.
pub(super) fn validation(detail: &'static str, path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}

pub(super) fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "party not found")
}

pub(super) fn stale() -> Error {
    Error::new(ErrorCode::VersionStale, "party version is stale")
}

pub(super) fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::error::Error as StdError;
    use std::fmt;

    use sqlx::error::{DatabaseError, ErrorKind};
    use toolaah_ports::ErrorCode;

    use super::map;

    /// A DB error with a SQLSTATE, a constraint and a message that must never leak.
    #[derive(Debug)]
    struct FakeDb {
        code: &'static str,
        constraint: Option<&'static str>,
    }

    const SECRET: &str = "Key (code)=('; DROP TABLE party; --) already exists";

    impl fmt::Display for FakeDb {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(SECRET)
        }
    }

    impl StdError for FakeDb {}

    impl DatabaseError for FakeDb {
        fn message(&self) -> &str {
            SECRET
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.code))
        }

        fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
            self
        }

        fn constraint(&self) -> Option<&str> {
            self.constraint
        }

        fn kind(&self) -> ErrorKind {
            ErrorKind::Other
        }
    }

    fn db(code: &'static str, constraint: Option<&'static str>) -> sqlx::Error {
        sqlx::Error::Database(Box::new(FakeDb { code, constraint }))
    }

    /// Code, then the single field error as `(path, rule)` if any.
    fn shape(e: sqlx::Error) -> (ErrorCode, Option<(String, String)>) {
        let err = map(e);
        assert!(!err.detail.contains("DROP"), "{err:?}");
        assert!(!err.detail.contains("Key"), "{err:?}");
        let field = err
            .fields
            .first()
            .map(|f| (f.path.clone().into_owned(), f.rule.clone().into_owned()));
        assert!(err.fields.len() <= 1, "{err:?}");
        (err.code, field)
    }

    fn field(path: &str, rule: &str) -> Option<(String, String)> {
        Some((path.to_owned(), rule.to_owned()))
    }

    #[test]
    fn pool_timeout_and_lock_timeout_are_busy() {
        assert_eq!(shape(sqlx::Error::PoolTimedOut), (ErrorCode::Busy, None));
        assert_eq!(shape(db("55P03", None)), (ErrorCode::Busy, None));
    }

    #[test]
    fn serialization_and_deadlock_are_retry_exhausted() {
        assert_eq!(shape(db("40001", None)), (ErrorCode::RetryExhausted, None));
        assert_eq!(shape(db("40P01", None)), (ErrorCode::RetryExhausted, None));
    }

    #[test]
    fn party_foreign_key_is_not_found() {
        for c in [
            "party_contact_party_id_fkey",
            "party_send_switch_party_id_fkey",
            "party_role_party_id_fkey",
        ] {
            let err = map(db("23503", Some(c)));
            assert_eq!(err.code, ErrorCode::NotFound);
            assert_eq!(err.detail, "party not found");
        }
        // Another foreign key is not a missing party.
        assert_eq!(
            shape(db("23503", Some("party_legal_entity_id_fkey"))),
            (ErrorCode::Internal, None)
        );
    }

    #[test]
    fn unique_violations_match_the_core_pre_checks() {
        assert_eq!(
            shape(db("23505", Some("party_code_key"))),
            (ErrorCode::Validation, field("code", "taken"))
        );
        assert_eq!(
            shape(db("23505", Some("party_number_wa_number_key"))),
            (ErrorCode::Validation, field("wa_number", "unique"))
        );
        assert_eq!(
            shape(db("23505", Some("party_alias_alias_norm_key"))),
            (ErrorCode::Validation, field("alias", "unique"))
        );
        assert_eq!(
            shape(db("23505", Some("party_role_party_id_role_key"))),
            (ErrorCode::Internal, None)
        );
    }

    #[test]
    fn unknown_sqlstate_and_other_errors_are_internal() {
        assert_eq!(shape(db("XX000", None)), (ErrorCode::Internal, None));
        assert_eq!(shape(db("23505", None)), (ErrorCode::Internal, None));
        assert_eq!(shape(sqlx::Error::RowNotFound), (ErrorCode::Internal, None));
        let err = map(db("XX000", None));
        assert_eq!(err.detail, "database error");
    }
}
