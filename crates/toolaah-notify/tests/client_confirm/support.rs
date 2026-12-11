//! Inputs and in-memory fakes: the 06-delta §2 payable formula and a one-txn outbox.

use std::cell::RefCell;

use toolaah_notify::client_confirm::{
    ClientConfirmInput, ConfirmOutbox, ConfirmRow, DEFAULT_PAYABLE_WORDING, IstTime, Metal, Payable,
};
use toolaah_ports::{Error, ErrorCode, Side};
use toolaah_types::{Money, Qty, TradeId};

/// Serial 111 (silver, excl. GST on, Client Buy; 04-lld/07-delta-v038-confirm.md §2.1).
pub fn s111() -> ClientConfirmInput {
    ClientConfirmInput {
        client_name: "SUSHWANI JEWELLERS".to_owned(),
        product_name: "SILVER".to_owned(),
        metal: Metal::Silver,
        mcx_paise: Money::from_paise(15_375_200),
        premium_paise: Money::from_paise(-30_000),
        qty: Qty::from_e4(955 * 10_000),
        peti: Some(32),
        side: Side::Buy,
        time: IstTime {
            day: 27,
            month: 11,
            year: 2026,
            hour: 13,
            minute: 8,
            second: 5,
        },
        excl_gst: true,
        payable_wording: DEFAULT_PAYABLE_WORDING.to_owned(),
        tds_ppm: 1000,
    }
}

/// Gold 100 GM example (04-lld/07-delta-v038-confirm.md §2.2).
pub fn gold_100gm() -> ClientConfirmInput {
    ClientConfirmInput {
        client_name: "EXAMPLE GOLD CLIENT".to_owned(),
        product_name: "GOLD".to_owned(),
        metal: Metal::Gold,
        mcx_paise: Money::from_paise(12_870_000),
        premium_paise: Money::from_paise(-20_000),
        qty: Qty::from_e4(100 * 10_000),
        peti: None,
        side: Side::Buy,
        time: IstTime {
            day: 28,
            month: 11,
            year: 2026,
            hour: 9,
            minute: 30,
            second: 0,
        },
        excl_gst: true,
        payable_wording: DEFAULT_PAYABLE_WORDING.to_owned(),
        tds_ppm: 1000,
    }
}

/// Payable fake: the 06-delta-v032-data.md §2 formula exactly, recording every call.
#[derive(Default)]
pub struct FakePayable {
    pub calls: RefCell<Vec<(i64, u32)>>,
}

/// Payable fake errors (same shape as U2.42 `PayableError`).
#[derive(Debug, PartialEq, Eq)]
pub enum FakePayableError {
    Overflow,
    InvalidInput,
}

impl Payable for FakePayable {
    type Error = FakePayableError;

    fn payable(&self, bill_paise: i64, tds_ppm: u32) -> Result<i64, FakePayableError> {
        self.calls.borrow_mut().push((bill_paise, tds_ppm));
        if bill_paise < 0 || tds_ppm > 1_000_000 {
            return Err(FakePayableError::InvalidInput);
        }
        let b = i128::from(bill_paise);
        let gross = (b * 103 + 5_000) / 10_000 * 100;
        let tds = (b * i128::from(tds_ppm) + 50_000_000) / 100_000_000 * 100;
        i64::try_from(gross - tds).map_err(|_| FakePayableError::Overflow)
    }
}

/// One committed (or pending) outbox row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub trade_id: TradeId,
    pub to: String,
    pub text: String,
}

/// One outbox call, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Exists,
    Begin,
    Insert,
    Commit,
    Rollback,
}

/// Outbox fake: rows become visible only on commit; `fail_on_insert` fails the n-th insert (1-based).
#[derive(Default)]
pub struct FakeOutbox {
    pub committed: Vec<Row>,
    pub pending: Vec<Row>,
    pub calls: Vec<Call>,
    pub inserts: usize,
    pub fail_on_insert: Option<usize>,
}

impl FakeOutbox {
    pub fn count(&self, call: &Call) -> usize {
        self.calls.iter().filter(|c| *c == call).count()
    }
}

impl ConfirmOutbox for FakeOutbox {
    fn exists(&mut self, trade_id: TradeId) -> Result<bool, Error> {
        self.calls.push(Call::Exists);
        Ok(self.committed.iter().any(|r| r.trade_id == trade_id))
    }

    fn begin(&mut self) -> Result<(), Error> {
        self.calls.push(Call::Begin);
        self.pending.clear();
        Ok(())
    }

    fn insert(&mut self, row: ConfirmRow<'_>) -> Result<(), Error> {
        self.calls.push(Call::Insert);
        self.inserts += 1;
        if self.fail_on_insert == Some(self.inserts) {
            return Err(Error::new(ErrorCode::Internal, "fake insert failed"));
        }
        self.pending.push(Row {
            trade_id: row.trade_id,
            to: row.to.to_owned(),
            text: row.text.to_owned(),
        });
        Ok(())
    }

    fn commit(&mut self) -> Result<(), Error> {
        self.calls.push(Call::Commit);
        self.committed.append(&mut self.pending);
        Ok(())
    }

    fn rollback(&mut self) {
        self.calls.push(Call::Rollback);
        self.pending.clear();
    }
}
