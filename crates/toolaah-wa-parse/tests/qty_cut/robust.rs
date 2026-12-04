//! U2.34: `parse_qty_cut` never panics, on overflowing numbers or on any text.

use proptest::prelude::*;
use toolaah_ports::ParseCtx;
use toolaah_types::Qty;

use super::parsed;

#[test]
fn qty_cut_overflow_is_unsure() {
    let ctx = ParseCtx::default();
    let intent = parsed("cut 99999999999999999999 kg mcx 1", &ctx);
    assert!(
        intent
            .as_ref()
            .is_some_and(|i| i.unsure_fields.contains(&"qty".to_owned())),
        "{intent:?}"
    );
    assert_eq!(intent.and_then(|i| i.qty), None);

    let intent = parsed("cut 35 kg mcx 99999999999999999999", &ctx);
    assert!(
        intent
            .as_ref()
            .is_some_and(|i| i.unsure_fields.contains(&"mcx".to_owned())),
        "{intent:?}"
    );
    assert_eq!(intent.and_then(|i| i.mcx), None);

    // The largest qty that fits i64 at 1e-4, and one past it.
    let max = i64::MAX / 10_000;
    let intent = parsed(&format!("cut {max} kg mcx 1"), &ctx);
    assert_eq!(intent.and_then(|i| i.qty), Some(Qty::from_e4(max * 10_000)));
    let past = format!("cut {} kg mcx 1", i64::MAX);
    assert!(parsed(&past, &ctx).is_some_and(|i| i.qty.is_none()));
}

#[test]
fn qty_cut_odd_text_no_panic() {
    let ctx = ParseCtx::default();
    for text in [
        "cut ١٠ kg",
        "cut １０ kg mcx ₹",
        "cut 3.5.5 kg mcx 1..2",
        "cut ,,, kg @@@ ₹₹ rs",
        "cut 35 kg mcx ,1",
        "🙏 cut 🙏 35🙏kg 🙏 @🙏152739",
        "CUT ẞ İ 35 KG",
        "cut --- 35 -- kg",
        "cut -",
    ] {
        assert!(
            parsed(text, &ctx).is_some_and(|i| i.kind.as_deref() == Some("qty_cut")),
            "case {text:?}"
        );
    }
    assert!(parsed("-", &ctx).is_none());
    let digits = "9".repeat(4000);
    assert!(parsed(&format!("cut {digits} kg mcx {digits}"), &ctx).is_none());
    let digits = "9".repeat(2000);
    let intent = parsed(&format!("cut {digits} kg mcx {digits}"), &ctx);
    assert_eq!(
        intent.map(|i| i.unsure_fields),
        Some(vec!["qty".to_owned(), "mcx".to_owned()])
    );
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "[0-9 a-zA-Z@₹\\t\\n.,-]{0,64}",
        "((cut|sq off|less|mcx|rate|at|@|rs|₹|kg|g|-|,|\\.|[0-9]{1,24}) ?){0,16}",
        "(?s).{0,1024}",
    ]
}

proptest! {
    #[test]
    fn qty_cut_proptest_no_panic(text in any_text(), reply in proptest::option::of(any::<String>())) {
        let mut ctx = ParseCtx::default();
        ctx.reply_to_msg_id = reply;
        if let Some(intent) = parsed(&text, &ctx) {
            prop_assert_eq!(intent.kind.as_deref(), Some("qty_cut"));
            prop_assert_eq!(intent.reply_to_msg_id, ctx.reply_to_msg_id);
        }
    }
}
