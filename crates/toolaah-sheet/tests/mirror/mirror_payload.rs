//! Strict JSON for the provisional `sheet_mirror` payload: escapes decode, keys may come in any
//! order, and anything outside the shape is `VALIDATION` with zero seam calls (FR-106).

use toolaah_ports::ErrorCode;
use toolaah_sheet::mirror::{Access, Mirror};

use crate::fake::{FakeSheet, block_on, core, row};

#[test]
fn mirror_payload_strict_json_decodes_escapes() {
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    let mirror = Mirror::new(sheet.clone(), core());
    let payload = concat!(
        " \r\n\t{ \"rows\" : [ { \"cells\" : [ ",
        r#""q\"b\\s\/", "\b\f\n\r\t", "\u00e9\u20AC", "\ud83d\ude00", "", "naïve ₹""#,
        " ] , \"id\" : \"A-1\" } ] , \"tab\" : \"t\\u0061b\" } \n"
    );

    assert_eq!(block_on(mirror.mirror(payload.to_owned())), Ok(()));
    assert_eq!(
        sheet.rows("tab"),
        vec![row(
            "A-1",
            &[
                "q\"b\\s/",
                "\u{8}\u{c}\n\r\t",
                "é€",
                "\u{1F600}",
                "",
                "naïve ₹"
            ]
        )]
    );
}

#[test]
fn mirror_payload_rejects_non_strict_json() {
    let invalid: &[(&str, &str)] = &[
        ("empty", ""),
        ("whitespace", " \n"),
        ("trailing data", r#"{"tab":"t","rows":[]} x"#),
        ("two objects", r#"{"tab":"t","rows":[]}{}"#),
        ("trailing comma object", r#"{"tab":"t","rows":[],}"#),
        (
            "trailing comma rows",
            r#"{"tab":"t","rows":[{"id":"A","cells":[]},]}"#,
        ),
        (
            "trailing comma cells",
            r#"{"tab":"t","rows":[{"id":"A","cells":["a",]}]}"#,
        ),
        ("single quotes", r#"{'tab':'t','rows':[]}"#),
        ("bare key", r#"{tab:"t","rows":[]}"#),
        ("missing colon", r#"{"tab" "t","rows":[]}"#),
        ("duplicate tab", r#"{"tab":"t","tab":"u","rows":[]}"#),
        ("duplicate rows", r#"{"tab":"t","rows":[],"rows":[]}"#),
        (
            "duplicate id key",
            r#"{"tab":"t","rows":[{"id":"A","id":"B","cells":[]}]}"#,
        ),
        (
            "duplicate cells key",
            r#"{"tab":"t","rows":[{"id":"A","cells":[],"cells":[]}]}"#,
        ),
        ("missing id", r#"{"tab":"t","rows":[{"cells":[]}]}"#),
        ("missing cells", r#"{"tab":"t","rows":[{"id":"A"}]}"#),
        ("null tab", r#"{"tab":null,"rows":[]}"#),
        ("number id", r#"{"tab":"t","rows":[{"id":1,"cells":[]}]}"#),
        (
            "nested cells",
            r#"{"tab":"t","rows":[{"id":"A","cells":[["a"]]}]}"#,
        ),
        ("row not object", r#"{"tab":"t","rows":["A"]}"#),
        ("unknown escape", r#"{"tab":"t\x","rows":[]}"#),
        ("raw newline", "{\"tab\":\"t\nb\",\"rows\":[]}"),
        ("raw control", "{\"tab\":\"t\u{1}\",\"rows\":[]}"),
        ("short unicode escape", r#"{"tab":"\u12","rows":[]}"#),
        ("signed unicode escape", r#"{"tab":"\u+123","rows":[]}"#),
        ("lone high surrogate", r#"{"tab":"\ud83d","rows":[]}"#),
        ("high then plain char", r#"{"tab":"\ud83dA","rows":[]}"#),
        ("high then non-low", r#"{"tab":"\ud83d\u0041","rows":[]}"#),
        ("lone low surrogate", r#"{"tab":"\ude00","rows":[]}"#),
        ("unterminated string", r#"{"tab":"t"#),
    ];
    for (case, payload) in invalid {
        let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
        let mirror = Mirror::new(sheet.clone(), core());
        let err = block_on(mirror.mirror((*payload).to_owned())).expect_err(case);
        assert_eq!(err.code, ErrorCode::Validation, "{case}");
        assert!(!err.fields.is_empty(), "{case}: no FieldErr");
        assert_eq!(sheet.calls(), vec![], "{case}: seam was called");
    }

    // The failing path is named down to the cell.
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    let mirror = Mirror::new(sheet.clone(), core());
    let bad_cell = r#"{"tab":"t","rows":[{"id":"A","cells":[]},{"id":"B","cells":["a",7]}]}"#;
    let err = block_on(mirror.mirror(bad_cell.to_owned())).expect_err("cell");
    assert_eq!(err.fields[0].path, "rows[1].cells[1]");
    let err = block_on(mirror.mirror(r#"{"rows":[]}"#.to_owned())).expect_err("tab");
    assert_eq!(err.fields[0].path, "tab");
}
