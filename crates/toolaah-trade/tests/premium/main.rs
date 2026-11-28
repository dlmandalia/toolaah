//! U1.17 premium unit tests: AT-FR-68-a, AT-FR-69-a, AT-FR-10-a (07-test-plan GC-03a/GC-03b),
//! port use against `MockTradeService` and typed zero-write errors.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the mock `return_once` closures; it is allowed in this test target only.
#![allow(clippy::result_large_err)]

mod support;

use toolaah_ports::{
    Error, ErrorCode, MockTradeService, PricingType, Trade, TradePatch, TradeService,
};
use toolaah_trade::premium::{
    PremiumState, check_version, complete_premium, edit_checked, premium_state,
};
use toolaah_types::{Money, Version};

use support::{block_on, ctx, mcx_only, mock_no_calls, trade};

#[test]
fn premium_at_fr_68_a() {
    let t = mcx_only(Version::new(1), 16_953_600);
    let state = premium_state(&t).expect("state");
    assert_eq!(state, PremiumState::Awaiting);
    assert!(state.is_pending());
    assert!(!state.allot_eligible());
    assert_eq!(state.net(), None);

    let mut unfixed = mcx_only(Version::new(1), 16_953_600);
    unfixed.pricing_type = PricingType::UnfixedMcxLater;
    assert_eq!(
        premium_state(&unfixed).expect("state"),
        PremiumState::Awaiting
    );

    for pt in [PricingType::Outright, PricingType::SpotUsd] {
        let mut other = mcx_only(Version::new(1), 16_953_600);
        other.pricing_type = pt;
        let s = premium_state(&other).expect("state");
        assert_eq!(s, PremiumState::Other, "{pt:?}");
        assert!(!s.is_pending());
        assert!(s.allot_eligible());
        assert_eq!(s.net(), None);
    }

    let mut gst = mcx_only(Version::new(1), 16_953_600);
    gst.gst_incl_price_paise = Some(Money::from_paise(17_000_000));
    assert_eq!(premium_state(&gst).expect("state"), PremiumState::Other);

    let no_mcx = trade(PricingType::FixedMcx, Version::new(1));
    assert_eq!(premium_state(&no_mcx).expect("state"), PremiumState::Other);
}

#[test]
fn premium_at_fr_69_a() {
    let current = mcx_only(Version::new(3), 15_932_000);
    let premium = Money::from_paise(-30_000);
    let mut expected_patch = TradePatch::default();
    expected_patch.premium_paise = Some(premium);

    let mut returned = current.clone();
    returned.premium_paise = Some(premium);
    returned.version = Version::new(4);
    let reply = returned.clone();

    let id = current.id;
    let mut mock = MockTradeService::new();
    mock.expect_edit()
        .withf(move |_, i, v, p| *i == id && *v == Version::new(3) && *p == expected_patch)
        .times(1)
        .return_once(move |_, _, _, _| Ok(reply));

    let (edited, net) = block_on(complete_premium(
        &mock,
        &ctx(),
        &current,
        Version::new(3),
        premium,
    ))
    .expect("complete");
    mock.checkpoint();

    assert_eq!(net, Money::from_paise(15_902_000));
    assert_eq!(edited, returned);
    let state = premium_state(&edited).expect("state");
    assert_eq!(
        state,
        PremiumState::Complete {
            net: Money::from_paise(15_902_000)
        }
    );
    assert!(!state.is_pending());
    assert!(state.allot_eligible());
    assert_eq!(state.net(), Some(Money::from_paise(15_902_000)));
}

#[test]
fn premium_at_fr_10_a() {
    let current = mcx_only(Version::new(4), 15_932_000);

    let mut mock = mock_no_calls();
    let err = block_on(edit_checked(
        &mock,
        &ctx(),
        &current,
        Version::new(3),
        TradePatch::default(),
    ))
    .expect_err("stale edit");
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.code.num(), 2001);

    let err = block_on(complete_premium(
        &mock,
        &ctx(),
        &current,
        Version::new(3),
        Money::from_paise(-30_000),
    ))
    .expect_err("stale complete");
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.code.num(), 2001);
    mock.checkpoint();

    let id = current.id;
    let reply = current.clone();
    let mut mock = MockTradeService::new();
    mock.expect_edit()
        .withf(move |_, i, v, p| *i == id && *v == Version::new(4) && *p == TradePatch::default())
        .times(1)
        .return_once(move |_, _, _, _| Ok(reply));
    let edited = block_on(edit_checked(
        &mock,
        &ctx(),
        &current,
        Version::new(4),
        TradePatch::default(),
    ))
    .expect("edit");
    mock.checkpoint();
    assert_eq!(edited, current);

    let stale = Error::new(ErrorCode::VersionStale, "row moved on");
    let sent = stale.clone();
    let mut mock = MockTradeService::new();
    mock.expect_edit()
        .times(1)
        .return_once(move |_, _, _, _| Err(sent));
    let err = block_on(edit_checked(
        &mock,
        &ctx(),
        &current,
        Version::new(4),
        TradePatch::default(),
    ))
    .expect_err("port stale");
    mock.checkpoint();
    assert_eq!(err, stale);
}

#[test]
fn premium_implements_port_against_mock() {
    let state_fn: fn(&Trade) -> Result<PremiumState, Error> = premium_state;
    let version_fn: fn(Version, Version) -> Result<(), Error> = check_version;
    assert!(version_fn(Version::new(2), Version::new(2)).is_ok());
    assert_eq!(
        version_fn(Version::new(2), Version::new(1))
            .expect_err("stale")
            .code,
        ErrorCode::VersionStale
    );

    let current = mcx_only(Version::new(2), 1_000);
    assert_eq!(state_fn(&current).expect("state"), PremiumState::Awaiting);

    let mut done = current.clone();
    done.premium_paise = Some(Money::from_paise(50));
    let reply = done.clone();
    let mut mock = MockTradeService::new();
    mock.expect_edit()
        .times(1)
        .return_once(move |_, _, _, _| Ok(reply));
    let svc: &dyn TradeService = &mock;
    let (edited, net) = block_on(complete_premium(
        svc,
        &ctx(),
        &current,
        Version::new(2),
        Money::from_paise(50),
    ))
    .expect("complete");
    assert_eq!(edited, done);
    assert_eq!(net, Money::from_paise(1_050));
    mock.checkpoint();
}

#[test]
fn premium_errors_typed_zero_writes() {
    fn completes_with(current: &Trade, expected: Version, premium: i64, code: ErrorCode) {
        let before = current.clone();
        let mut mock = mock_no_calls();
        let err = block_on(complete_premium(
            &mock,
            &ctx(),
            current,
            expected,
            Money::from_paise(premium),
        ))
        .expect_err("error");
        mock.checkpoint();
        assert_eq!(err.code, code);
        assert_eq!(*current, before);
    }

    // Stale version.
    completes_with(
        &mcx_only(Version::new(5), 15_932_000),
        Version::new(4),
        -30_000,
        ErrorCode::VersionStale,
    );

    // Already has a premium.
    let mut done = mcx_only(Version::new(1), 15_932_000);
    done.premium_paise = Some(Money::from_paise(-30_000));
    completes_with(&done, Version::new(1), 100, ErrorCode::Validation);

    // Outright trade.
    let mut outright = mcx_only(Version::new(1), 15_932_000);
    outright.pricing_type = PricingType::Outright;
    completes_with(&outright, Version::new(1), 100, ErrorCode::Validation);

    // No MCX.
    completes_with(
        &trade(PricingType::FixedMcx, Version::new(1)),
        Version::new(1),
        100,
        ErrorCode::Validation,
    );

    // MCX i64::MAX + 1 overflows.
    let max = mcx_only(Version::new(1), i64::MAX);
    let before = max.clone();
    let mock = mock_no_calls();
    let err = block_on(complete_premium(
        &mock,
        &ctx(),
        &max,
        Version::new(1),
        Money::from_paise(1),
    ))
    .expect_err("overflow");
    assert_eq!(err.code, ErrorCode::Validation);
    assert!(err.fields.iter().any(|f| f.path == "premium_paise"));
    assert_eq!(max, before);

    // Stored MCX + premium overflows.
    let mut stored = mcx_only(Version::new(1), i64::MAX);
    stored.premium_paise = Some(Money::from_paise(1));
    let before = stored.clone();
    let err = premium_state(&stored).expect_err("overflow");
    assert_eq!(err.code, ErrorCode::Validation);
    assert!(err.fields.iter().any(|f| f.path == "premium_paise"));
    assert_eq!(stored, before);
}
