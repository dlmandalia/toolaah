//! Replay stack seed and per-case preconditions (CR-170, D-650).
//!
//! **Once per process** ([`seed`], from `Runner::connect`), in this order
//! ([`seed_steps`]):
//!
//! 1. `notes/seed.sql` ([`crate::notes::api::SEED_SQL`]): the `U322 LKS`
//!    legal entity and one issuer, both guarded;
//! 2. the parties of `tests/golden/booking/seed.toml` (read only), one
//!    `psql` batch each ([`party_upsert_sql`]): matched by `display_name`,
//!    inserted under `U322 LKS` with a deterministic code on a miss, roles
//!    (default `client`), lowercased aliases and `tds_rate_bp`. An alias
//!    that already belongs to another party is an error naming the alias;
//! 3. a new `fr60_bullion_jid` version holding the corpus group
//!    [`CORPUS_GROUP_JID`] as a JSON string, only when the latest version
//!    differs ([`bullion_jid_sql`]);
//! 4. `notes/default_issuer.sql` ([`crate::notes::api::DEFAULT_ISSUER_SQL`]),
//!    which adds `default_issuer` only when it is unset;
//! 5. when step 3 or 4 added a row, a restart of each of
//!    [`crate::notes::api::RESTART_SERVICES`] in order (core reads both
//!    settings only when it wires up), each waited on until healthy.
//!
//! A second run adds no row and restarts nothing. The value of
//! `fr60_bullion_jid` stays changed after the run (no teardown seed).
//!
//! **Per case** (`given`, from `Runner::prepare`), as the container
//! superuser through `psql` (`booking_post::db::psql_cmd`), one statement
//! batch each, never changing a grant and never deleting a row:
//!
//! - `isolated` ([`isolate_sql`]): voids every live `source = 'wa'` trade of a
//!   seed party or with a replay message id (`RPL...`), which releases
//!   `trade_dup_key_uq`; expires `OPEN` asks of the corpus group or of a
//!   sender of the case; fails `IN_PROGRESS` replay claims (`key` contains
//!   `RPL`); kills (`DEAD`) `NEW`/`CLAIMED` outbox rows whose payload
//!   targets the corpus group or a seed party number (`booking_post` and
//!   `query_escalate` rows are left alone: their guards forbid `DEAD`). No
//!   `event` row is touched;
//! - `no_prior_trade_for` ([`party_trades_sql`]): the party exists and has no
//!   live trade;
//! - `party_tds` ([`set_tds_sql`]): the rate is set and read back.
//!
//! Every failure is an `Err`, never a skip.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Deserialize;

use super::addrs;
use super::corpus;
use crate::booking_post::db::psql_cmd;
use crate::booking_post::ops::{self, Cmd};
use crate::notes::api::{RESTART_SERVICES, default_issuer_cmd, issuer_added, restart_cmds, seed_cmd};

/// The group every golden case posts to (README "Case file").
pub const CORPUS_GROUP_JID: &str = "120363000000000000@g.us";
/// Settings key of the FR-60 Bullion group JID.
pub const BULLION_JID_KEY: &str = "fr60_bullion_jid";
/// Legal entity every seed party is created under (`notes/seed.sql`).
pub const LEGAL_ENTITY_NAME: &str = "U322 LKS";
/// Prefix of a seed party's `code` when the harness inserts it.
pub const PARTY_CODE_PREFIX: &str = "GC-";
/// Prefix of every replay message id (`Runner::fresh_id`).
pub const REPLAY_ID_PREFIX: &str = "RPL";

/// One `[[party]]` of `seed.toml`, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedParty {
    pub name: String,
    /// Lowercased, trimmed, never empty.
    pub aliases: Vec<String>,
    /// `client` and/or `supplier`; `["client"]` when `role` is absent.
    pub roles: Vec<String>,
    /// From `tds_rate` (`"0.05%"` -> 5); `None` keeps the DB value.
    pub tds_rate_bp: Option<i64>,
}

impl SeedParty {
    pub fn is_supplier(&self) -> bool {
        self.roles.iter().any(|r| r == "supplier")
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSeed {
    party: Vec<RawParty>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawParty {
    name: String,
    aliases: Vec<String>,
    #[serde(default)]
    role: Option<Vec<String>>,
    #[serde(default)]
    tds_rate: Option<String>,
}

/// Parses `seed.toml` text, failing closed: bad TOML, an unknown key, an
/// empty name, a duplicate name or alias, a role other than
/// `client`/`supplier`, or a bad `tds_rate` is an error.
pub fn parse_seed_toml(text: &str) -> Result<Vec<SeedParty>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let raw: RawSeed = toml::from_str(text).map_err(|e| format!("seed.toml: {e}"))?;
    if raw.party.is_empty() {
        return Err("seed.toml: no [[party]]".into());
    }
    let mut names = BTreeSet::new();
    let mut aliases = BTreeSet::new();
    let mut out = Vec::new();
    for p in raw.party {
        let name = p.name.trim().to_string();
        if name.is_empty() {
            return Err("seed.toml: a party has an empty name".into());
        }
        if !names.insert(name.clone()) {
            return Err(format!("seed.toml: party {name:?} is listed twice"));
        }
        let mut al = Vec::new();
        for a in &p.aliases {
            let a = a.trim().to_lowercase();
            if a.is_empty() {
                return Err(format!("seed.toml: party {name:?} has an empty alias"));
            }
            if !aliases.insert(a.clone()) {
                return Err(format!("seed.toml: alias {a:?} is listed twice"));
            }
            al.push(a);
        }
        let roles = match p.role {
            None => vec!["client".to_string()],
            Some(r) if r.is_empty() => {
                return Err(format!("seed.toml: party {name:?} has an empty role list"));
            }
            Some(r) => {
                for x in &r {
                    if x != "client" && x != "supplier" {
                        return Err(format!("seed.toml: party {name:?} has role {x:?}"));
                    }
                }
                r
            }
        };
        let tds_rate_bp = match p.tds_rate {
            None => None,
            Some(r) => Some(
                corpus::tds_rate_bp(&r)
                    .map_err(|e| format!("seed.toml: party {name:?} tds_rate {e}"))?,
            ),
        };
        out.push(SeedParty {
            name,
            aliases: al,
            roles,
            tds_rate_bp,
        });
    }
    Ok(out)
}

/// Reads and parses `tests/golden/booking/seed.toml` (read only).
pub fn load_seed_parties() -> Result<Vec<SeedParty>, String> {
    let path = addrs::golden_seed_toml();
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("seed.toml {}: {e}", path.display()))?;
    parse_seed_toml(&text)
}

/// A SQL string literal (`'` doubled). Refuses a NUL or a backslash, which
/// the corpus never has.
pub fn sql_str(s: &str) -> Result<String, String> {
    if s.contains('\0') || s.contains('\\') {
        return Err(format!("refusing to quote {s:?} into SQL"));
    }
    Ok(format!("'{}'", s.replace('\'', "''")))
}

/// Deterministic `party.code` for a seed party the harness inserts:
/// `GC-` + the name uppercased, every run of non-alphanumerics as one `-`
/// (`"PAREKH BROTHERS RAJKOT"` -> `GC-PAREKH-BROTHERS-RAJKOT`).
pub fn party_code(name: &str) -> String {
    let mut code = String::from(PARTY_CODE_PREFIX);
    let mut dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            code.push(c.to_ascii_uppercase());
            dash = false;
        } else if !dash && !code.ends_with('-') {
            code.push('-');
            dash = true;
        }
    }
    code.trim_end_matches('-').to_string()
}

/// One party's upsert as a `do` block: match by `display_name`, insert on
/// a miss, set `tds_rate_bp` when the seed gives one, add missing roles and
/// aliases. An alias owned by another party raises
/// `cr170 seed: alias "<alias>" belongs to party <id>, not <name>`.
pub fn party_upsert_sql(p: &SeedParty) -> Result<String, String> {
    let name = sql_str(&p.name)?;
    let code = sql_str(&party_code(&p.name))?;
    let le = sql_str(LEGAL_ENTITY_NAME)?;
    let mut body = format!(
        "declare pid bigint; le bigint; other bigint;\n\
         begin\n\
         select id into le from legal_entity where name = {le} order by id limit 1;\n\
         if le is null then raise exception 'cr170 seed: legal entity % is missing', {le}; end if;\n\
         select id into pid from party where display_name = {name} order by id limit 1;\n\
         if pid is null then\n\
         insert into party (code, display_name, legal_entity_id) values ({code}, {name}, le) returning id into pid;\n\
         end if;\n"
    );
    if let Some(bp) = p.tds_rate_bp {
        body.push_str(&format!(
            "update party set tds_rate_bp = {bp}, version = version + 1, updated_at = now() \
             where id = pid and tds_rate_bp <> {bp};\n"
        ));
    }
    for r in &p.roles {
        let r = sql_str(r)?;
        body.push_str(&format!(
            "insert into party_role (party_id, role) values (pid, {r}) on conflict (party_id, role) do nothing;\n"
        ));
    }
    for a in &p.aliases {
        let a = sql_str(a)?;
        body.push_str(&format!(
            "other := null;\n\
             select party_id into other from party_alias where alias_norm = {a};\n\
             if other is null then insert into party_alias (party_id, alias_norm) values (pid, {a});\n\
             elsif other <> pid then raise exception 'cr170 seed: alias \"%\" belongs to party %, not %', {a}, other, {name};\n\
             end if;\n"
        ));
    }
    body.push_str("end");
    Ok(format!("do $cr170$\n{body}\n$cr170$;"))
}

/// Adds `fr60_bullion_jid` = `"<CORPUS_GROUP_JID>"` as the next version
/// only when the latest version differs; `returning` prints the new `ver`.
pub fn bullion_jid_sql() -> String {
    let key = BULLION_JID_KEY;
    format!(
        "insert into setting (key, ver, value, set_by) \
         select '{key}', coalesce(max(ver), 0) + 1, to_jsonb('{CORPUS_GROUP_JID}'::text), 'system' \
         from setting where key = '{key}' \
         having (select value from setting where key = '{key}' order by ver desc limit 1) \
         is distinct from to_jsonb('{CORPUS_GROUP_JID}'::text) \
         returning ver;"
    )
}

/// Whether a guarded insert added its row, from its `returning` output:
/// no row is "already there", one positive integer is "added", anything
/// else is an error.
pub fn row_added(what: &str, out: &str) -> Result<bool, String> {
    let rows: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match rows.as_slice() {
        [] => Ok(false),
        [one] => match one.parse::<i64>() {
            Ok(n) if n > 0 => Ok(true),
            _ => Err(format!("{what}: returned {one:?}, not a positive integer")),
        },
        _ => Err(format!("{what}: want at most one row, got {}: {out:?}", rows.len())),
    }
}

/// What one seed run did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedReport {
    pub parties: usize,
    pub jid_added: bool,
    pub issuer_added: bool,
    /// Services restarted, in order.
    pub restarted: Vec<String>,
}

/// The seed steps (module doc), with commands run by `run` and health
/// waited on by `wait` (injected, so the order is testable without a
/// stack). Every failure is an `Err` prefixed `replay seed (CR-170):`.
pub fn seed_steps(
    parties: &[SeedParty],
    mut run: impl FnMut(&Cmd) -> Result<String, String>,
    mut wait: impl FnMut(&str) -> Result<(), String>,
) -> Result<SeedReport, String> {
    let mut steps = || -> Result<SeedReport, String> {
        let mut rep = SeedReport::default();
        run(&seed_cmd())?;
        for p in parties {
            run(&psql_cmd(&party_upsert_sql(p)?))?;
            rep.parties += 1;
        }
        rep.jid_added = row_added(BULLION_JID_KEY, &run(&psql_cmd(&bullion_jid_sql()))?)?;
        rep.issuer_added = issuer_added(&run(&default_issuer_cmd())?).map_err(|e| e.0)?;
        if rep.jid_added || rep.issuer_added {
            for svc in RESTART_SERVICES {
                for cmd in restart_cmds(svc) {
                    run(&cmd)?;
                }
                wait(svc)?;
                rep.restarted.push(svc.to_string());
            }
        }
        Ok(rep)
    };
    steps().map_err(|e| format!("replay seed (CR-170): {e}"))
}

fn run_seed() -> Result<SeedReport, String> {
    let parties = load_seed_parties().map_err(|e| format!("replay seed (CR-170): {e}"))?;
    seed_steps(
        &parties,
        |cmd| ops::run(cmd).map_err(|e| e.0),
        |svc| ops::wait_service(svc).map_err(|e| e.0),
    )
}

/// Runs [`seed_steps`] once per process; every later call gets the same
/// result (an `Err` stays an `Err`).
pub fn seed() -> Result<SeedReport, String> {
    static SEEDED: OnceLock<Result<SeedReport, String>> = OnceLock::new();
    SEEDED.get_or_init(run_seed).clone()
}

fn names_list(parties: &[SeedParty]) -> Result<String, String> {
    let v = parties
        .iter()
        .map(|p| sql_str(&p.name))
        .collect::<Result<Vec<_>, _>>()?;
    if v.is_empty() {
        return Err("no seed party".into());
    }
    Ok(v.join(", "))
}

/// Digits of a JID before `@`.
pub fn jid_digits(jid: &str) -> String {
    super::stub::digits(jid)
}

/// The `isolated` batch (module doc). `chats` are the corpus group and the
/// case's senders (full JIDs). Statements run in one implicit transaction.
pub fn isolate_sql(parties: &[SeedParty], chats: &[String]) -> Result<String, String> {
    let names = names_list(parties)?;
    let mut ask_or = Vec::new();
    let mut out_or = Vec::new();
    for c in chats {
        let d = jid_digits(c);
        if d.len() < 8 {
            return Err(format!("chat {c:?} has no usable number"));
        }
        ask_or.push(format!("chat_jid = {}", sql_str(c)?));
        ask_or.push(format!("chat_jid like '{d}@%'"));
    }
    if ask_or.is_empty() {
        return Err("no chat to isolate".into());
    }
    let group = jid_digits(CORPUS_GROUP_JID);
    out_or.push(format!("payload::text like '%{group}%'"));
    out_or.push(format!("coalesce(dest_jid, '') like '{group}@%'"));
    out_or.push(format!(
        "exists (select 1 from party_number pn join party p on p.id = pn.party_id \
         where p.display_name in ({names}) \
         and length(regexp_replace(split_part(pn.wa_number, '@', 1), '[^0-9]', '', 'g')) >= 8 \
         and outbox.payload::text like '%' || regexp_replace(split_part(pn.wa_number, '@', 1), '[^0-9]', '', 'g') || '%')"
    ));
    Ok(format!(
        "update trade set void = true, version = version + 1, updated_at = now() \
         where not void and source = 'wa' and (src_msg_id like '{REPLAY_ID_PREFIX}%' \
         or counterparty_id in (select id from party where display_name in ({names})));\n\
         update ask set state = 'EXPIRED', version = version + 1, updated_at = now() \
         where state = 'OPEN' and ({});\n\
         update msg_claim set state = 'FAILED', updated_at = now() \
         where state = 'IN_PROGRESS' and key like '%{REPLAY_ID_PREFIX}%';\n\
         update outbox set state = 'DEAD' \
         where state in ('NEW', 'CLAIMED') and kind not in ('booking_post', 'query_escalate') \
         and ({});",
        ask_or.join(" or "),
        out_or.join(" or "),
    ))
}

/// `<parties named name>|<live trades of that party>`.
pub fn party_trades_sql(name: &str) -> Result<String, String> {
    let n = sql_str(name)?;
    Ok(format!(
        "select (select count(*) from party where display_name = {n}), \
         (select count(*) from trade t join party p on p.id = t.counterparty_id \
         where p.display_name = {n} and not t.void);"
    ))
}

/// Sets `tds_rate_bp` of the party named `name` and prints it back.
pub fn set_tds_sql(name: &str, bp: i64) -> Result<String, String> {
    let n = sql_str(name)?;
    Ok(format!(
        "update party set tds_rate_bp = {bp}, version = version + 1, updated_at = now() \
         where display_name = {n} and tds_rate_bp <> {bp};\n\
         select tds_rate_bp from party where display_name = {n} order by id;"
    ))
}

/// The id of the party named `name` (lowest id).
pub fn party_id_sql(name: &str) -> Result<String, String> {
    let n = sql_str(name)?;
    Ok(format!(
        "select id from party where display_name = {n} order by id limit 1;"
    ))
}

/// `<counterparty_id>|<total qty_packages>` of the trades written by
/// `msg_ids` (replay ids only), one row per counterparty.
pub fn case_trade_parties_sql(msg_ids: &[String]) -> Result<String, String> {
    if msg_ids.is_empty() {
        return Err("no message id".into());
    }
    let ids = msg_ids
        .iter()
        .map(|m| {
            if m.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                Ok(format!("'{m}'"))
            } else {
                Err(format!("refusing message id {m:?}"))
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!(
        "select counterparty_id, coalesce(sum(qty_packages), 0) from trade \
         where src_msg_id in ({}) group by counterparty_id order by counterparty_id;",
        ids.join(", ")
    ))
}

/// `psql -A -t -F '|'` rows of integers.
pub fn int_rows(out: &str) -> Result<Vec<Vec<i64>>, String> {
    out.lines()
        .map(|l| l.trim_end_matches('\r').trim())
        .filter(|l| !l.is_empty())
        .map(|l| {
            l.split('|')
                .map(|c| {
                    c.trim()
                        .parse::<i64>()
                        .map_err(|e| format!("psql cell {c:?} is not an integer: {e}"))
                })
                .collect()
        })
        .collect()
}
