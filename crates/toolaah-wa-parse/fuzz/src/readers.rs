//! The only file that names `toolaah_wa_parse` readers (spec Req 5). Add a merged reader
//! here and nowhere else; the `impl WaParse` is the `wa_parser::WaParser` entry.

use toolaah_ports::{Intent, ParseCtx, ParseErr, WaParse};
use toolaah_wa_parse::wa_parser::WaParser;
use toolaah_wa_parse::{booking, groups, more, number_kind, total};

pub use toolaah_wa_parse::groups::{Answer, Group};

use crate::GroupConfig;

/// LKS Bullion jid of the seed corpus, for the `WaParser` entry.
const SEED_BULLION_JID: &str = "120363000000000001@g.us";
/// LKS Delivery jid of the seed corpus, for the `WaParser` entry.
const SEED_DELIVERY_JID: &str = "120363000000000002@g.us";

/// A reader with the `WaParse::parse` shape.
pub type TextReader = fn(&str, &ParseCtx) -> Result<Intent, ParseErr>;

/// Every merged text reader, with a label for findings.
pub const TEXT_READERS: &[(&str, TextReader)] = &[
    ("booking::parse", booking::parse),
    ("total::parse_total", total::parse_total),
    ("more::parse_more", more::parse_more),
    ("number_kind::parse", number_kind::parse),
    ("wa_parser::WaParser", |text, ctx| {
        WaParser::new(groups::GroupConfig::new(
            SEED_BULLION_JID,
            SEED_DELIVERY_JID,
        ))
        .parse(text, ctx)
    }),
];

/// Label of the [`route`] entry, for findings.
pub const ROUTE: &str = "groups::route_name";

/// `groups::route_name` on a kind name, ctx and the harness's two-group config.
pub fn route(kind: &str, ctx: &ParseCtx, config: &GroupConfig) -> Result<Group, ParseErr> {
    let config = groups::GroupConfig::new(&config.bullion_jid, &config.delivery_jid);
    groups::route_name(kind, ctx, &config)
}

/// Each home group the wrong-group answer is built for, with a label for findings.
pub const ANSWER_HOMES: &[(&str, Group)] = &[
    ("groups::wrong_group_answer(Bullion)", Group::Bullion),
    ("groups::wrong_group_answer(Delivery)", Group::Delivery),
];

/// `groups::wrong_group_answer`.
pub fn wrong_group_answer(ctx: &ParseCtx, home: Group) -> Result<Answer, ParseErr> {
    groups::wrong_group_answer(ctx, home)
}
