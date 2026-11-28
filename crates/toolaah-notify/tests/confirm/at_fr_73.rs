//! FR-73: confirm a trade to every saved number of the party, buy and sell (AT-FR-73-a).

use toolaah_notify::confirm::{ConfirmMsg, confirmation, confirmations};
use toolaah_ports::Side;
use toolaah_types::Money;

use crate::trade;

#[test]
fn at_fr_73_a_confirm_every_saved_number_buy_and_sell() {
    let numbers = ["+911111111111", " +912222222222 ", "+911111111111"];
    for (side, text) in [
        (
            Side::Buy,
            "Trade confirmed: we buy 1 kg from you.\nRef: T-0001\nPremium: Rs 1234.56",
        ),
        (
            Side::Sell,
            "Trade confirmed: we sell 1 kg to you.\nRef: T-0001\nPremium: Rs 1234.56",
        ),
    ] {
        let mut t = trade(side, "T-0001", 10_000, "kg");
        t.premium_paise = Some(Money::from_paise(123_456));
        t.mcx_paise = None;
        let msgs = confirmations(&t, &numbers).unwrap();
        assert_eq!(
            msgs,
            vec![
                ConfirmMsg {
                    to: "+911111111111".into(),
                    text: text.into(),
                },
                ConfirmMsg {
                    to: "+912222222222".into(),
                    text: text.into(),
                },
            ]
        );
    }
}

#[test]
fn confirm_all_seven_price_lines_in_order() {
    let mut t = trade(Side::Sell, "T-0002", 12_345, "g");
    t.premium_paise = Some(Money::from_paise(-150));
    t.mcx_paise = Some(Money::from_paise(5));
    t.gst_incl_price_paise = Some(Money::from_paise(0));
    t.duty_inr_per_unit_paise = Some(Money::from_paise(123_456));
    t.spot_usd_oz_e4 = Some(23_456_700);
    t.spot_prem_usd_oz_e4 = Some(-5_000);
    t.fx_usd_inr_e4 = Some(835_000);
    assert_eq!(
        confirmation(&t).unwrap(),
        "Trade confirmed: we sell 1.2345 g to you.\nRef: T-0002\nPremium: Rs -1.50\nMCX: Rs 0.05\n\
         GST-incl price: Rs 0.00\nDuty per unit: Rs 1234.56\nSpot: USD 2345.67/oz\n\
         Spot premium: USD -0.5/oz\nUSD/INR: 83.5"
    );
}

#[test]
fn confirm_number_formats_at_i64_extremes() {
    let mut t = trade(Side::Buy, "T-0003", i64::MAX, "g");
    t.premium_paise = Some(Money::from_paise(i64::MIN));
    t.spot_usd_oz_e4 = Some(i64::MIN);
    t.fx_usd_inr_e4 = Some(-12_345);
    assert_eq!(
        confirmation(&t).unwrap(),
        "Trade confirmed: we buy 922337203685477.5807 g from you.\nRef: T-0003\n\
         Premium: Rs -92233720368547758.08\nSpot: USD -922337203685477.5808/oz\nUSD/INR: -1.2345"
    );
}

#[test]
fn confirm_trims_ref_unit_and_numbers() {
    let t = trade(Side::Buy, "  T-0004 ", 5_000, " kg ");
    let msgs = confirmations(&t, &["  +913333333333", "+913333333333  "]).unwrap();
    assert_eq!(
        msgs,
        vec![ConfirmMsg {
            to: "+913333333333".into(),
            text: "Trade confirmed: we buy 0.5 kg from you.\nRef: T-0004".into(),
        }]
    );
}

#[test]
fn confirm_no_numbers_gives_no_messages() {
    let t = trade(Side::Buy, "T-0005", 10_000, "kg");
    assert_eq!(confirmations(&t, &[]).unwrap(), vec![]);
}
