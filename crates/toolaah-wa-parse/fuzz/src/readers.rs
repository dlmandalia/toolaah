//! The only file that names `toolaah_wa_parse` readers (spec Req 5). Add a merged reader or
//! the future `impl WaParse` here and nowhere else.

use toolaah_ports::{Intent, ParseCtx, ParseErr};
use toolaah_wa_parse::{booking, more, number_kind, total};

/// A reader with the `WaParse::parse` shape.
pub type TextReader = fn(&str, &ParseCtx) -> Result<Intent, ParseErr>;

/// Every merged text reader, with a label for findings.
pub const TEXT_READERS: &[(&str, TextReader)] = &[
    ("booking::parse", booking::parse),
    ("total::parse_total", total::parse_total),
    ("more::parse_more", more::parse_more),
    ("number_kind::parse", number_kind::parse),
];

// pending U1.51: groups::route_name and the wrong-group answer builder (src/groups is a stub).
