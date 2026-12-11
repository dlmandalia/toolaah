//! CR-064 net extra amount (N2/R-7, half-up to paise) and the invoice line writer: one of
//! `trade_id` / `net_id`, one line per net (`ux_inv_line_net`).

use toolaah_docs::invoice::{
    InvoiceError, InvoiceLineInsert, LineAmount, NewInvoiceLine, net_extra_amount_paise,
    write_invoice_line,
};
use toolaah_ports::ErrorCode;

use crate::support::{FakeStore, block_on, stub_tx};

/// 0.2 kg at Rs 1,53,000/kg (api.md N2 golden).
const NET_E4: i64 = 2_000;
const FIX_RATE: i64 = 15_300_000;

fn write(store: &FakeStore, line: &NewInvoiceLine) -> Result<i64, InvoiceError> {
    let (mut tx, _) = stub_tx();
    block_on(write_invoice_line(store, &mut tx, line))
}

fn net_line(net_id: i64) -> NewInvoiceLine {
    NewInvoiceLine {
        invoice_id: 83,
        trade_id: None,
        net_id: Some(net_id),
        rate_paise: FIX_RATE,
        amount: LineAmount::NetExtraE4(NET_E4),
    }
}

fn trade_line(trade_id: i64, paise: i64) -> NewInvoiceLine {
    NewInvoiceLine {
        invoice_id: 83,
        trade_id: Some(trade_id),
        net_id: None,
        rate_paise: 15_200_000,
        amount: LineAmount::Paise(paise),
    }
}

#[test]
fn invoice_net_amount_half_up_goldens() {
    // Remainder exactly 5000 rounds up: 3 * 5000 = 15000 -> 1.5 -> 2.
    assert_eq!(net_extra_amount_paise(3, 5_000), Ok(2));
    // 14999 / 10000 rounds down.
    assert_eq!(net_extra_amount_paise(1, 14_999), Ok(1));
    assert_eq!(net_extra_amount_paise(NET_E4, FIX_RATE), Ok(3_060_000));
    assert_eq!(net_extra_amount_paise(1, 4_999), Ok(0));
    assert_eq!(net_extra_amount_paise(1, 5_000), Ok(1));
}

#[test]
fn invoice_net_amount_overflow_and_non_positive() {
    for (e4, rate) in [
        (i64::MAX, 2),
        (1, i64::MAX - 4_999),
        (0, 1),
        (1, 0),
        (-1, 5_000),
        (5_000, -1),
        (i64::MIN, -1),
    ] {
        assert_eq!(
            net_extra_amount_paise(e4, rate),
            Err(InvoiceError::AmountOverflow),
            "({e4}, {rate})"
        );
    }
    // The largest product that still fits.
    assert_eq!(
        net_extra_amount_paise(1, i64::MAX - 5_000),
        Ok((i64::MAX - 5_000 + 5_000) / 10_000)
    );
}

#[test]
fn invoice_net_line_new_errors_are_internal_500() {
    for e in [InvoiceError::AmountOverflow, InvoiceError::LineTarget] {
        assert_eq!(
            (e.code(), e.name(), e.http()),
            (
                ErrorCode::Internal.num(),
                ErrorCode::Internal.as_str(),
                Some(500)
            ),
            "{e:?}"
        );
        assert!(e.to_string().contains(ErrorCode::Internal.as_str()));
    }
}

#[test]
fn invoice_net_line_refuses_bad_targets() {
    let both = NewInvoiceLine {
        trade_id: Some(41),
        ..net_line(5)
    };
    let neither = NewInvoiceLine {
        net_id: None,
        ..net_line(5)
    };
    let trade_with_e4 = NewInvoiceLine {
        amount: LineAmount::NetExtraE4(NET_E4),
        ..trade_line(41, 100)
    };
    let net_with_paise = NewInvoiceLine {
        amount: LineAmount::Paise(3_060_000),
        ..net_line(5)
    };
    for line in [both, neither, trade_with_e4, net_with_paise] {
        let store = FakeStore::default();
        assert_eq!(
            write(&store, &line),
            Err(InvoiceError::LineTarget),
            "{line:?}"
        );
        assert!(store.state().sql.is_empty(), "zero store calls: {line:?}");
        assert!(store.lines().is_empty());
    }
}

#[test]
fn invoice_net_line_stores_n2_amount() {
    let store = FakeStore::default();
    let id = write(&store, &net_line(5)).unwrap();
    assert_eq!(
        store.lines(),
        vec![(
            id,
            InvoiceLineInsert {
                invoice_id: 83,
                trade_id: None,
                net_id: Some(5),
                rate_paise: FIX_RATE,
                amount_p: 3_060_000,
            }
        )]
    );
    assert_eq!(
        store.state().sql,
        vec![toolaah_docs::invoice::sql::INVOICE_LINE_INSERT]
    );
}

#[test]
fn invoice_net_line_overflow_writes_nothing() {
    let store = FakeStore::default();
    let line = NewInvoiceLine {
        amount: LineAmount::NetExtraE4(i64::MAX),
        ..net_line(5)
    };
    assert_eq!(write(&store, &line), Err(InvoiceError::AmountOverflow));
    assert!(store.state().sql.is_empty());
}

#[test]
fn invoice_net_line_trade_amount_unchanged() {
    let store = FakeStore::default();
    let id = write(&store, &trade_line(41, 1_234_567)).unwrap();
    assert_eq!(
        store.lines(),
        vec![(
            id,
            InvoiceLineInsert {
                invoice_id: 83,
                trade_id: Some(41),
                net_id: None,
                rate_paise: 15_200_000,
                amount_p: 1_234_567,
            }
        )]
    );
}

#[test]
fn invoice_net_line_one_per_net() {
    let store = FakeStore::default();
    write(&store, &net_line(5)).unwrap();
    let err = write(&store, &net_line(5)).unwrap_err();
    assert_eq!((err.code(), err.name()), (2019, "INVOICE_STATE"));
    let for_net: Vec<_> = store
        .lines()
        .into_iter()
        .filter(|(_, l)| l.net_id == Some(5))
        .collect();
    assert_eq!(for_net.len(), 1);
    // Another net and per-trade lines are not limited by `ux_inv_line_net`.
    write(&store, &net_line(6)).unwrap();
    write(&store, &trade_line(41, 10)).unwrap();
    write(&store, &trade_line(42, 10)).unwrap();
    assert_eq!(store.lines().len(), 4);
}
