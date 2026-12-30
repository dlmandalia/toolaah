//! Every rejection is a typed VALIDATION `Error` naming the key, with zero writes
//! (04-lld/00-error-codes §1; contracts/schemas/site.schema.json).

use toolaah_ports::ErrorCode;

use crate::{
    Fixture, MINIMAL, TestResult, WA, check_field, check_no_leak, expect_err, load, load_str,
};

/// `MINIMAL` without the lines that set `key`.
fn without(key: &str) -> String {
    let prefix = format!("{key} =");
    MINIMAL
        .lines()
        .filter(|l| !l.starts_with(&prefix))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// `MINIMAL` with `from` replaced by `to`.
fn swap(from: &str, to: &str) -> String {
    MINIMAL.replace(from, to)
}

/// `MINIMAL` plus a key inside `[db]`.
fn db(line: &str) -> String {
    format!("{MINIMAL}{line}\n")
}

/// `MINIMAL` plus a trailing table.
fn table(body: &str) -> String {
    format!("{MINIMAL}\n{body}\n")
}

/// `MINIMAL` plus a top-level key.
fn top(line: &str) -> String {
    format!("{line}\n{MINIMAL}")
}

#[test]
fn site_config_errors_typed_zero_writes() -> TestResult {
    let fx = Fixture::new("errors")?;

    // (body, expected FieldErr path and rule)
    let mut cases: Vec<(String, Option<(&str, &str)>)> = vec![
        ("role = \n".into(), None),
        ("[db\n".into(), None),
        (without("role"), Some(("role", "required"))),
        (without("site"), Some(("site", "required"))),
        (
            "role = \"primary\"\nsite = \"hq\"\n".into(),
            Some(("db", "required")),
        ),
        (without("url"), Some(("db.url", "required"))),
        (
            without("password_file"),
            Some(("db.password_file", "required")),
        ),
        (
            without("mon_password_file"),
            Some(("db.mon_password_file", "required")),
        ),
        (without("sync_mode"), Some(("db.sync_mode", "required"))),
        (table("[ai_adapter]"), Some(("ai_adapter.url", "required"))),
        (
            swap("role = \"primary\"", "role = \"boss\""),
            Some(("role", "enum")),
        ),
        (
            swap("role = \"primary\"", "role = 1"),
            Some(("role", "enum")),
        ),
        (
            swap("sync_mode = \"vps\"", "sync_mode = \"sync\""),
            Some(("db.sync_mode", "enum")),
        ),
        (table("[http]\nport = 0"), Some(("http.port", "range"))),
        (table("[http]\nport = 65536"), Some(("http.port", "range"))),
        (table("[http]\nport = \"80\""), Some(("http.port", "type"))),
        (
            db("lock_timeout_ms = 0"),
            Some(("db.lock_timeout_ms", "range")),
        ),
        (
            swap("site = \"hq\"", "site = \"\""),
            Some(("site", "min_length")),
        ),
        (
            swap("url = \"postgres://app@db:5432/toolaah\"", "url = \"\""),
            Some(("db.url", "min_length")),
        ),
        (
            swap(
                "password_file = \"/run/secrets/db_password\"",
                "password_file = \"\"",
            ),
            Some(("db.password_file", "min_length")),
        ),
        (
            swap(
                "mon_password_file = \"/run/secrets/db_mon_password\"",
                "mon_password_file = \"\"",
            ),
            Some(("db.mon_password_file", "min_length")),
        ),
        (
            table("[ai_adapter]\nurl = \"\""),
            Some(("ai_adapter.url", "min_length")),
        ),
        (
            table("[tailnet]\nhost = \"\""),
            Some(("tailnet.host", "min_length")),
        ),
        (
            db("sync_standbys = []"),
            Some(("db.sync_standbys", "min_items")),
        ),
        (
            db("sync_standbys = [\"\"]"),
            Some(("db.sync_standbys[0]", "min_length")),
        ),
        (
            db("sync_standbys = [\"vps\", 1]"),
            Some(("db.sync_standbys[1]", "type")),
        ),
        (
            db("sync_standbys = \"vps\""),
            Some(("db.sync_standbys", "type")),
        ),
        (
            table("[paths]\ndata = \"/srv\""),
            Some(("paths.data", "unknown_key")),
        ),
        (top("foo = 1"), Some(("foo", "unknown_key"))),
        (table("[http]\nfoo = 1"), Some(("http.foo", "unknown_key"))),
        (db("foo = 1"), Some(("db.foo", "unknown_key"))),
        (
            table("[db.pool]\nfoo = 1"),
            Some(("db.pool.foo", "unknown_key")),
        ),
        (
            table("[ai_adapter]\nurl = \"http://ai\"\nfoo = 1"),
            Some(("ai_adapter.foo", "unknown_key")),
        ),
        (
            table("[tailnet]\nfoo = 1"),
            Some(("tailnet.foo", "unknown_key")),
        ),
        (
            table("[limits]\nfoo = 1"),
            Some(("limits.foo", "unknown_key")),
        ),
        (swap("site = \"hq\"", "site = 5"), Some(("site", "type"))),
        (
            "role = \"primary\"\nsite = \"hq\"\ndb = \"x\"\n".into(),
            Some(("db", "type")),
        ),
        (top("http = 5"), Some(("http", "type"))),
        (top("paths = \"/srv\""), Some(("paths", "type"))),
        (
            swap("url = \"postgres://app@db:5432/toolaah\"", "url = 5"),
            Some(("db.url", "type")),
        ),
        (db("pool = 3"), Some(("db.pool", "type"))),
        (
            table("[limits]\nconcurrency = 1.5"),
            Some(("limits.concurrency", "type")),
        ),
        (
            table("[tailnet]\nhost = [\"a\"]"),
            Some(("tailnet.host", "type")),
        ),
    ];
    for (key, path) in [
        ("concurrency", "limits.concurrency"),
        ("body_bytes", "limits.body_bytes"),
        ("file_bytes", "limits.file_bytes"),
        ("chunk_bytes", "limits.chunk_bytes"),
    ] {
        cases.push((
            table(&format!("[limits]\n{key} = 0")),
            Some((path, "range")),
        ));
    }
    for (key, path) in [
        ("writes", "db.pool.writes"),
        ("reads", "db.pool.reads"),
        ("outbox", "db.pool.outbox"),
    ] {
        cases.push((
            table(&format!("[db.pool]\n{key} = 0")),
            Some((path, "range")),
        ));
    }

    for (body, want) in &cases {
        let path = fx.write("site.toml", body)?;
        let before = fx.snapshot()?;
        let err = expect_err(load(&path)).map_err(|e| format!("{body:?}: {e}"))?;
        if fx.snapshot()? != before {
            return Err(format!("{body:?}: fixture dir changed"));
        }
        match want {
            Some((key, rule)) => {
                check_field(&err, key, rule).map_err(|e| format!("{body:?}: {e}"))?
            }
            None if err.code != ErrorCode::Validation => {
                return Err(format!("{body:?}: code {:?}, want Validation", err.code));
            }
            None => {}
        }
    }

    // Not UTF-8, missing file, and a directory in place of the file.
    let not_utf8 = fx.write("latin1.toml", b"site = \"caf\xe9\"\n")?;
    let missing = fx.path("absent.toml");
    let dir = fx.mkdir("as_dir.toml")?;
    for path in [not_utf8, missing, dir] {
        let before = fx.snapshot()?;
        let err = expect_err(load(&path)).map_err(|e| format!("{path}: {e}"))?;
        if err.code != ErrorCode::Validation {
            return Err(format!("{path}: code {:?}, want Validation", err.code));
        }
        if fx.snapshot()? != before {
            return Err(format!("{path}: fixture dir changed"));
        }
    }
    Ok(())
}

/// `MINIMAL` plus `[wa]` (CR-209) with `from` replaced by `to`.
fn wa(from: &str, to: &str) -> String {
    format!("{MINIMAL}\n{}", WA.replace(from, to))
}

#[test]
fn site_config_rejects_bad_wa_keys() -> TestResult {
    let cases = [
        (
            wa("[wa]\n", "[wa]\ntoken = \"tok-CR209-wa-leak\"\n"),
            "wa.token",
            "unknown_key",
        ),
        (
            wa("[wa]\n", "[wa]\nlisten = \"tok-CR209-wa-leak\"\n"),
            "wa.listen",
            "unknown_key",
        ),
        (
            wa("core_url = \"http://core:8080\"\n", ""),
            "wa.core_url",
            "required",
        ),
        (
            wa(
                "queue_dir = \"/var/lib/toolaah/waqueue\"",
                "queue_dir = \"\"",
            ),
            "wa.queue_dir",
            "min_length",
        ),
        (
            wa(
                "token_file = \"/run/secrets/core_bridge_token\"",
                "token_file = 1",
            ),
            "wa.token_file",
            "type",
        ),
        (
            format!("{}outbound_enabled = \"true\"\n", wa("", "")),
            "wa.outbound_enabled",
            "type",
        ),
        (
            wa("http://gowa:3000", "http://u:tok-CR209-wa-leak@gowa:3000"),
            "wa.gowa_url",
            "no_credentials",
        ),
        (
            wa("http://core:8080", "http://u:tok-CR209-wa-leak@core:8080"),
            "wa.core_url",
            "no_credentials",
        ),
    ];
    for (body, key, rule) in &cases {
        let err = expect_err(load_str(body)).map_err(|e| format!("{body:?}: {e}"))?;
        check_field(&err, key, rule).map_err(|e| format!("{body:?}: {e}"))?;
        check_no_leak(&err, "tok-CR209-wa-leak").map_err(|e| format!("{body:?}: {e}"))?;
    }
    Ok(())
}
