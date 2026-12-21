//! #954 (CR-201 defect (a)): `contracts/sql/0230_party_contact_dml_grants.sql` grants `toolaah_app`
//! exactly the writes the contact and send-switch stores run, and nothing else (no other privilege,
//! role, revoke, DDL or DML).

/// The whole SQL body of 0230 outside comments, one statement per entry.
const STATEMENTS: [&str; 3] = [
    "grant insert, delete on party_contact to toolaah_app",
    "grant update (nickname) on party_contact to toolaah_app",
    "grant insert, update on party_send_switch to toolaah_app",
];

/// Words 0230 must not contain outside comments.
const BANNED: [&str; 14] = [
    "select",
    "truncate",
    "references",
    "trigger",
    "all",
    "revoke",
    "create",
    "alter",
    "drop",
    "usage",
    "public",
    "toolaah_ro",
    "toolaah_ops",
    "toolaah_mon",
];

fn raw_sql() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/sql/0230_party_contact_dml_grants.sql"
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

#[test]
fn cr201_grants_0230_pins_the_store_writes() {
    let raw = raw_sql();
    assert!(raw.starts_with("--"), "0230 starts with a header comment");

    let sql = sql();
    assert!(
        sql.ends_with(';'),
        "every 0230 statement ends with `;`:\n{sql}"
    );
    let words: Vec<&str> = sql
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    for banned in BANNED {
        assert!(!words.contains(&banned), "0230 has `{banned}`:\n{sql}");
    }

    let statements: Vec<&str> = sql
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(
        statements, STATEMENTS,
        "0230 holds exactly the three grants:\n{sql}"
    );
    for stmt in statements {
        assert!(
            stmt.starts_with("grant ") && stmt.ends_with(" to toolaah_app"),
            "0230 statement is not a grant to toolaah_app only: `{stmt}`"
        );
    }
}
