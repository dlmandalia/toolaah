//! CR-111 R1: `include`, `include_if_exists` and `include_dir` in
//! `postgresql.conf` are violations `<file>:<line>: <directive> directive is
//! not allowed` (directive in lower case). Requirement / AC per doc line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::support::{Trio, all_ok, append, check_trio, clean, exactly, line_of};

fn reason(directive: &str) -> String {
    format!("{directive} directive is not allowed")
}

/// R1, AC3, AC4: each directive name, in either `name 'v'` or `name = 'v'`
/// form, any case, with or without leading blanks or a trailing comment,
/// gives exactly one line naming the file, the directive's line and the
/// lower-case directive. The rest of the conf is the real file, so no
/// other rule fires.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn include_each_form_rejected_with_line_and_name() {
    let cases: &[(&str, &str)] = &[
        ("include 'extra.conf'", "include"),
        ("include = 'extra.conf'", "include"),
        ("include='extra.conf'", "include"),
        ("INCLUDE 'extra.conf'", "include"),
        ("  include 'extra.conf'", "include"),
        ("include 'extra.conf' # local tuning", "include"),
        ("include_if_exists 'extra.conf'", "include_if_exists"),
        ("INCLUDE_IF_EXISTS = 'extra.conf'", "include_if_exists"),
        ("Include_If_Exists\t'/etc/toolaah/pg/extra.conf'", "include_if_exists"),
        ("include_dir 'conf.d'", "include_dir"),
        ("include_dir = 'conf.d'", "include_dir"),
        ("Include_Dir 'conf.d'", "include_dir"),
    ];
    let real = Trio::real();
    let mut misses = Vec::new();
    for (line, directive) in cases {
        let conf = append(&real.conf, line);
        let n = line_of(&conf, line);
        let r = check_trio(&real.with_conf(conf));
        if let Err(e) = exactly(&r, &[format!("postgresql.conf:{n}: {}", reason(directive))]) {
            misses.push(format!("[{line:?}] {e}"));
        }
    }
    all_ok(misses);
}

/// R1: a directive placed before `listen_addresses` (not just appended) is
/// reported at its own line, and every active directive is reported, not
/// only the last.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn include_every_directive_reported() {
    let real = Trio::real();
    let mut conf = String::from("include_dir 'conf.d'\n");
    conf.push_str(&real.conf);
    let conf = append(&conf, "include 'a.conf'");
    let conf = append(&conf, "include_if_exists 'b.conf'");
    let conf = append(&conf, "include 'c.conf'");
    let want = vec![
        format!("postgresql.conf:1: {}", reason("include_dir")),
        format!("postgresql.conf:{}: {}", line_of(&conf, "'a.conf'"), reason("include")),
        format!("postgresql.conf:{}: {}", line_of(&conf, "'b.conf'"), reason("include_if_exists")),
        format!("postgresql.conf:{}: {}", line_of(&conf, "'c.conf'"), reason("include")),
    ];
    let r = check_trio(&real.with_conf(conf));
    exactly(&r, &want).unwrap();
}

/// R1, AC7: comments and names that only start with a directive word are
/// not reported; the conf still passes clean.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn include_comments_and_lookalikes_accepted() {
    let lines: &[&str] = &[
        "# include 'x.conf'",
        "#include_dir 'conf.d'",
        "   # include_if_exists = 'x.conf'",
        "include_foo = 1",
        "includes = 1",
        "include_dirs = 'conf.d'",
        "include_if_exists_x = 'y'",
        "work_mem = 4MB # include 'x.conf'",
        "application_name = 'include'",
    ];
    let real = Trio::real();
    let mut misses = Vec::new();
    for line in lines {
        let r = check_trio(&real.with_conf(append(&real.conf, line)));
        if let Err(e) = clean(&r) {
            misses.push(format!("[{line:?}] {e}"));
        }
    }
    // All together, too.
    let mut conf = real.conf.clone();
    for line in lines {
        conf = append(&conf, line);
    }
    if let Err(e) = clean(&check_trio(&real.with_conf(conf))) {
        misses.push(format!("[all look-alikes together] {e}"));
    }
    all_ok(misses);
}

/// R1, R3, AC8: a CRLF copy gives the same message and line (no `\r` in
/// the reason), and the include rule does not hide a bad `listen_addresses`
/// (both are reported).
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn include_crlf_and_alongside_other_rules() {
    let real = Trio::real();
    let conf = append(&real.conf, "include_if_exists = 'extra.conf'");
    let n = line_of(&conf, "include_if_exists");
    let want = [format!("postgresql.conf:{n}: {}", reason("include_if_exists"))];
    let r = check_trio(&real.with_conf(conf.clone()).crlf());
    exactly(&r, &want).unwrap();
    assert!(!r.stderr.contains('\r'), "stderr carries a \\r: {:?}", r.stderr);

    // An extra '*' override as well: the include line is still reported,
    // alongside whatever the existing listen rule prints.
    let conf = append(&conf, "listen_addresses = '*'");
    let r = check_trio(&real.with_conf(conf));
    assert_eq!(r.code, Some(1), "{}", r.describe());
    assert!(
        r.err_lines().iter().any(|l| l.trim_end().ends_with(want[0].as_str())),
        "include line missing when listen_addresses is also bad\n{}",
        r.describe()
    );
    assert!(r.err_lines().len() >= 2, "both rules must report\n{}", r.describe());
}
