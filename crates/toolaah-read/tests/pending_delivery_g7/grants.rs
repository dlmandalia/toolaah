//! CR-072: `contracts/sql/0219_toolaah_app_grants.sql` grants `toolaah_app` SELECT only, on the three
//! relations R4 and R6 read, and nothing else (no other privilege, role, revoke, DDL or DML).

/// The relations 0219 grants SELECT on.
const RELATIONS: [&str; 3] = ["v_trade_position", "party_contact", "party_send_switch"];

/// Words 0219 must not contain outside comments.
const BANNED: [&str; 9] = [
    "insert",
    "update",
    "delete",
    "truncate",
    "references",
    "trigger",
    "all",
    "revoke",
    "create",
];

fn raw_sql() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/sql/0219_toolaah_app_grants.sql"
    );
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// The SQL without `--` comments, lowercased, with each whitespace run as one space.
fn sql() -> String {
    raw_sql()
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn cr072_grants_select_only() {
    let raw = raw_sql();
    assert!(raw.starts_with("--"), "0219 starts with a header comment");

    let sql = sql();
    for rel in RELATIONS {
        assert!(
            sql.contains(&format!("grant select on {rel} to toolaah_app;")),
            "0219 lacks `grant select on {rel} to toolaah_app;`:\n{sql}"
        );
    }

    let words: Vec<&str> = sql
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    for banned in BANNED {
        assert!(!words.contains(&banned), "0219 has `{banned}`:\n{sql}");
    }

    let statements: Vec<&str> = sql
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(
        statements.len(),
        RELATIONS.len(),
        "one statement per relation:\n{sql}"
    );
    for stmt in statements {
        assert!(
            stmt.starts_with("grant select on ") && stmt.ends_with(" to toolaah_app"),
            "0219 statement is not a SELECT grant to toolaah_app only: `{stmt}`"
        );
    }
}
