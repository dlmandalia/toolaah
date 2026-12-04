//! U2.38 M16 `do_number` tests: DO edit burns its number and gives the next `-Rn` suffix on the same
//! base, never reused (02-prd FR-99, AT-FR-99-a; 07-test-plan GC-05e).

use toolaah_do::do_number::{DoNumber, DoNumberBook, DoNumberError, NumberState};

fn rev(base: u64, k: u32) -> DoNumber {
    let mut book = DoNumberBook::new();
    let mut n = book.issue(base).unwrap();
    for _ in 0..k {
        n = book.edit(n).unwrap();
    }
    n
}

/// AT-FR-99-a: edit DO 77 gives 77-R1, again 77-R2; 77 is never reused.
#[test]
fn at_fr_99_a() {
    let mut book = DoNumberBook::new();
    let n77 = book.issue(77).unwrap();
    assert_eq!(n77, DoNumber::base(77));

    let r1 = book.edit(n77).unwrap();
    assert_eq!(r1.base_no(), 77);
    assert_eq!(r1.rev(), 1);
    assert_eq!(r1.to_string(), "77-R1");

    let r2 = book.edit(r1).unwrap();
    assert_eq!(r2.base_no(), 77);
    assert_eq!(r2.rev(), 2);
    assert_eq!(r2.to_string(), "77-R2");

    assert_eq!(book.state(n77), Some(NumberState::Burned));
    assert_eq!(book.state(r1), Some(NumberState::Burned));
    assert_eq!(book.state(r2), Some(NumberState::Issued));

    let before = book.clone();
    assert_eq!(book.issue(77), Err(DoNumberError::SeriesConflict(n77)));
    assert_eq!(book, before);
}

/// GC-05e: 78 -> 78-R1 -> 78-R2; the base and burned suffixes are never reused.
#[test]
#[allow(non_snake_case)]
fn do_edit_78_to_78_R1_to_78_R2_base_not_reused() {
    let mut book = DoNumberBook::new();
    let n78 = book.issue(78).unwrap();
    assert_eq!(n78.to_string(), "78");
    let r1 = book.edit(n78).unwrap();
    assert_eq!(r1.to_string(), "78-R1");
    let r2 = book.edit(r1).unwrap();
    assert_eq!(r2.to_string(), "78-R2");

    let before = book.clone();
    assert_eq!(book.issue(78), Err(DoNumberError::SeriesConflict(n78)));
    assert_eq!(book, before);

    let before = book.clone();
    assert_eq!(book.edit(n78), Err(DoNumberError::SeriesConflict(n78)));
    assert_eq!(book, before);

    let before = book.clone();
    assert_eq!(book.edit(r1), Err(DoNumberError::SeriesConflict(r1)));
    assert_eq!(book, before);

    assert_eq!(book.state(n78), Some(NumberState::Burned));
    assert_eq!(book.state(r1), Some(NumberState::Burned));
    assert_eq!(book.state(r2), Some(NumberState::Issued));
}

#[test]
fn edit_unlisted_is_not_issued_and_writes_nothing() {
    let mut book = DoNumberBook::new();
    let before = book.clone();
    assert_eq!(
        book.edit(DoNumber::base(5)),
        Err(DoNumberError::NotIssued(DoNumber::base(5)))
    );
    assert_eq!(book, before);

    book.issue(5).unwrap();
    let r3 = rev(5, 3);
    let before = book.clone();
    assert_eq!(book.edit(r3), Err(DoNumberError::NotIssued(r3)));
    assert_eq!(book, before);
    assert_eq!(book.state(r3), None);
}

#[test]
fn two_bases_get_independent_suffixes() {
    let mut book = DoNumberBook::new();
    let n78 = book.issue(78).unwrap();
    let n79 = book.issue(79).unwrap();

    let a1 = book.edit(n78).unwrap();
    let a2 = book.edit(a1).unwrap();
    let b1 = book.edit(n79).unwrap();
    assert_eq!(a2.to_string(), "78-R2");
    assert_eq!(b1.to_string(), "79-R1");
    assert_eq!(book.state(n79), Some(NumberState::Burned));
    assert_eq!(book.state(b1), Some(NumberState::Issued));
    assert_eq!(book.state(a2), Some(NumberState::Issued));
}

#[test]
fn issue_refuses_any_listed_base() {
    let mut book = DoNumberBook::new();
    let n = book.issue(90).unwrap();
    let before = book.clone();
    assert_eq!(book.issue(90), Err(DoNumberError::SeriesConflict(n)));
    assert_eq!(book, before);
    assert_eq!(book.state(DoNumber::base(91)), None);
    assert_eq!(DoNumberBook::default(), DoNumberBook::new());
}

#[test]
fn errors_display_the_number() {
    let r1 = rev(78, 1);
    assert_eq!(
        DoNumberError::SeriesConflict(r1).to_string(),
        "SERIES_CONFLICT: DO number 78-R1 already issued or burned"
    );
    assert_eq!(
        DoNumberError::NotIssued(r1).to_string(),
        "DO number 78-R1 is not issued"
    );
    let e: &dyn std::error::Error = &DoNumberError::NotIssued(r1);
    assert!(e.source().is_none());
}
