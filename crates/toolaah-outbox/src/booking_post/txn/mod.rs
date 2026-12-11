//! The booking_post txns (txn §0): `intent, ack_post, retry, expire, hold, clerk, allowlist,
//! ask_answer, classify_fail`, plus the unhanded-60s scan and the startup trigger check. Each fn
//! takes `&mut` to its txn handle (L13); the `pg` module of each file is the same txn in SQL, in F8
//! order (`contracts/sql/lock_order.txt`), and is the only place a Postgres txn is named.

pub mod ack_post;
pub mod allowlist;
pub mod ask_answer;
pub mod classify_fail;
pub mod clerk;
pub mod expire;
pub mod hold;
pub mod intent;
pub mod retry;
pub mod startup;
pub mod unhanded_scan;

#[cfg(feature = "postgres")]
pub use pg_err::db;

#[cfg(feature = "postgres")]
mod pg_err {
    use toolaah_ports::ErrorCode;

    use super::super::BookingPostError;

    /// sqlx error to `BookingPostError`: pool timeout and 55P03 are 3004, 40001/40P01 are 3005,
    /// `toolaah:bullion_pin` is 2015, any other trigger `P0001` is 2017; the rest is 9001.
    pub fn db(e: sqlx::Error) -> BookingPostError {
        match e {
            sqlx::Error::PoolTimedOut => BookingPostError::Db(ErrorCode::Busy),
            sqlx::Error::Database(d) => match d.code().as_deref() {
                Some("55P03") => BookingPostError::Db(ErrorCode::Busy),
                Some("40001" | "40P01") => BookingPostError::Db(ErrorCode::RetryExhausted),
                Some("P0001") if d.message() == "toolaah:bullion_pin" => {
                    BookingPostError::BullionPinned
                }
                Some("P0001") => BookingPostError::Guard("toolaah"),
                _ => BookingPostError::Db(ErrorCode::Internal),
            },
            _ => BookingPostError::Db(ErrorCode::Internal),
        }
    }

    /// Whether `e` is a unique violation (23505).
    pub fn is_unique(e: &sqlx::Error) -> bool {
        matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
    }

    /// A `date` bind: `YYYY-MM-DD`.
    pub fn ist(d: toolaah_clock::IstDate) -> String {
        format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
    }

    /// The `booking_post.state` text to `BpState`; anything else is 9001.
    pub fn state(s: &str) -> Result<super::super::BpState, BookingPostError> {
        super::super::BpState::parse(s).ok_or(BookingPostError::Db(ErrorCode::Internal))
    }
}

#[cfg(feature = "postgres")]
pub use pg_err::{is_unique, ist, state};
