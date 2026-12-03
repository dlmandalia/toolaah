//! Typed errors: bad payloads are `VALIDATION` with zero seam calls; seam failures are
//! `INTERNAL` and stop the operation (04-lld/01-budgets-edge M27; 01-budgets-common §2).

use toolaah_ports::ErrorCode;
use toolaah_sheet::mirror::{Access, Mirror, Principal};

use crate::fake::{Call, FakeSheet, Kind, block_on, core};

fn rows_json(n: usize) -> String {
    let rows: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"id":"R-{i}","cells":["secret-cell-{i}"]}}"#))
        .collect();
    format!(r#"{{"tab":"trades","rows":[{}]}}"#, rows.join(","))
}

#[test]
fn mirror_errors_typed_zero_writes() {
    let invalid: &[(&str, &str)] = &[
        ("not json", "not JSON at all"),
        ("truncated json", r#"{"tab":"trades","rows":["#),
        ("top level array", r#"[1,2]"#),
        ("missing rows", r#"{"tab":"trades"}"#),
        ("missing tab", r#"{"rows":[]}"#),
        ("rows not array", r#"{"tab":"trades","rows":"secret-cell"}"#),
        (
            "cell not string",
            r#"{"tab":"t","rows":[{"id":"A","cells":[7]}]}"#,
        ),
        ("unknown top field", r#"{"tab":"t","rows":[],"extra":1}"#),
        (
            "unknown row field",
            r#"{"tab":"t","rows":[{"id":"A","cells":[],"x":1}]}"#,
        ),
        ("empty tab", r#"{"tab":"","rows":[]}"#),
        ("blank tab", r#"{"tab":"  \t","rows":[]}"#),
        (
            "empty id",
            r#"{"tab":"t","rows":[{"id":"","cells":["a"]}]}"#,
        ),
        (
            "duplicate id",
            r#"{"tab":"t","rows":[{"id":"A","cells":["a"]},{"id":"A","cells":["b"]}]}"#,
        ),
    ];
    for (case, payload) in invalid {
        let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
        let mirror = Mirror::new(sheet.clone(), core());
        let err = block_on(mirror.mirror((*payload).to_owned())).expect_err(case);
        assert_eq!(err.code, ErrorCode::Validation, "{case}");
        assert!(!err.fields.is_empty(), "{case}: no FieldErr");
        assert!(
            !err.detail.contains("secret-cell"),
            "{case}: detail echoes cells"
        );
        assert_eq!(sheet.calls(), vec![], "{case}: seam was called");
    }

    // The failing paths are named.
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    let mirror = Mirror::new(sheet.clone(), core());
    let dup =
        r#"{"tab":"t","rows":[{"id":"A","cells":[]},{"id":"","cells":[]},{"id":"A","cells":[]}]}"#;
    let err = block_on(mirror.mirror(dup.to_owned())).expect_err("dup");
    let paths: Vec<&str> = err.fields.iter().map(|f| f.path.as_ref()).collect();
    assert!(paths.contains(&"rows[1].id"), "{paths:?}");
    assert!(paths.contains(&"rows[2].id"), "{paths:?}");
    let err = block_on(mirror.mirror(r#"{"tab":" ","rows":[]}"#.to_owned())).expect_err("tab");
    assert_eq!(err.fields[0].path, "tab");

    // Listing access fails: INTERNAL, zero writes, zero access changes.
    let person = Principal::Person("p@example.test".to_owned());
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit), (person.clone(), Access::Edit)]);
    sheet.fail_on(Kind::ListAccess, 0);
    let mirror = Mirror::new(sheet.clone(), core());
    let err = block_on(mirror.mirror(rows_json(3))).expect_err("list access");
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(sheet.calls(), vec![Call::ListAccess]);
    assert_eq!(sheet.access_of(&person), Access::Edit);
    sheet.fail_on(Kind::ListAccess, 1);
    let err = block_on(mirror.switch_off_bots()).expect_err("list access");
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(sheet.calls(), vec![Call::ListAccess, Call::ListAccess]);

    // Setting access fails: INTERNAL, no writes after it.
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit), (person.clone(), Access::Edit)]);
    sheet.fail_on(Kind::SetAccess, 0);
    let mirror = Mirror::new(sheet.clone(), core());
    let err = block_on(mirror.mirror(rows_json(3))).expect_err("set access");
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(sheet.writes(), Vec::<usize>::new());
    assert_eq!(
        sheet.calls().last(),
        Some(&Call::SetAccess(person.clone(), Access::Read))
    );

    // The second write fails: INTERNAL, no call after it, detail has no cell contents.
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    sheet.fail_on(Kind::Write, 1);
    let mirror = Mirror::new(sheet.clone(), core());
    let err = block_on(mirror.mirror(rows_json(1200))).expect_err("write");
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(!err.detail.contains("secret-cell"));
    assert_eq!(sheet.writes(), vec![500, 500]);
    assert!(matches!(sheet.calls().last(), Some(Call::Write { .. })));
}
