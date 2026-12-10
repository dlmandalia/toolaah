//! CR-111 R2: any `listen_addresses` / `listen-addresses` (any case) in a
//! service's `command:` is a violation `<file>:<line>: command overrides
//! listen_addresses in service <name>`, `<line>` being the line holding the
//! text. Requirement / AC per doc line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::support::{
    CMD_REASON_PREFIX, Trio, all_ok, check_trio, clean, exactly, line_of, replace_command,
};

type Form = fn(&str) -> String;
type Edit = fn(&str, &str) -> String;

/// Every way R2 names to write the override, plus the near variants a
/// static security check must not let through. `marker` is the text on the
/// single line the violation must point at.
const FORMS: &[(&str, &str, Form)] = &[
    ("string plain -c", "listen_addresses=*", |i| format!("{i}command: postgres -c listen_addresses=*")),
    ("string quoted --listen-addresses", "listen-addresses", |i| {
        format!("{i}command: \"--listen-addresses=*\"")
    }),
    ("string single-quoted", "listen_addresses", |i| {
        format!("{i}command: 'postgres -c listen_addresses=0.0.0.0'")
    }),
    ("string -clisten_addresses", "-clisten_addresses", |i| {
        format!("{i}command: postgres -clisten_addresses='*'")
    }),
    ("string --listen_addresses", "--listen_addresses", |i| {
        format!("{i}command: postgres --listen_addresses=*")
    }),
    ("string upper case", "LISTEN_ADDRESSES", |i| format!("{i}command: postgres -c LISTEN_ADDRESSES=*")),
    ("string mixed case dash", "Listen-Addresses", |i| format!("{i}command: postgres --Listen-Addresses=*")),
    ("value equal to the conf", "listen_addresses", |i| {
        format!("{i}command: [\"-c\", \"listen_addresses=127.0.0.1,172.31.101.10\"]")
    }),
    ("flow one line split items", "listen_addresses", |i| {
        format!("{i}command: [\"-c\", \"listen_addresses=*\"]")
    }),
    ("flow one line single item", "listen_addresses", |i| {
        format!("{i}command: ['--listen_addresses=0.0.0.0']")
    }),
    ("flow with trailing comment", "listen_addresses", |i| {
        format!("{i}command: [\"-c\", \"listen_addresses=*\"] # tuning")
    }),
    ("flow after --config", "listen_addresses", |i| {
        format!("{i}command: [\"--config\", \"/etc/toolaah/site.toml\", \"-c\", \"listen_addresses=*\"]")
    }),
    ("flow multi-line", "listen_addresses", |i| {
        format!("{i}command: [\n{i}  \"-c\",\n{i}  \"listen_addresses=*\"\n{i}  ]")
    }),
    ("flow multi-line, flag on key line", "listen_addresses", |i| {
        format!("{i}command: [\"-c\",\n{i}  \"listen_addresses=*\"]")
    }),
    ("block list dash indented", "listen_addresses", |i| {
        format!("{i}command:\n{i}  - -c\n{i}  - listen_addresses=*")
    }),
    ("block list dash at key indent", "listen_addresses", |i| {
        format!("{i}command:\n{i}- -c\n{i}- listen_addresses=*")
    }),
    ("block list quoted items", "listen-addresses", |i| {
        format!("{i}command:\n{i}  - \"--config\"\n{i}  - \"/etc/toolaah/site.toml\"\n{i}  - \"--listen-addresses=*\"")
    }),
    ("block scalar folded", "listen_addresses", |i| {
        format!("{i}command: >\n{i}  postgres -c listen_addresses=*")
    }),
    ("block scalar literal", "listen_addresses", |i| {
        format!("{i}command: |\n{i}  postgres\n{i}  -c listen_addresses=*")
    }),
    ("block scalar folded strip", "listen_addresses", |i| {
        format!("{i}command: >-\n{i}  postgres\n{i}    -c listen_addresses=*")
    }),
];

fn want_for(compose: &str, marker: &str, service: &str) -> String {
    format!("compose.yaml:{}: {CMD_REASON_PREFIX}{service}", line_of(compose, marker))
}

/// R2, AC5, AC6: every command form on `toolaah-postgres` gives exit 1
/// and exactly one violation line, at the line holding the override.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn command_every_form_rejected_on_postgres() {
    let real = Trio::real();
    let mut misses = Vec::new();
    for (name, marker, form) in FORMS {
        let compose = replace_command(&real.compose, "toolaah-postgres", |i, _| form(i));
        let want = want_for(&compose, marker, "toolaah-postgres");
        let r = check_trio(&real.with_compose(compose));
        if let Err(e) = exactly(&r, &[want]) {
            misses.push(format!("[{name}] {e}"));
        }
    }
    all_ok(misses);
}

/// R2: the rule applies to every service, named in the message: the second
/// service on the `toolaah-postgres` image (`toolaah-backup`) and a service
/// on another image (`toolaah-core`).
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn command_other_services_named() {
    let real = Trio::real();
    let mut misses = Vec::new();
    for svc in ["toolaah-backup", "toolaah-core", "toolaah-wa-bridge"] {
        for (name, marker, form) in [FORMS[0], FORMS[8], FORMS[14], FORMS[17]] {
            let compose = replace_command(&real.compose, svc, |i, _| form(i));
            let want = want_for(&compose, marker, svc);
            let r = check_trio(&real.with_compose(compose));
            if let Err(e) = exactly(&r, &[want]) {
                misses.push(format!("[{svc} / {name}] {e}"));
            }
        }
    }
    all_ok(misses);
}

/// R2: two services overriding at once give two lines, each at its own
/// line and naming its own service.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn command_two_services_two_lines() {
    let real = Trio::real();
    let compose = replace_command(&real.compose, "toolaah-postgres", |i, _| {
        format!("{i}command: [\"-c\", \"listen_addresses=*\"]")
    });
    let compose = replace_command(&compose, "toolaah-backup", |i, _| {
        format!("{i}command:\n{i}  - -c\n{i}  - listen-addresses=0.0.0.0")
    });
    let want = [
        want_for(&compose, "listen_addresses=*", "toolaah-postgres"),
        want_for(&compose, "listen-addresses=0.0.0.0", "toolaah-backup"),
    ];
    exactly(&check_trio(&real.with_compose(compose)), &want).unwrap();
}

/// R2, AC6: `listen_addresses` outside a `command:` value is not this
/// rule's business: comments (own line, inside a block list, after a flow
/// list) and other keys such as `environment:` and `labels:`. The real
/// command around them stays as it is, and the run is clean.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn command_comments_and_other_keys_accepted() {
    let cases: &[(&str, Edit)] = &[
        ("comment line after command", |i, l| format!("{l}\n{i}# -c listen_addresses=*")),
        ("commented-out command", |i, l| format!("{i}# command: [\"-c\", \"listen_addresses=*\"]\n{l}")),
        ("trailing comment on real command", |_, l| format!("{l} # never pass -c listen_addresses here")),
        ("comment inside block list", |i, _| {
            format!("{i}command:\n{i}  - --config\n{i}  # - -c listen_addresses=*\n{i}  - /etc/toolaah/site.toml")
        }),
        ("indented comment after flow command", |i, _| {
            format!("{i}command: [\"--config\", \"/etc/toolaah/site.toml\"]\n{i}  # listen_addresses=*")
        }),
        ("environment entry", |i, l| format!("{l}\n{i}environment:\n{i}  PGOPTIONS: \"-c listen_addresses=*\"")),
        ("labels entry", |i, l| format!("{l}\n{i}labels:\n{i}  - \"note=listen_addresses lives in postgresql.conf\"")),
        ("block list then other key", |i, _| {
            format!("{i}command:\n{i}  - --config\n{i}  - /etc/toolaah/site.toml\n{i}labels:\n{i}  - listen_addresses-note")
        }),
        ("block scalar then other key", |i, _| {
            format!("{i}command: >\n{i}  --config /etc/toolaah/site.toml\n{i}labels:\n{i}  - listen_addresses-note")
        }),
    ];
    let real = Trio::real();
    let mut misses = Vec::new();
    for (name, f) in cases {
        let compose = replace_command(&real.compose, "toolaah-postgres", f);
        if let Err(e) = clean(&check_trio(&real.with_compose(compose))) {
            misses.push(format!("[{name}] {e}"));
        }
    }
    all_ok(misses);
}

/// R2, R3, AC8: a CRLF copy gives the same line and reason with no `\r`,
/// and a command override does not mask an existing compose rule (an
/// unbound port is still reported too).
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn command_crlf_and_alongside_other_rules() {
    let real = Trio::real();
    let compose = replace_command(&real.compose, "toolaah-postgres", |i, _| {
        format!("{i}command:\n{i}- -c\n{i}- listen_addresses=*")
    });
    let want = [want_for(&compose, "listen_addresses=*", "toolaah-postgres")];
    let r = check_trio(&real.with_compose(compose.clone()).crlf());
    exactly(&r, &want).unwrap();
    assert!(!r.stderr.contains('\r'), "stderr carries a \\r: {:?}", r.stderr);

    assert!(compose.contains("\"127.0.0.1:5432:5432\""), "real compose publishes 127.0.0.1:5432:5432");
    let bad = compose.replace("\"127.0.0.1:5432:5432\"", "\"5432:5432\"");
    let r = check_trio(&real.with_compose(bad));
    assert_eq!(r.code, Some(1), "{}", r.describe());
    assert!(
        r.err_lines().iter().any(|l| l.trim_end().ends_with(want[0].as_str())),
        "command line missing when a port is also bad\n{}",
        r.describe()
    );
    assert!(r.err_lines().len() >= 2, "both rules must report\n{}", r.describe());
}
