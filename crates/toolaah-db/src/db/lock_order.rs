//! Total lock order for write txns (04-lld/00-contracts-db-ledger.md §3, contracts/sql/lock_order.txt).

use toolaah_ports::{Error, ErrorCode};

/// Tables in the order write txns lock them; rows of one table are locked `ORDER BY id`
/// (04-lld/00-contracts-db-ledger.md §3, contracts/sql/lock_order.txt).
pub const LOCK_ORDER: [&str; 26] = [
    "msg_claim",
    "booking_post",
    "trade",
    "receipt",
    "bar",
    "allocation",
    "delivery_net",
    "excess_entry",
    "doc",
    "doc_version",
    "invoice",
    "invoice_bar",
    "invoice_line",
    "invoice_bind_prompt",
    "series",
    "do_number",
    "settlement",
    "note",
    "note_number",
    "invoice_adjust",
    "ask",
    "banner",
    "outbox",
    "party",
    "setting",
    "ledger_head",
];

/// `Ok` when table ranks never decrease and ids strictly increase within one table; otherwise
/// `INTERNAL` naming the offending pair (04-lld/00-contracts-db-ledger.md §3).
pub fn check_lock_order(seq: &[(&str, i64)]) -> Result<(), Error> {
    let mut prev: Option<(usize, &str, i64)> = None;
    for &(table, id) in seq {
        let Some(rank) = LOCK_ORDER.iter().position(|t| *t == table) else {
            return Err(Error::new(
                ErrorCode::Internal,
                format!("lock order: unknown table ({table}, {id})"),
            ));
        };
        if let Some((prev_rank, prev_table, prev_id)) = prev
            && (rank < prev_rank || (rank == prev_rank && id <= prev_id))
        {
            return Err(Error::new(
                ErrorCode::Internal,
                format!("lock order: ({table}, {id}) after ({prev_table}, {prev_id})"),
            ));
        }
        prev = Some((rank, table, id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use toolaah_ports::ErrorCode;

    #[test]
    fn lock_order_matches_contract_file() {
        let file: Vec<&str> = include_str!("../../../../contracts/sql/lock_order.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(LOCK_ORDER.as_slice(), file.as_slice());
    }

    #[test]
    fn check_lock_order_accepts_in_order() {
        assert!(check_lock_order(&[]).is_ok());
        assert!(
            check_lock_order(&[
                ("msg_claim", 9),
                ("trade", 1),
                ("trade", 2),
                ("bar", 5),
                ("ledger_head", 1)
            ])
            .is_ok()
        );
    }

    #[test]
    fn check_lock_order_rejects_out_of_order() {
        let err = check_lock_order(&[("bar", 1), ("trade", 2)]).err();
        assert_eq!(err.as_ref().map(|e| e.code), Some(ErrorCode::Internal));
        assert!(err.map(|e| e.detail.contains("trade")).unwrap_or(false));
        assert!(check_lock_order(&[("trade", 2), ("trade", 2)]).is_err());
        assert!(check_lock_order(&[("trade", 3), ("trade", 2)]).is_err());
        assert_eq!(
            check_lock_order(&[("nope", 1)]).err().map(|e| e.code),
            Some(ErrorCode::Internal)
        );
    }
}
