//! G1: no code outside M21 can mint, clone, deserialize or default a `GatedRow`, proven by trybuild
//! cases in `tests/handoff/ui/` and a source scan for struct literals (04-lld/06-delta-v032-data.md
//! "GatedRow"; ADR-021).

use crate::lint::{gated_row_literals, root, scan_text};

#[test]
fn gated_row_trybuild_no_mint_outside_m21() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/handoff/ui/pass.rs");
    for case in ["mint", "clone", "deserialize", "default"] {
        cases.compile_fail(format!("tests/handoff/ui/{case}.rs"));
    }
    drop(cases);

    let hits = gated_row_literals(&root());
    assert!(
        hits.is_empty(),
        "struct literal outside src/handoff: {hits:?}"
    );
}

#[test]
fn scanner_normalises_crlf() {
    // Built at run time so this source line is not a lock clause itself.
    let sql = ["select id ", "from", " outbox where id = 1 for update"].concat();
    let unix = scan_text(&format!("{sql}\n{sql}\n"), "t");
    let dos = scan_text(&format!("{sql}\r\n{sql}\r\n"), "t");
    assert_eq!(unix.len(), 2);
    assert_eq!(dos.len(), 2);
    assert!(dos.iter().all(|l| l.table == "outbox" && !l.share));
}
