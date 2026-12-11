//! U1.51 (M23): group routing and the wrong-group answer (FR-60, FR-109; 03-hld-channels §1).
//! Every test name contains `groups`, so `-E 'test(/groups/)'` selects them all.

use proptest::prelude::*;
use toolaah_ports::{Intent, MockWaParse, ParseCtx, ParseErr, WaParse};
use toolaah_wa_parse::groups::table::{CommandKind, Home, KINDS};
use toolaah_wa_parse::groups::{
    Answer, Group, GroupConfig, chat_group, route, route_name, wrong_group_answer,
};

const BULLION_JID: &str = "120363000000000001@g.us";
const DELIVERY_JID: &str = "120363000000000002@g.us";
const OTHER_JID: &str = "120363000000000003@g.us";
const SENDER: &str = "919800000000@s.whatsapp.net";

fn config() -> GroupConfig {
    GroupConfig::new(BULLION_JID, DELIVERY_JID)
}

fn ctx(chat_jid: &str, sender: &str) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = chat_jid.to_owned();
    ctx.sender = sender.to_owned();
    ctx
}

/// Calls `route` and checks neither input changed (zero writes).
fn routed(kind: CommandKind, ctx: &ParseCtx, config: &GroupConfig) -> Result<Group, ParseErr> {
    let (ctx_before, config_before) = (ctx.clone(), config.clone());
    let out = route(kind, ctx, config);
    assert_eq!(*ctx, ctx_before, "route changed ParseCtx");
    assert_eq!(*config, config_before, "route changed GroupConfig");
    out
}

/// Calls `route_name` and checks neither input changed (zero writes).
fn routed_name(name: &str, ctx: &ParseCtx, config: &GroupConfig) -> Result<Group, ParseErr> {
    let (ctx_before, config_before) = (ctx.clone(), config.clone());
    let out = route_name(name, ctx, config);
    assert_eq!(*ctx, ctx_before, "route_name changed ParseCtx");
    assert_eq!(*config, config_before, "route_name changed GroupConfig");
    out
}

/// Calls `wrong_group_answer` and checks the context is unchanged (zero writes).
fn answered(ctx: &ParseCtx, home: Group) -> Result<Answer, ParseErr> {
    let before = ctx.clone();
    let out = wrong_group_answer(ctx, home);
    assert_eq!(*ctx, before, "wrong_group_answer changed ParseCtx");
    out
}

#[test]
fn groups_at_fr_60_a() {
    let config = config();
    let bullion = ctx(BULLION_JID, SENDER);
    let delivery = ctx(DELIVERY_JID, SENDER);
    assert_eq!(
        routed(CommandKind::BookingSell, &bullion, &config),
        Ok(Group::Bullion)
    );
    assert_eq!(
        routed(CommandKind::BookingBuy, &bullion, &config),
        Ok(Group::Bullion)
    );
    assert_eq!(
        routed(CommandKind::AllotmentRequest, &delivery, &config),
        Ok(Group::Delivery)
    );
    assert_eq!(chat_group(&bullion, &config), Some(Group::Bullion));
    assert_eq!(chat_group(&delivery, &config), Some(Group::Delivery));
}

#[test]
fn groups_at_fr_109_a() {
    let config = config();
    let cases = [
        (
            CommandKind::BookingSell,
            DELIVERY_JID,
            Group::Bullion,
            "LKS Bullion",
        ),
        (
            CommandKind::DoRequest,
            BULLION_JID,
            Group::Delivery,
            "LKS Delivery",
        ),
    ];
    for (kind, chat_jid, home, home_name) in cases {
        let incoming = ctx(chat_jid, SENDER);
        assert_eq!(routed(kind, &incoming, &config), Err(ParseErr::WrongGroup));
        let answer = answered(&incoming, home);
        let Ok(answer) = answer else {
            panic!("no answer for {kind:?}: {answer:?}");
        };
        assert_eq!(answer.chat_jid, chat_jid);
        assert_eq!(answer.mention, "@919800000000");
        assert!(answer.text.starts_with("@919800000000"), "{}", answer.text);
        assert!(answer.text.contains(home_name), "{}", answer.text);
        assert_eq!(
            answer.text,
            format!("@919800000000 this belongs in {home_name}. Nothing was saved.")
        );
    }
}

#[test]
fn groups_implements_port_against_mock() {
    let config = config();
    let mut mock = MockWaParse::new();
    let delegate = config.clone();
    mock.expect_parse()
        .returning(move |text, ctx| route_name(text, ctx, &delegate).map(|_| Intent::default()));
    let port: &dyn WaParse = &mock;
    let cases = [
        ("booking_sell", DELIVERY_JID),
        ("do_request", BULLION_JID),
        ("booking_sell", OTHER_JID),
        ("no_such_kind", BULLION_JID),
        ("booking_sell", BULLION_JID),
        ("status", DELIVERY_JID),
    ];
    for (name, chat_jid) in cases {
        let incoming = ctx(chat_jid, SENDER);
        let direct = route_name(name, &incoming, &config);
        let via_port = port.parse(name, &incoming);
        assert_eq!(
            via_port.as_ref().err(),
            direct.err().as_ref(),
            "{name} in {chat_jid}"
        );
        assert_eq!(via_port.is_ok(), direct.is_ok(), "{name} in {chat_jid}");
    }
    let typed: fn(CommandKind, &ParseCtx, &GroupConfig) -> Result<Group, ParseErr> = route;
    let named: fn(&str, &ParseCtx, &GroupConfig) -> Result<Group, ParseErr> = route_name;
    let answer: fn(&ParseCtx, Group) -> Result<Answer, ParseErr> = wrong_group_answer;
    assert_eq!(
        typed(CommandKind::Status, &ctx(BULLION_JID, SENDER), &config),
        Ok(Group::Bullion)
    );
    assert_eq!(
        named("status", &ctx(DELIVERY_JID, SENDER), &config),
        Ok(Group::Delivery)
    );
    assert!(answer(&ctx(BULLION_JID, SENDER), Group::Delivery).is_ok());
}

#[test]
fn groups_errors_typed_zero_writes() {
    let config = config();
    let neither = ctx(OTHER_JID, SENDER);
    // Chat is neither group: Unknown for a Bullion, a Delivery and an Any kind.
    for kind in [
        CommandKind::BookingSell,
        CommandKind::DoRequest,
        CommandKind::Status,
    ] {
        assert_eq!(routed(kind, &neither, &config), Err(ParseErr::Unknown));
    }
    for name in ["booking_sell", "do_request", "status", "no_such_kind"] {
        assert_eq!(routed_name(name, &neither, &config), Err(ParseErr::Unknown));
    }
    assert_eq!(chat_group(&neither, &config), None);
    // Kind name not in the table: Unknown, even in a configured group.
    for name in [
        "no_such_kind",
        "",
        "BOOKING_SELL",
        "Booking_sell",
        "booking_sell ",
    ] {
        assert_eq!(
            routed_name(name, &ctx(BULLION_JID, SENDER), &config),
            Err(ParseErr::Unknown),
            "{name:?}"
        );
    }
    // Home is the other group: WrongGroup, by kind and by name.
    assert_eq!(
        routed(CommandKind::Spot, &ctx(DELIVERY_JID, SENDER), &config),
        Err(ParseErr::WrongGroup)
    );
    assert_eq!(
        routed_name("delivery_done", &ctx(BULLION_JID, SENDER), &config),
        Err(ParseErr::WrongGroup)
    );
    // Exact, case-sensitive jid match; an empty chat jid never matches.
    let upper = ctx(&BULLION_JID.to_uppercase(), SENDER);
    assert_eq!(
        routed(CommandKind::Status, &upper, &config),
        Err(ParseErr::Unknown)
    );
    let prefix = ctx(&BULLION_JID[..10], SENDER);
    assert_eq!(
        routed(CommandKind::Status, &prefix, &config),
        Err(ParseErr::Unknown)
    );
    let empty_config = GroupConfig::new("", "");
    let empty_chat = ctx("", SENDER);
    assert_eq!(chat_group(&empty_chat, &empty_config), None);
    assert_eq!(
        routed(CommandKind::Status, &empty_chat, &empty_config),
        Err(ParseErr::Unknown)
    );
    // Answer builder: empty chat jid, empty sender, empty id before '@'.
    for bad in [
        ctx("", SENDER),
        ctx(BULLION_JID, ""),
        ctx(BULLION_JID, "@s.whatsapp.net"),
    ] {
        for home in [Group::Bullion, Group::Delivery] {
            assert_eq!(answered(&bad, home), Err(ParseErr::Unknown), "{bad:?}");
        }
    }
}

#[test]
fn groups_table_rows() {
    let homes = [
        (CommandKind::BookingSell, "booking_sell", Home::Bullion),
        (CommandKind::BookingBuy, "booking_buy", Home::Bullion),
        (CommandKind::McxFix, "mcx_fix", Home::Bullion),
        (CommandKind::Premium, "premium", Home::Bullion),
        (CommandKind::Outright, "outright", Home::Bullion),
        (CommandKind::TopUp, "top_up", Home::Bullion),
        (CommandKind::DeliveryHint, "delivery_hint", Home::Any),
        (CommandKind::BareNumber, "bare_number", Home::Bullion),
        (
            CommandKind::AllotmentRequest,
            "allotment_request",
            Home::Delivery,
        ),
        (CommandKind::AllotmentFile, "allotment_file", Home::Any),
        (CommandKind::Status, "status", Home::Any),
        (CommandKind::ApproveSend, "approve_send", Home::Any),
        (CommandKind::LimitOrder, "limit_order", Home::Any),
        (CommandKind::Cancel, "cancel", Home::Any),
        (CommandKind::DoRequest, "do_request", Home::Delivery),
        (CommandKind::DeliveryDone, "delivery_done", Home::Delivery),
        (CommandKind::Spot, "spot", Home::Bullion),
    ];
    assert_eq!(KINDS.len(), homes.len());
    let config = config();
    for (kind, name, home) in homes {
        assert_eq!(CommandKind::from_name(name), Some(kind));
        assert_eq!(kind.name(), Some(name));
        assert_eq!(kind.home(), Some(home), "{name}");
        for (chat_jid, chat) in [
            (BULLION_JID, Group::Bullion),
            (DELIVERY_JID, Group::Delivery),
        ] {
            let expected = match home {
                Home::Any => Ok(chat),
                Home::Bullion if chat == Group::Bullion => Ok(chat),
                Home::Delivery if chat == Group::Delivery => Ok(chat),
                _ => Err(ParseErr::WrongGroup),
            };
            let incoming = ctx(chat_jid, SENDER);
            assert_eq!(
                routed(kind, &incoming, &config),
                expected,
                "{name} in {chat_jid}"
            );
            assert_eq!(
                routed_name(name, &incoming, &config),
                expected,
                "{name} in {chat_jid}"
            );
        }
    }
    let provisional: Vec<_> = KINDS
        .iter()
        .filter(|r| r.provisional)
        .map(|r| r.kind)
        .collect();
    assert_eq!(
        provisional,
        [
            CommandKind::Cancel,
            CommandKind::DoRequest,
            CommandKind::DeliveryDone,
            CommandKind::Spot
        ]
    );
}

#[test]
fn groups_hot_path_100pct_lines() {
    // One call per path through src/groups/; the coverage figure is in evidence/U1.51.
    let config = config();
    assert_eq!(
        routed_name("premium", &ctx(BULLION_JID, SENDER), &config),
        Ok(Group::Bullion)
    );
    assert_eq!(
        routed_name("premium", &ctx(DELIVERY_JID, SENDER), &config),
        Err(ParseErr::WrongGroup)
    );
    assert_eq!(
        routed_name("nope", &ctx(BULLION_JID, SENDER), &config),
        Err(ParseErr::Unknown)
    );
    assert_eq!(
        routed(CommandKind::Cancel, &ctx(OTHER_JID, SENDER), &config),
        Err(ParseErr::Unknown)
    );
    let no_at = answered(&ctx(DELIVERY_JID, "919800000000"), Group::Bullion);
    assert_eq!(
        no_at.as_ref().map(|a| a.mention.as_str()),
        Ok("@919800000000")
    );
    assert_eq!(
        answered(&ctx(DELIVERY_JID, ""), Group::Bullion),
        Err(ParseErr::Unknown)
    );
    assert_eq!(
        answered(&ctx("", SENDER), Group::Bullion),
        Err(ParseErr::Unknown)
    );
}

#[test]
fn groups_table_single_source() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/groups");
    let needles = [
        "\"LKS Bullion\"",
        "\"LKS Delivery\"",
        "this belongs in",
        "Nothing was saved.",
    ];
    let mut seen_table = false;
    let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string());
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let body = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        let Ok(body) = body else {
            panic!("cannot read {}: {body:?}", path.display());
        };
        let is_table = path.file_name().is_some_and(|n| n == "table.rs");
        seen_table |= is_table;
        for needle in needles {
            assert_eq!(
                body.contains(needle),
                is_table,
                "{needle} in {} (only table.rs may hold it)",
                path.display()
            );
        }
    }
    assert!(seen_table, "src/groups/table.rs not found");
}

proptest! {
    #[test]
    fn groups_proptest_no_panic(
        chat_jid in any::<String>(),
        sender in any::<String>(),
        bullion_jid in any::<String>(),
        delivery_jid in any::<String>(),
        name in any::<String>(),
    ) {
        let config = GroupConfig::new(&bullion_jid, &delivery_jid);
        let incoming = ctx(&chat_jid, &sender);
        let chat = chat_group(&incoming, &config);
        match routed_name(&name, &incoming, &config) {
            Ok(group) => prop_assert_eq!(Some(group), chat),
            Err(ParseErr::Unknown | ParseErr::WrongGroup) => {}
            Err(other) => prop_assert!(false, "unexpected {:?}", other),
        }
        for home in [Group::Bullion, Group::Delivery] {
            match answered(&incoming, home) {
                Ok(answer) => {
                    prop_assert_eq!(&answer.chat_jid, &chat_jid);
                    prop_assert!(answer.text.starts_with(&answer.mention));
                    prop_assert!(answer.mention.len() > 1);
                }
                Err(err) => prop_assert_eq!(err, ParseErr::Unknown),
            }
        }
    }
}
