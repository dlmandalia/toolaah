// U2.49 visible tests: a non-production sheet mirror must never be the live sheet (M33 env guard, W6).

use toolaah_sheet::env_guard::{EnvGuardError, check_sheet_mirror};

const LIVE: &str = "1AbCdEfGhIjKlMnOpQrStUvWxYz-live";

#[test]
fn non_prod_same_id_refused() {
    assert_eq!(
        check_sheet_mirror(false, LIVE, LIVE),
        Err(EnvGuardError::MirrorIsLiveSheet)
    );
}

#[test]
fn non_prod_same_id_with_whitespace_refused() {
    assert_eq!(
        check_sheet_mirror(false, &format!("  {LIVE}\n"), &format!("\t{LIVE} ")),
        Err(EnvGuardError::MirrorIsLiveSheet)
    );
}

#[test]
fn non_prod_different_ids_ok() {
    assert_eq!(check_sheet_mirror(false, "1TestCopyMirror", LIVE), Ok(()));
    // Ids are case-sensitive.
    assert_eq!(
        check_sheet_mirror(false, &LIVE.to_uppercase(), LIVE),
        Ok(())
    );
}

#[test]
fn prod_same_id_ok() {
    assert_eq!(check_sheet_mirror(true, LIVE, LIVE), Ok(()));
}

#[test]
fn error_display_has_no_id() {
    let Err(e) = check_sheet_mirror(false, LIVE, LIVE) else {
        panic!("non-production same id must be refused");
    };
    let text = format!("{e} {e:?}");
    assert!(!text.is_empty());
    assert!(!text.contains(LIVE), "{text}");
    assert!(!text.contains("1AbCd"), "{text}");
}
