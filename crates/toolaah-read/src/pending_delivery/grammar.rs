//! The HTTP param guard (api.md §1, 2026) and the WA command grammar (api.md §2, m3).

/// Names that make an HTTP request 400 2026 in the query string, a header name or a JSON body key.
pub const FORBIDDEN_PARAMS: [&str; 8] = [
    "date",
    "from",
    "to",
    "promised_date",
    "range",
    "as_of",
    "party_id",
    "counterparty_id",
];

/// The only WA texts that run the report, after [`normalize_command`].
pub const ACCEPTED_TOKENS: [&str; 4] = [
    "pending delivery",
    "pending-delivery",
    "pendingdelivery",
    "pending",
];

/// The first forbidden name found as a query key (percent-decoded, case-insensitive), a header name
/// (case-insensitive) or a quoted JSON body key (`"name"`, optional whitespace, `:`; case-insensitive).
pub fn forbidden_param(query: &str, header_names: &[&str], body: &[u8]) -> Option<&'static str> {
    let keys: Vec<String> = query
        .split('&')
        .map(|pair| percent_decode(pair.split('=').next().unwrap_or_default()).to_lowercase())
        .collect();
    let body = String::from_utf8_lossy(body).to_lowercase();
    FORBIDDEN_PARAMS.into_iter().find(|name| {
        keys.iter().any(|k| k == name)
            || header_names.iter().any(|h| h.eq_ignore_ascii_case(name))
            || has_json_key(&body, name)
    })
}

/// Trims, collapses whitespace runs to one space, lowercases and strips one leading `/`.
pub fn normalize_command(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_lowercase();
    lower.strip_prefix('/').unwrap_or(&lower).to_string()
}

/// True only for an exact [`ACCEPTED_TOKENS`] match after [`normalize_command`]; anything else,
/// including a token plus a date or a party name, is help text, never 2026.
pub fn is_report_command(text: &str) -> bool {
    let normalized = normalize_command(text);
    ACCEPTED_TOKENS.contains(&normalized.as_str())
}

/// `%XX` decoded and `+` as space; a malformed escape is kept as typed.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// True if lowercase `body` has `"name"` followed by optional whitespace and `:`.
fn has_json_key(body: &str, name: &str) -> bool {
    let quoted = format!("\"{name}\"");
    body.match_indices(&quoted)
        .any(|(i, _)| body[i + quoted.len()..].trim_start().starts_with(':'))
}
