//! CR-165: `premium_paise` reads a group reply as a rupee premium per kg and gives integer paise.

use toolaah_wa_flow::qty_cut::premium_paise;

#[test]
fn premium_paise_reads_rupees_into_paise() {
    for (text, want) in [
        ("300", 30_000),
        ("₹300", 30_000),
        ("₹ 300.5", 30_050),
        ("rs 300.50", 30_050),
        ("Rs300", 30_000),
        ("  RS 7.05 ", 705),
        ("-12", -1_200),
        ("0", 0),
        ("92233720368547758.07", i64::MAX),
    ] {
        assert_eq!(premium_paise(text), Some(want), "{text:?}");
    }
}

#[test]
fn premium_paise_refuses_anything_else() {
    for text in [
        "300.555",
        "3 00",
        "ok",
        "",
        "   ",
        "let me check with the party first",
        "300.",
        ".5",
        "+300",
        "- 12",
        "₹  300",
        "rs",
        "300 rs",
        // i64 overflow: x 100, then the decimals, then the digits themselves.
        "92233720368547759",
        "92233720368547758.08",
        "92233720368547758070",
    ] {
        assert_eq!(premium_paise(text), None, "{text:?}");
    }
}
