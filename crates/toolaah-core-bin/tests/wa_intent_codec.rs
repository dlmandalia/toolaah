//! CR-175: `wire::wa_flow::SettingsWaIntent`, the `WaIntentCodec` of the WA AI fallback. No DB:
//! `Settings` is a map, and the answers are the `tests/ai-fixtures/wa_intent` mock fixtures (their
//! `json` field) or hand-made variants of one.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};
use toolaah_core_bin::wire::wa_flow::SettingsWaIntent;
use toolaah_ports::{
    ChainStep, Error, ErrorCode, ExtractRequest, FixLine, Intent, Setting, Settings, Side, WriteCtx,
};
use toolaah_types::{Money, Qty, Version};
use toolaah_wa_flow::inbound_flow::WaIntentCodec;

const BULLION_JID: &str = "120363000000000001@g.us";
const DELIVERY_JID: &str = "120363000000000002@g.us";
const CHAIN: &str = r#"[{"provider":"mock","cap_ms":3000},{"provider":"local","cap_ms":null}]"#;
/// `1 peti 163700 -200 Usha` (a booking).
const BOOKING_FIXTURE: &str = "94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077";
/// `Mcx price 159320` (an `mcx_fix`).
const FIX_FIXTURE: &str = "462442b0ed0ff3c3d65033e5a2372585d41ce780f018b8d46f570cfa0352f4e3";
/// `Good morning` (kind `other`).
const CHAT_FIXTURE: &str = "b53aafe9417c0677a52d130890ceae296b7b4d77a9839da2a6c4b7651fabfe49";

/// `Settings` over a fixed map; a missing key is `NOT_FOUND`, as `Settings::get` is.
struct Map(HashMap<&'static str, &'static str>);

#[async_trait]
impl Settings for Map {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match self.0.get(key) {
            Some(v) => Ok(Setting::new(key, Version::INITIAL, *v)),
            None => Err(Error::new(ErrorCode::NotFound, "setting key not found")),
        }
    }

    async fn set(&self, _: &WriteCtx, _: &str, _: Version, _: String) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "read-only"))
    }
}

/// The codec over both group jids and `chain` as `ai.chain.wa_intent` (unset when `None`).
fn codec(chain: Option<&'static str>) -> SettingsWaIntent {
    let mut map = HashMap::from([
        ("fr60_bullion_jid", "\"120363000000000001@g.us\""),
        ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
    ]);
    if let Some(chain) = chain {
        map.insert("ai.chain.wa_intent", chain);
    }
    SettingsWaIntent::new(Arc::new(Map(map)))
}

/// The `json` field of fixture `key`.
fn fixture(key: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ai-fixtures/wa_intent")
        .join(format!("{key}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let v: Value = serde_json::from_str(&text).unwrap();
    v["json"].clone()
}

fn map(codec: &SettingsWaIntent, answer: &Value) -> Result<Option<Intent>, ErrorCode> {
    codec.intent(&answer.to_string()).map_err(|e| e.code)
}

#[test]
fn cr175_request_has_the_contract_fields() {
    let req = codec(Some(CHAIN))
        .request(
            BULLION_JID,
            "1 peti 163700 -200 Usha",
            "m-1",
            3,
            5_550,
            12_000,
        )
        .unwrap()
        .expect("bullion text is eligible");
    let mut want = ExtractRequest::default();
    want.job = "wa_intent".to_owned();
    want.prompt_ver = "p1".to_owned();
    want.schema_ver = "s1".to_owned();
    want.input = r#"{"text":"1 peti 163700 -200 Usha"}"#.to_owned();
    want.ctx = "{}".to_owned();
    want.chain = vec![
        ChainStep::new("mock", Some(3_000)),
        ChainStep::new("local", None),
    ];
    want.claim_key = "m-1".to_owned();
    want.attempt_id = 3;
    want.cloud_window_ms = 5_550;
    want.local_deadline_ms = 12_000;
    assert_eq!(req, want);

    // Non-ASCII stays as it is, and control characters are escaped (the fixture canonical form).
    let req = codec(Some(CHAIN))
        .request(BULLION_JID, "₹ 300\nok", "m-2", 1, 0, 0)
        .unwrap()
        .unwrap();
    assert_eq!(req.input, "{\"text\":\"₹ 300\\nok\"}");
}

#[test]
fn cr175_request_is_none_outside_the_bullion_group() {
    for chat in [DELIVERY_JID, "919800000001@s.whatsapp.net"] {
        let got = codec(Some(CHAIN)).request(chat, "1 peti -400 Usha", "m", 1, 5_000, 12_000);
        assert_eq!(got.map_err(|e| e.code), Ok(None), "{chat}");
    }
}

#[test]
fn cr175_request_needs_a_valid_chain() {
    let got = codec(None).request(BULLION_JID, "x", "m", 1, 5_000, 12_000);
    assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::NotFound));
    for chain in [
        "not json",
        "{}",
        "[]",
        r#"[{"provider":"a","cap_ms":1},{"provider":"b","cap_ms":1},{"provider":"c","cap_ms":1},{"provider":"d","cap_ms":1},{"provider":"e","cap_ms":null}]"#,
        r#"[{"provider":"","cap_ms":null}]"#,
        r#"[{"provider":"mock"}]"#,
        r#"[{"provider":"mock","cap_ms":0}]"#,
        r#"[{"provider":"mock","cap_ms":1.5}]"#,
        r#"[{"provider":"mock","cap_ms":"3000"}]"#,
        r#"[{"provider":"mock","cap_ms":null,"extra":1}]"#,
        r#"["mock"]"#,
    ] {
        let got = codec(Some(chain)).request(BULLION_JID, "x", "m", 1, 5_000, 12_000);
        assert!(got.is_err(), "{chain}: {got:?}");
    }
}

#[test]
fn cr175_booking_fixture_maps_to_a_trade() {
    let got = map(&codec(None), &fixture(BOOKING_FIXTURE))
        .unwrap()
        .unwrap();
    let mut want = Intent::default();
    want.kind = Some("trade".to_owned());
    want.side = Some(Side::Sell);
    want.party_raw = Some("Usha".to_owned());
    want.commodity = Some("silver".to_owned());
    want.peti = Some(1);
    want.premium = Some(Money::from_paise(-20_000));
    want.mcx = Some(Money::from_paise(16_370_000));
    want.price_type = Some("FIXED_MCX".to_owned());
    want.fix_lines = Some(Vec::new());
    want.is_limit_order = Some(false);
    assert_eq!(got, want, "party_match and reply_to_msg_id are not taken");
}

#[test]
fn cr175_fix_fixture_maps_to_fix_and_chat_to_none() {
    let got = map(&codec(None), &fixture(FIX_FIXTURE)).unwrap().unwrap();
    assert_eq!(got.kind.as_deref(), Some("fix"));
    assert_eq!(got.mcx, Some(Money::from_paise(15_932_000)));
    assert_eq!(map(&codec(None), &fixture(CHAT_FIXTURE)), Ok(None));
}

#[test]
fn cr175_answer_fields_map_to_the_intent_units() {
    let mut a = fixture(BOOKING_FIXTURE);
    a["qty"] = json!("300000");
    a["unit"] = json!("kg");
    a["gst_incl_price"] = json!("18030000");
    a["fix_lines"] = json!([{"peti": 3, "mcx": "17700800"}, {"peti": null, "mcx": null}]);
    a["unsure_fields"] = json!(["premium"]);
    a["side"] = json!("buy");
    a["confidence"] = json!(0.7);
    let got = map(&codec(None), &a).unwrap().unwrap();
    assert_eq!(got.qty, Some(Qty::from_e4(300_000)));
    assert_eq!(got.unit.as_deref(), Some("kg"));
    assert_eq!(got.gst_incl_price, Some(Money::from_paise(18_030_000)));
    let mut line = FixLine::default();
    line.peti = Some(3);
    line.mcx = Some(Money::from_paise(17_700_800));
    assert_eq!(got.fix_lines, Some(vec![line, FixLine::default()]));
    assert_eq!(got.unsure_fields, vec!["premium".to_owned()]);
    assert_eq!(got.side, Some(Side::Buy));

    // `cancel` is a deal; other valid kinds, a null kind and a limit order are not.
    a["kind"] = json!("cancel");
    assert_eq!(
        map(&codec(None), &a).unwrap().unwrap().kind.as_deref(),
        Some("cancel")
    );
    for kind in [
        json!("premium"),
        json!("delivery_done"),
        json!("status_query"),
        json!("allotment_request"),
        json!("do_request"),
        json!("other"),
        Value::Null,
    ] {
        a["kind"] = kind.clone();
        assert_eq!(map(&codec(None), &a), Ok(None), "{kind}");
    }
    let mut limit = fixture(BOOKING_FIXTURE);
    limit["is_limit_order"] = json!(true);
    assert_eq!(map(&codec(None), &limit), Ok(None));
}

#[test]
fn cr175_invalid_answers_are_validation() {
    let base = fixture(BOOKING_FIXTURE);
    let with = |key: &str, v: Value| {
        let mut a = base.clone();
        a[key] = v;
        a
    };
    let mut extra = base.clone();
    extra["note"] = json!("x");
    let mut missing = base.clone();
    missing.as_object_mut().unwrap().remove("confidence");
    let cases = [
        ("extra key", extra),
        ("missing key", missing),
        ("float money", with("premium", json!(-200.5))),
        ("money as a number", with("mcx", json!(16_370_000))),
        (
            "money with a decimal point",
            with("mcx", json!("163700.00")),
        ),
        ("money with a plus", with("mcx", json!("+16370000"))),
        ("money over i64", with("mcx", json!("9223372036854775808"))),
        ("float qty", with("qty", json!("1.5"))),
        ("float peti", with("peti", json!(1.5))),
        ("negative peti", with("peti", json!(-1))),
        ("peti over u32", with("peti", json!(4_294_967_296_u64))),
        ("peti as a string", with("peti", json!("1"))),
        ("bad side", with("side", json!("short"))),
        ("confidence 1.5", with("confidence", json!(1.5))),
        ("confidence -0.1", with("confidence", json!(-0.1))),
        ("confidence as a string", with("confidence", json!("1"))),
        (
            "confidence 0.5 on a booking",
            with("confidence", json!(0.5)),
        ),
        ("unknown kind", with("kind", json!("trade"))),
        ("kind as a number", with("kind", json!(1))),
        ("party as a number", with("party_raw", json!(7))),
        ("party_match as a number", with("party_match", json!(7))),
        ("reply_to as a number", with("reply_to_msg_id", json!(7))),
        ("limit as a string", with("is_limit_order", json!("no"))),
        ("unsure not an array", with("unsure_fields", json!("mcx"))),
        ("unsure not strings", with("unsure_fields", json!([1]))),
        (
            "unsure repeated",
            with("unsure_fields", json!(["mcx", "mcx"])),
        ),
        ("fix_lines an object", with("fix_lines", json!({}))),
        (
            "fix line extra key",
            with("fix_lines", json!([{"peti": 1, "mcx": "1", "x": 1}])),
        ),
        (
            "fix line missing key",
            with("fix_lines", json!([{"peti": 1}])),
        ),
        (
            "fix line float mcx",
            with("fix_lines", json!([{"peti": 1, "mcx": 1.5}])),
        ),
        ("not an object", json!([1])),
    ];
    for (what, answer) in cases {
        assert_eq!(
            map(&codec(None), &answer),
            Err(ErrorCode::Validation),
            "{what}: {answer}"
        );
    }
    assert_eq!(
        codec(None).intent("not json").map_err(|e| e.code),
        Err(ErrorCode::Validation)
    );
}
