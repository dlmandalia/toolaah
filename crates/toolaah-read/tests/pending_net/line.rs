//! The api §7 working line: merge of the non-member line with the net term, the identity, the
//! `netted` display rule and checked overflow.

use toolaah_read::pending_net::{NetReport, WorkingLine};

use crate::{Row, golden_rows};

#[test]
fn pending_net_golden_g61_7_working_line() {
    let report = NetReport::from_rows(golden_rows());
    let net = &report.sections[0].lines[0].total;
    let line = WorkingLine::merge(0, 0, 0, Some(net)).unwrap();
    assert_eq!(
        line,
        WorkingLine {
            booked: 100_000,
            delivered: 97_000,
            netted: 1_000,
            pending: 2_000,
        }
    );
    assert!(line.identity_holds());
    assert_eq!(line.netted_shown(), Some(1_000));
    // Section and grand come from their own sets and read the same here.
    for net in [&report.sections[0].total, &report.grand[0]] {
        let level = WorkingLine::merge(0, 0, 0, Some(net)).unwrap();
        assert_eq!(level, line);
        assert!(level.identity_holds());
    }
}

#[test]
fn pending_net_combined_with_non_members() {
    let report = NetReport::from_rows(golden_rows());
    let net = &report.sections[0].lines[0].total;
    let line = WorkingLine::merge(30_000, 10_000, 20_000, Some(net)).unwrap();
    assert_eq!(
        line,
        WorkingLine {
            booked: 130_000,
            delivered: 107_000,
            netted: 1_000,
            pending: 22_000,
        }
    );
    assert!(line.identity_holds());
    assert_eq!(line.netted_shown(), Some(1_000));
}

#[test]
fn pending_net_netted_hidden_when_zero() {
    // One member, qty 5, actual 4.8: short 0.2, all of it still allocated, so netted is 0.
    let net = Row::commodity(1, 1, [50_000, 48_000, 2_000, 0]);
    let line = WorkingLine::merge(0, 0, 0, Some(&net)).unwrap();
    assert_eq!(line.netted, 0);
    assert_eq!(line.pending, 2_000);
    assert_eq!(line.netted_shown(), None);
    assert!(line.identity_holds());
}

#[test]
fn pending_net_no_members_reads_as_today() {
    let line = WorkingLine::merge(30_000, 10_000, 20_000, None).unwrap();
    assert_eq!(
        line,
        WorkingLine {
            booked: 30_000,
            delivered: 10_000,
            netted: 0,
            pending: 20_000,
        }
    );
    assert!(line.identity_holds());
    assert_eq!(line.netted_shown(), None);
}

#[test]
fn pending_net_overflow_is_an_error() {
    let net = Row::commodity(1, 1, [1, 0, 0, 1]);
    assert!(WorkingLine::merge(i64::MAX, 0, 0, Some(&net)).is_err());
    let alloc = Row::commodity(1, 1, [0, 0, 1, 0]);
    assert!(WorkingLine::merge(0, 0, i64::MAX, Some(&alloc)).is_err());
    let delivered = Row::commodity(1, 1, [0, 1, 0, 0]);
    assert!(WorkingLine::merge(0, i64::MAX, 0, Some(&delivered)).is_err());
}

#[test]
fn pending_net_identity_is_checked_not_wrapped() {
    let wrapped = WorkingLine {
        booked: i64::MIN,
        delivered: 1,
        netted: 0,
        pending: i64::MAX,
    };
    // i64::MIN - 1 wraps to i64::MAX; checked arithmetic says the identity fails.
    assert!(!wrapped.identity_holds());
    let off = WorkingLine {
        booked: 10,
        delivered: 5,
        netted: 1,
        pending: 5,
    };
    assert!(!off.identity_holds());
}
