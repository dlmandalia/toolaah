//! U2.43 M22 `client_confirm` tests: AMS "Order Confirmed" body and one-txn enqueue
//! (AT-FR-73-a, AT-FR-131-a; 04-lld/07-delta-v038-confirm.md §2, 06-delta-v032-data.md §2).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); fns returning it trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod support;

use std::fmt::Debug;

use toolaah_notify::client_confirm::{
    ClientConfirmInput, DEFAULT_PAYABLE_WORDING, Enqueued, body, enqueue,
};
use toolaah_ports::{Error, ErrorCode, Side};
use toolaah_types::{Money, Qty, TradeId};

use support::{Call, FakeOutbox, FakePayable, gold_100gm, s111};

/// §2.1 of 04-lld/07-delta-v038-confirm.md, copied byte for byte.
const S111_BODY: &str = "Order Confirmed:

*Religo Ventures LLP*

Client Name:  SUSHWANI JEWELLERS
Product Name:  SILVER
Reference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)
Premium:  *-₹300 / 1 KG*
Product Quantity:  *955 Kg/ 32 Peti*
Buy/Sell Type:  Buy

Time:27-11-26_01:08:05 PM

*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹15,07,96,513*

Thank You & Regards,
Religo Ventures LLP";

/// §2.2 of 04-lld/07-delta-v038-confirm.md with the example name and time filled in.
const GOLD_BODY: &str = "Order Confirmed:

*Religo Ventures LLP*

Client Name:  EXAMPLE GOLD CLIENT
Product Name:  GOLD
Reference Rate (MCX):  *₹1,28,700 / 10 GM* (excl. GST)
Premium:  *-₹200 / 10 GM*
Product Quantity:  *100 GM*
Buy/Sell Type:  Buy

Time:28-11-26_09:30:00 AM

*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹13,22,265*

Thank You & Regards,
Religo Ventures LLP";

fn assert_no_removed_lines(text: &str) {
    assert!(!text.contains("Rate Applied"), "{text}");
    assert!(!text.contains("Transaction No"), "{text}");
    assert!(!text.contains("Round"), "{text}");
}

/// One change to a valid input.
type Edit = fn(&mut ClientConfirmInput);

/// Asserts a typed `VALIDATION` error with a `FieldErr` at `path`, and that no value came back.
fn assert_validation<T: Debug>(res: Result<T, Error>, path: &str) {
    match res {
        Ok(v) => panic!("expected VALIDATION at {path}, got Ok({v:?})"),
        Err(e) => {
            assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
            assert!(
                e.fields.iter().any(|f| f.path == path),
                "no field {path} in {e:?}"
            );
        }
    }
}

#[test]
fn s111_body_exact() {
    let pay = FakePayable::default();
    let text = body(&s111(), &pay).expect("s111 body");
    assert_eq!(text, S111_BODY);
    assert!(!text.ends_with('\n'));
    assert_no_removed_lines(&text);
}

#[test]
fn gold_100gm_body_exact() {
    let pay = FakePayable::default();
    let text = body(&gold_100gm(), &pay).expect("gold body");
    assert_eq!(text, GOLD_BODY);
    assert!(text.contains("Product Quantity:  *100 GM*\n"));
    assert!(!text.contains("Peti"));
    assert!(!text.contains("/ 1 KG"));
    assert!(text.contains("*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹13,22,265*"));
    // bill = (100 / 10) x 1,28,500 INR, in paise.
    assert_eq!(*pay.calls.borrow(), vec![(128_500_000, 1000)]);
    assert_no_removed_lines(&text);
}

#[test]
fn at_fr_131_a() {
    assert_eq!(
        DEFAULT_PAYABLE_WORDING,
        "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*"
    );
    let pay = FakePayable::default();
    let text = body(&s111(), &pay).expect("s111 body");
    assert!(text.contains("*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹15,07,96,513*"));
    assert_eq!(*pay.calls.borrow(), vec![(14_654_666_000, 1000)]);

    // A changed wording is used as given; the amount is unchanged (FR-131).
    let mut input = s111();
    input.payable_wording = "Pay <amount> after TDS <rate>".to_owned();
    input.tds_ppm = 500;
    let pay = FakePayable::default();
    let text = body(&input, &pay).expect("custom wording");
    assert!(
        text.contains("\n\nPay 15,08,69,787 after TDS 0.05%\n\n"),
        "{text}"
    );
    assert_eq!(*pay.calls.borrow(), vec![(14_654_666_000, 500)]);
}

#[test]
fn excl_gst_off_drops_suffix() {
    let mut input = s111();
    input.excl_gst = false;
    let text = body(&input, &FakePayable::default()).expect("body");
    assert!(
        text.contains("\nReference Rate (MCX):  *₹1,53,752 / 1 KG*\n"),
        "{text}"
    );
    assert!(text.contains("\nPremium:  *-₹300 / 1 KG*\n"), "{text}");
    assert!(!text.contains("(excl. GST)"), "{text}");
}

#[test]
fn client_sell_confirm_no_payable_line() {
    let mut input = s111();
    input.side = Side::Sell;
    let pay = FakePayable::default();
    let text = body(&input, &pay).expect("sell body");
    assert!(text.contains("\nBuy/Sell Type:  Sell\n"), "{text}");
    assert!(!text.contains("RTGS PAYABLE"), "{text}");
    assert!(
        text.contains("\nTime:27-11-26_01:08:05 PM\n\nThank You & Regards,\nReligo Ventures LLP"),
        "{text}"
    );
    assert!(text.ends_with("Religo Ventures LLP"));
    assert!(pay.calls.borrow().is_empty());
}

#[test]
fn at_fr_73_a() {
    let mut outbox = FakeOutbox::default();
    let pay = FakePayable::default();
    let input = s111();
    let numbers = ["+919800000001", "+919800000002", "  +919800000001  "];
    let res = enqueue(TradeId::new(111), &input, &numbers, &pay, &mut outbox);
    assert_eq!(res.expect("enqueue"), Enqueued::Queued(2));
    let tos: Vec<&str> = outbox.committed.iter().map(|r| r.to.as_str()).collect();
    assert_eq!(tos, vec!["+919800000001", "+919800000002"]);
    assert!(outbox.committed.iter().all(|r| r.text == S111_BODY));
    assert!(
        outbox
            .committed
            .iter()
            .all(|r| r.trade_id == TradeId::new(111))
    );
    assert_eq!(pay.calls.borrow().len(), 1);
}

#[test]
fn all_n_numbers_one_handoff_txn() {
    let numbers = ["+911", "+912", "+913"];
    let mut outbox = FakeOutbox::default();
    let res = enqueue(
        TradeId::new(7),
        &s111(),
        &numbers,
        &FakePayable::default(),
        &mut outbox,
    );
    assert_eq!(res.expect("enqueue"), Enqueued::Queued(3));
    assert_eq!(outbox.count(&Call::Begin), 1);
    assert_eq!(outbox.count(&Call::Insert), 3);
    assert_eq!(outbox.count(&Call::Commit), 1);
    assert_eq!(outbox.count(&Call::Rollback), 0);
    assert_eq!(outbox.committed.len(), 3);

    // The 3rd insert fails: rolled back, nothing committed.
    let mut outbox = FakeOutbox {
        fail_on_insert: Some(3),
        ..FakeOutbox::default()
    };
    let res = enqueue(
        TradeId::new(8),
        &s111(),
        &numbers,
        &FakePayable::default(),
        &mut outbox,
    );
    assert!(res.is_err());
    assert!(outbox.committed.is_empty());
    assert_eq!(outbox.count(&Call::Commit), 0);
    assert_eq!(outbox.count(&Call::Rollback), 1);

    // No saved numbers: 0 rows, Ok.
    let mut outbox = FakeOutbox::default();
    let res = enqueue(
        TradeId::new(9),
        &s111(),
        &[],
        &FakePayable::default(),
        &mut outbox,
    );
    assert_eq!(res.expect("empty"), Enqueued::Queued(0));
    assert!(outbox.committed.is_empty());
}

#[test]
fn second_enqueue_same_trade_writes_nothing() {
    let numbers = ["+911", "+912"];
    let mut outbox = FakeOutbox::default();
    let pay = FakePayable::default();
    let first = enqueue(TradeId::new(5), &s111(), &numbers, &pay, &mut outbox);
    assert_eq!(first.expect("first"), Enqueued::Queued(2));
    let second = enqueue(TradeId::new(5), &s111(), &numbers, &pay, &mut outbox);
    assert_eq!(second.expect("second"), Enqueued::AlreadyQueued);
    assert_eq!(outbox.committed.len(), 2);
    assert_eq!(outbox.count(&Call::Insert), 2);
    assert_eq!(outbox.count(&Call::Commit), 1);
}

#[test]
fn invalid_input_typed_before_any_call() {
    let cases: Vec<(Edit, &str)> = vec![
        (|i| i.client_name = "  ".to_owned(), "client_name"),
        (|i| i.product_name = String::new(), "product_name"),
        (|i| i.qty = Qty::from_e4(0), "qty"),
        (|i| i.time.hour = 24, "time.hour"),
        (|i| i.time.month = 13, "time.month"),
        // 31 November does not exist.
        (|i| i.time.day = 31, "time.day"),
        (|i| i.time.minute = 60, "time.minute"),
        (|i| i.time.second = 60, "time.second"),
        (|i| i.client_name = "X".repeat(5000), "text"),
    ];
    for (edit, path) in cases {
        let mut input = s111();
        edit(&mut input);
        let pay = FakePayable::default();
        let mut outbox = FakeOutbox::default();
        assert_validation(
            enqueue(TradeId::new(1), &input, &["+911"], &pay, &mut outbox),
            path,
        );
        assert!(outbox.calls.is_empty(), "{path}");
        if path != "text" {
            assert!(pay.calls.borrow().is_empty(), "{path}");
        }
    }

    // Blank number: typed, no outbox call.
    let mut outbox = FakeOutbox::default();
    assert_validation(
        enqueue(
            TradeId::new(1),
            &s111(),
            &["+911", " "],
            &FakePayable::default(),
            &mut outbox,
        ),
        "numbers[1]",
    );
    assert!(outbox.calls.is_empty());

    // Payable error: typed, no outbox call.
    let mut input = s111();
    input.tds_ppm = 2_000_000;
    let mut outbox = FakeOutbox::default();
    assert_validation(
        enqueue(
            TradeId::new(1),
            &input,
            &["+911"],
            &FakePayable::default(),
            &mut outbox,
        ),
        "payable",
    );
    assert!(outbox.calls.is_empty());
}

#[test]
fn peti_defaults_and_non_whole_values() {
    // No entered peti: ceil(955 / 30) = 32; positive premium has no sign; fractional kg trimmed.
    let mut input = s111();
    input.peti = None;
    input.premium_paise = Money::from_paise(10_000);
    input.mcx_paise = Money::from_paise(15_375_250);
    input.qty = Qty::from_e4(605_000);
    input.side = Side::Sell;
    let text = body(&input, &FakePayable::default()).expect("body");
    assert!(
        text.contains("\nReference Rate (MCX):  *₹1,53,752.50 / 1 KG* (excl. GST)\n"),
        "{text}"
    );
    assert!(text.contains("\nPremium:  *₹100 / 1 KG*\n"), "{text}");
    assert!(
        text.contains("\nProduct Quantity:  *60.5 Kg/ 3 Peti*\n"),
        "{text}"
    );

    let mut input = s111();
    input.peti = None;
    input.qty = Qty::from_e4(60 * 10_000);
    input.time.hour = 0;
    let text = body(&input, &FakePayable::default()).expect("body");
    assert!(text.contains("*60 Kg/ 2 Peti*"), "{text}");
    assert!(text.contains("\nTime:27-11-26_12:08:05 AM\n"), "{text}");
}
