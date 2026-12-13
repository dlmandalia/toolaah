//! CR-135 (M22): `Notifier`, the `toolaah_ports::Notify` impl, called through the trait object
//! (03-hld-modules §2 M22; evidence/U2.08/defects.md D3). Every test name contains `notifier`, so
//! `-E 'test(/notifier/)'` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::fmt::Debug;
use std::sync::Arc;

use toolaah_notify::confirm::{confirmation, group_note};
use toolaah_notify::file_send::file_caption;
use toolaah_notify::notifier::Notifier;
use toolaah_ports::{
    DocState, DocVersion, Error, ErrorCode, Notify, PricingType, ReallotState, Side, Trade,
    TradeCreate, UnitQty,
};
use toolaah_types::{CommodityId, DocId, DocVersionId, Money, PartyId, Qty, TradeId, Version};

fn trade(side: Side, r: &str, qty_e4: i64, unit: &str) -> Trade {
    Trade::new(
        TradeId::new(1),
        r,
        Version::INITIAL,
        ReallotState::Pending,
        TradeCreate::new(
            side,
            PricingType::FixedMcx,
            "spot",
            PartyId::new(2),
            CommodityId::new(3),
            UnitQty::new(Qty::from_e4(qty_e4), unit),
        ),
    )
}

fn version(ver: i32, state: DocState) -> DocVersion {
    DocVersion::new(DocVersionId::new(11), DocId::new(7), ver, [0; 32], state)
}

/// Asserts a typed `VALIDATION` error, with a `FieldErr` at `path` when one is given.
fn assert_validation<T: Debug>(res: Result<T, Error>, path: Option<&str>) {
    match res {
        Ok(v) => panic!("expected VALIDATION, got Ok({v:?})"),
        Err(e) => {
            assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
            if let Some(path) = path {
                assert!(
                    e.fields.iter().any(|f| f.path == path),
                    "no field {path} in {e:?}"
                );
            }
        }
    }
}

const fn assert_send_sync_static<T: Send + Sync + 'static>() {}

#[test]
fn notifier_is_send_sync_static_and_builds_arc_dyn_notify() {
    const _: () = assert_send_sync_static::<Notifier>();
    // Checks the derived `Default`, so the unit-struct lint does not apply.
    #[allow(clippy::default_constructed_unit_structs)]
    let n: Arc<dyn Notify> = Arc::new(Notifier::default());
    assert_eq!(
        n.group_note(ErrorCode::Validation),
        Ok("Some details are missing or wrong. Please check and send again.".to_string())
    );
    assert_eq!(
        n.file_send(&version(2, DocState::Sent)),
        Ok("File v2".to_string())
    );
}

#[test]
fn notifier_confirmation_buy_and_sell() {
    let n: &dyn Notify = &Notifier;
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
        assert_eq!(n.confirmation(&t), Ok(text.to_string()));
        assert_eq!(n.confirmation(&t), confirmation(&t));
    }
}

#[test]
fn notifier_group_note_every_error_code() {
    let n: &dyn Notify = &Notifier;
    assert_eq!(
        n.group_note(ErrorCode::Validation),
        Ok("Some details are missing or wrong. Please check and send again.".to_string())
    );
    assert_eq!(
        n.group_note(ErrorCode::NotFound),
        Ok("That item was not found. Please check the ref.".to_string())
    );
    for &c in ErrorCode::ALL {
        let text = n.group_note(c).unwrap_or_else(|e| panic!("{c:?}: {e:?}"));
        assert!(!text.is_empty(), "{c:?}");
        assert!(text.len() <= 4096, "{c:?}");
        assert_eq!(Ok(text), group_note(c), "{c:?}");
    }
}

#[test]
fn notifier_file_send_caption_and_validation() {
    let n: &dyn Notify = &Notifier;
    for (ver, state, caption) in [
        (3, DocState::Issued, "File v3"),
        (1, DocState::Sent, "File v1"),
    ] {
        let doc = version(ver, state);
        assert_eq!(n.file_send(&doc), Ok(caption.to_string()));
        assert_eq!(n.file_send(&doc), file_caption(&doc));
    }
    for doc in [
        version(3, DocState::Draft),
        version(3, DocState::Superseded),
        version(0, DocState::Issued),
    ] {
        assert_validation(n.file_send(&doc), None);
        assert_eq!(n.file_send(&doc), file_caption(&doc));
    }
}

#[test]
fn notifier_confirmation_validation_paths() {
    let n: &dyn Notify = &Notifier;
    for (t, path) in [
        (trade(Side::Buy, "", 10_000, "kg"), "ref"),
        (trade(Side::Buy, "T-1", 0, "kg"), "qty.value"),
        (trade(Side::Sell, "T-1", 10_000, ""), "qty.unit_code"),
    ] {
        assert_validation(n.confirmation(&t), Some(path));
        assert_eq!(n.confirmation(&t), confirmation(&t), "{path}");
    }
}
