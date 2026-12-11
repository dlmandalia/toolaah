#!/usr/bin/env bash
# U2.14 checks (M33, compose up PC): deploy/compose.yaml, deploy/site/pc/site.toml, deploy/pg/*,
# ops/restart-check.sh and contracts/sql/0110_role_mon.sql. Sources: 04-lld/02-w2-standby.md §1,
# 03-hld-deploy.md §1-3, ADR-018, contracts/schemas/site.schema.json.
#
# Usage: bash evidence/U2.14/check.sh [<superuser URL to a throwaway PostgreSQL 16 maintenance db>]
#   e.g. bash evidence/U2.14/check.sh postgresql://postgres@localhost:5432/postgres
# Without the URL the role part of AT-NFR-8-a is skipped. With it, the role toolaah_mon is
# dropped and recreated on that server, so give it a throwaway cluster only.
# Needs only docker (compose v2), python3 (stdlib), psql and git. Reads no environment
# variables and no secret files. Prints one PASS/FAIL line per check; exits non-zero on any FAIL.
set -uo pipefail

if [[ $# -gt 1 ]]; then
  echo "usage: $0 [<superuser URL to a throwaway PostgreSQL 16 maintenance db>]" >&2
  exit 2
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT" || exit 2
COMPOSE=deploy/compose.yaml
SITE=deploy/site/pc/site.toml
PG_CONF=deploy/pg/postgresql.conf
PG_HBA=deploy/pg/pg_hba.conf
SCHEMA=contracts/schemas/site.schema.json
RESTART=ops/restart-check.sh
MIGRATION=contracts/sql/0110_role_mon.sql
TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

failed=0
# report <PASS|FAIL> <id> [<reason>]
report() {
  if [[ $1 == PASS ]]; then
    echo "PASS $2"
  else
    echo "FAIL $2${3:+: $3}"
    failed=1
  fi
}
# check <id> <command...>: PASS when the command succeeds; its stderr is shown indented.
check() {
  local id=$1
  shift
  if "$@" 2>"$TMP_DIR/err"; then
    report PASS "$id"
  else
    report FAIL "$id"
    sed 's/^/  /' "$TMP_DIR/err"
  fi
}
# run_py <script> <args...>: runs a python check that prints its own PASS/FAIL lines.
run_py() {
  local out
  out=$(python3 -I -B -c "$1" "${@:2}" 2>&1)
  echo "$out"
  [[ $out == *FAIL* || -z $out ]] && failed=1
  return 0
}

# ---- AT-NFR-11-a: config -q per profile ------------------------------------------------------

compose() { docker compose -p toolaah -f "$COMPOSE" "$@"; }

config_quiet() {
  local out
  [[ -f $COMPOSE ]] || { echo "missing $COMPOSE" >&2; return 1; }
  out=$(compose "$@" config -q 2>&1) || { echo "$out" >&2; return 1; }
  [[ -z $out ]] || { echo "output: $out" >&2; return 1; }
}

check "AT-NFR-11-a config -q (no profile)" config_quiet
for p in primary local-ai standby wa; do
  check "AT-NFR-11-a config -q --profile $p" config_quiet --profile "$p"
done

# ---- compose model checks (AT-NFR-11-a, AT-NFR-15-a, AT-NFR-20-a, AT-NFR-21-a) -----------------

JSON="$TMP_DIR/compose.json"
if compose --profile primary --profile local-ai --profile standby --profile wa config --format json \
  >"$JSON" 2>"$TMP_DIR/err"; then
  run_py '
import json, re, sys, tomllib
root, path, raw_path, site_path = sys.argv[1:5]
cfg = json.load(open(path))
raw = open(raw_path, encoding="utf-8").read()
try:
    site = tomllib.load(open(site_path, "rb"))
except Exception as e:
    site = {}
GIB = 1024 ** 3
MIB = 1024 ** 2
# service: (profiles, memory limit bytes, healthcheck script, secrets)
EXPECT = {
    "toolaah-postgres": (["primary", "standby"], 4 * GIB, "check-toolaah-postgres.sh",
                         ["pg_repl_password", "pg_superuser_password"]),
    "toolaah-core": (["primary"], 1 * GIB, "check-toolaah-core.sh",
                     ["core_bridge_token", "pg_app_password", "pg_mon_password", "sheets_sa.json",
                      "smtp_password"]),
    "toolaah-ai-adapter": (["primary"], 1536 * MIB, "check-toolaah-ai-adapter.sh",
                           ["claude_credentials.json", "codex_auth.json", "openai_key"]),
    "toolaah-qwen": (["local-ai", "primary"], 6 * GIB, "check-toolaah-qwen.sh", []),
    "toolaah-backup": (["primary"], 256 * MIB, "check-toolaah-backup.sh", ["pg_repl_password"]),
    "toolaah-wa-bridge": (["wa"], 256 * MIB, "check-toolaah-wa-bridge.sh", ["core_bridge_token"]),
}
VOLUMES = {"pgdata": "toolaah-postgres", "ai-cli-home": "toolaah-ai-adapter", "models": "toolaah-qwen",
           "walarchive": "toolaah-backup", "waqueue": "toolaah-wa-bridge"}
SITE_TARGET = "/etc/toolaah/site.toml"
RO_BINDS = {SITE_TARGET: root + "/deploy/site/pc/site.toml",
            "/etc/toolaah/pg/postgresql.conf": root + "/deploy/pg/postgresql.conf",
            "/etc/toolaah/pg/pg_hba.conf": root + "/deploy/pg/pg_hba.conf"}
SECRET_DIR = root + "/deploy/site/pc/secrets/"
IMAGE = re.compile(r"^toolaah-[a-z0-9-]+@sha256:[0-9a-f]{64}$")
services = cfg.get("services", {})

def out(at, name, errs):
    if errs:
        print("FAIL %s %s: %s" % (at, name, "; ".join(errs)))
    else:
        print("PASS %s %s" % (at, name))

def each(fn):
    errs = []
    for name in sorted(EXPECT):
        s = services.get(name)
        if s is None:
            errs.append(name + " missing")
            continue
        e = fn(name, s)
        if e:
            errs.append("%s: %s" % (name, e))
    return errs

def published(s):
    return [(p.get("host_ip"), p.get("target"), str(p.get("published"))) for p in s.get("ports") or []]

# AT-NFR-11-a: one Compose file, six services, profiles, config from site.toml, no env.
errs = [] if cfg.get("name") == "toolaah" else ["name is %r" % cfg.get("name")]
if sorted(services) != sorted(EXPECT):
    errs.append("services %s" % sorted(services))
out("AT-NFR-11-a", "project toolaah with the six services", errs)
out("AT-NFR-11-a", "profiles per service",
    each(lambda n, s: None if sorted(s.get("profiles") or []) == EXPECT[n][0]
         else "profiles %s" % s.get("profiles")))
out("AT-NFR-11-a", "command --config /etc/toolaah/site.toml",
    each(lambda n, s: None if s.get("command") == ["--config", SITE_TARGET]
         else "command %s" % s.get("command")))
out("AT-NFR-11-a", "site.toml bind-mounted read-only",
    each(lambda n, s: None if any(v.get("type") == "bind" and v.get("target") == SITE_TARGET
                                  and v.get("source") == RO_BINDS[SITE_TARGET] and v.get("read_only")
                                  for v in s.get("volumes") or []) else "no read-only site.toml bind"))
env = [n for n, s in services.items() if "environment" in s or "env_file" in s]
env += ["line %d: %s" % (i, l.strip()) for i, l in enumerate(raw.splitlines(), 1)
        if re.match(r"^\s*-?\s*(environment|env_file)\s*:", l)]
env += ["line %d: interpolation %s" % (i, l.strip()) for i, l in enumerate(raw.splitlines(), 1)
        if re.search(r"\$\{|\$[A-Za-z_]", l)]
out("AT-NFR-11-a", "no environment, env_file or ${...} interpolation", env)
out("AT-NFR-11-a", "restart unless-stopped",
    each(lambda n, s: None if s.get("restart") == "unless-stopped" else "restart %s" % s.get("restart")))
def mem(n, s):
    got = (((s.get("deploy") or {}).get("resources") or {}).get("limits") or {}).get("memory")
    return None if got is not None and int(got) == EXPECT[n][1] else "memory limit %s" % got
out("AT-NFR-11-a", "memory limits", each(mem))
core = services.get("toolaah-core", {})
errs = [] if core.get("stop_grace_period") == "40s" else ["core stop_grace_period %s" % core.get("stop_grace_period")]
dep = (core.get("depends_on") or {}).get("toolaah-postgres") or {}
if dep.get("condition") != "service_healthy":
    errs.append("core depends_on toolaah-postgres %s" % dep)
out("AT-NFR-11-a", "core stop_grace_period 40s and depends_on postgres healthy", errs)
errs = []
top = cfg.get("secrets") or {}
for k, v in sorted(top.items()):
    if set(v) - {"name", "file"} or v.get("file") != SECRET_DIR + k:
        errs.append("secret %s source %s" % (k, v))
def secrets(n, s):
    got = s.get("secrets") or []
    names = sorted(x.get("source") for x in got)
    if names != sorted(EXPECT[n][3]):
        return "secrets %s" % names
    bad = [x for x in got if x.get("target") not in (None, "/run/secrets/" + x.get("source"))]
    return "targets %s" % bad if bad else None
errs += each(secrets)
used = sorted({x for e in EXPECT.values() for x in e[3]})
if sorted(top) != used:
    errs.append("top-level secrets %s" % sorted(top))
out("AT-NFR-11-a", "compose secrets from deploy/site/pc/secrets, only those used", errs)
http_port = (site.get("http") or {}).get("port")
want_ports = {"toolaah-postgres": [("127.0.0.1", 5432, "5432")],
              "toolaah-core": [("127.0.0.1", http_port, str(http_port))]}
out("AT-NFR-11-a", "published ports on 127.0.0.1: postgres 5432, core http.port, nothing else",
    each(lambda n, s: None if published(s) == want_ports.get(n, []) else "ports %s" % published(s)))
ipam = (((cfg.get("networks") or {}).get("default") or {}).get("ipam") or {}).get("config") or []
errs = [] if [x.get("subnet") for x in ipam] == ["172.31.101.0/24"] else ["default network ipam config %s" % ipam]
pg_net = ((services.get("toolaah-postgres") or {}).get("networks") or {}).get("default") or {}
if pg_net.get("ipv4_address") != "172.31.101.10":
    errs.append("toolaah-postgres ipv4_address %s" % pg_net.get("ipv4_address"))
out("AT-NFR-11-a", "default network subnet 172.31.101.0/24, toolaah-postgres at 172.31.101.10", errs)

# AT-NFR-15-a: data on named volumes only; binds are read-only config files.
errs = [] if sorted(cfg.get("volumes") or {}) == sorted(VOLUMES) else ["volumes %s" % sorted(cfg.get("volumes") or {})]
def mounts(n, s):
    bad = []
    for v in s.get("volumes") or []:
        t, src, dst = v.get("type"), v.get("source"), v.get("target")
        if t == "volume" and VOLUMES.get(src) == n:
            continue
        if t == "bind" and v.get("read_only") and RO_BINDS.get(dst) == src:
            continue
        bad.append("%s %s:%s%s" % (t, src, dst, ":ro" if v.get("read_only") else ""))
    return ", ".join(bad) or None
errs += each(mounts)
for vol, owner in sorted(VOLUMES.items()):
    if not any(v.get("type") == "volume" and v.get("source") == vol
               for v in services.get(owner, {}).get("volumes") or []):
        errs.append("%s not mounted on %s" % (vol, owner))
out("AT-NFR-15-a", "named volumes only, read-only config binds", errs)

# AT-NFR-20-a: every image a toolaah-* name pinned by digest.
out("AT-NFR-20-a", "images toolaah-*@sha256:<64 hex>",
    each(lambda n, s: None if IMAGE.match(s.get("image") or "") else "image %s" % s.get("image")))

# AT-NFR-21-a: every service has an enabled healthcheck running its U1.103 script.
def health(n, s):
    h = s.get("healthcheck")
    if not h:
        return "no healthcheck"
    t = h.get("test") or []
    if h.get("disable") or not t or t[0] not in ("CMD", "CMD-SHELL"):
        return "healthcheck disabled or invalid %s" % t
    return None if any(x.endswith("/" + EXPECT[n][2]) for x in t) else "healthcheck test %s" % t
out("AT-NFR-21-a", "healthcheck per service", each(health))
' "$ROOT" "$JSON" "$COMPOSE" "$SITE"
else
  report FAIL "AT-NFR-11-a compose config --format json"
  sed 's/^/  /' "$TMP_DIR/err"
  for at in AT-NFR-15-a AT-NFR-20-a AT-NFR-21-a; do
    report FAIL "$at compose model" "compose config failed"
  done
fi

if [[ -f $COMPOSE ]]; then
  check "AT-NFR-20-a deploy/images/pin-check.sh" bash deploy/images/pin-check.sh "$COMPOSE"
else
  report FAIL "AT-NFR-20-a deploy/images/pin-check.sh" "missing $COMPOSE"
fi

# ---- AT-NFR-8-a (config part): site.toml, postgresql.conf, pg_hba.conf, no topology constants ---

run_py '
import ipaddress, json, re, sys, tomllib
site_path, schema_path, conf_path, hba_path = sys.argv[1:5]

def out(name, errs):
    if errs:
        print("FAIL AT-NFR-8-a %s: %s" % (name, "; ".join(errs)))
    else:
        print("PASS AT-NFR-8-a %s" % name)

def read(path):
    try:
        return open(path, encoding="utf-8").read()
    except OSError as e:
        return None

# Validates the JSON Schema keywords site.schema.json uses; an unknown keyword is an error.
KNOWN = {"$schema", "$id", "title", "description", "default", "type", "additionalProperties",
         "required", "properties", "enum", "minLength", "minimum", "maximum", "minItems", "items", "not"}
def validate(v, s, at, errs):
    for k in set(s) - KNOWN:
        errs.append("%s: schema keyword %s not supported by this check" % (at, k))
    if "enum" in s and v not in s["enum"]:
        errs.append("%s: %r not in %s" % (at, v, s["enum"]))
    t = s.get("type")
    if t == "object":
        if not isinstance(v, dict):
            return errs.append("%s: not a table" % at)
        for r in s.get("required", []):
            if r not in v:
                errs.append("%s: missing %s" % (at, r))
        props = s.get("properties", {})
        for k, x in v.items():
            if k in props:
                validate(x, props[k], at + "." + k, errs)
            elif s.get("additionalProperties", True) is False:
                errs.append("%s: unknown key %s" % (at, k))
    elif t == "string":
        if not isinstance(v, str):
            return errs.append("%s: not a string" % at)
        if len(v) < s.get("minLength", 0):
            errs.append("%s: too short" % at)
    elif t == "integer":
        if not isinstance(v, int) or isinstance(v, bool):
            return errs.append("%s: not an integer" % at)
        if v < s.get("minimum", v) or v > s.get("maximum", v):
            errs.append("%s: %d out of range" % (at, v))
    elif t == "array":
        if not isinstance(v, list):
            return errs.append("%s: not an array" % at)
        if len(v) < s.get("minItems", 0):
            errs.append("%s: too few items" % at)
        for i, x in enumerate(v):
            validate(x, s.get("items", {}), "%s[%d]" % (at, i), errs)
    elif t is not None:
        errs.append("%s: schema type %s not supported by this check" % (at, t))
    if "not" in s:
        if set(s["not"]) != {"pattern"}:
            errs.append("%s: schema not %s not supported by this check" % (at, s["not"]))
        elif isinstance(v, str) and re.search(s["not"]["pattern"], v):
            errs.append("%s: matches forbidden pattern" % at)

errs = []
try:
    site = tomllib.load(open(site_path, "rb"))
except (OSError, tomllib.TOMLDecodeError) as e:
    site = None
    errs.append("site.toml: %s" % e)
if site is not None:
    validate(site, json.load(open(schema_path)), "site", errs)
out("site.toml valid against site.schema.json", errs)
errs = [] if site is not None else ["site.toml unreadable"]
if site is not None:
    db = site.get("db") or {}
    want = [("role", site.get("role"), "primary"), ("site", site.get("site"), "pc"),
            ("db.password_file", db.get("password_file"), "/run/secrets/pg_app_password"),
            ("db.mon_password_file", db.get("mon_password_file"), "/run/secrets/pg_mon_password"),
            ("db.sync_mode", db.get("sync_mode"), "vps"), ("db.sync_standbys", db.get("sync_standbys"), ["vps"])]
    errs += ["%s = %r" % (k, got) for k, got, exp in want if got != exp]
    if not re.match(r"^postgres(ql)?://toolaah_app@toolaah-postgres(:5432)?/[a-z_]+$", db.get("url", "")):
        errs.append("db.url = %r" % db.get("url"))
    if not re.match(r"^http://toolaah-ai-adapter(:[0-9]+)?/?$", (site.get("ai_adapter") or {}).get("url", "")):
        errs.append("ai_adapter.url = %r" % (site.get("ai_adapter") or {}).get("url"))
    if not isinstance((site.get("http") or {}).get("port"), int):
        errs.append("http.port missing")
out("site.toml primary pc, sync_mode vps, secrets and urls", errs)

# postgresql.conf: durability and sync settings; topology is left to pg-init.
errs = []
conf = read(conf_path)
settings = {}
if conf is None:
    errs.append("missing %s" % conf_path)
else:
    for i, line in enumerate(conf.splitlines(), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        m = re.match(r"^([a-z_]+)\s*=?\s*(.+?)$", line)
        if not m:
            errs.append("line %d unparsed" % i)
            continue
        if m.group(1) in settings:
            errs.append("%s set twice" % m.group(1))
        settings[m.group(1)] = m.group(2).strip().strip("\x27")
    want = {"synchronous_commit": "on", "deadlock_timeout": "100ms", "wal_sync_method": "fdatasync",
            "max_slot_wal_keep_size": "20GB", "listen_addresses": "127.0.0.1,172.31.101.10"}
    errs += ["%s = %r" % (k, settings.get(k)) for k, v in want.items() if settings.get(k) != v]
    for k in ("synchronous_standby_names", "default_transaction_read_only"):
        if k in settings:
            errs.append("%s must not be set here" % k)
    for k in ("fsync", "full_page_writes"):
        if k in settings and settings[k].lower() not in ("on", "true", "yes", "1"):
            errs.append("%s = %s" % (k, settings[k]))
out("postgresql.conf durability settings", errs)

# pg_hba.conf: scram-sha-256 or local peer only, toolaah roles, host lines from 172.31.101.0/24 or 127.0.0.1/32.
errs = []
hba = read(hba_path)
ROLES = {"toolaah_app", "toolaah_mon", "toolaah_ro", "toolaah_ops", "postgres"}
NETS = [ipaddress.ip_network(n) for n in ("172.31.101.0/24", "127.0.0.1/32")]
if hba is None:
    errs.append("missing %s" % hba_path)
else:
    lines = [l.split("#", 1)[0].split() for l in hba.splitlines()]
    lines = [l for l in lines if l]
    if not lines:
        errs.append("no entries")
    for f in lines:
        kind, db, users = f[0], f[1], set(f[2].split(","))
        if kind == "local":
            if len(f) < 4 or f[3] not in ("peer", "scram-sha-256"):
                errs.append("local method %s" % f[3:])
        elif kind in ("host", "hostssl"):
            if len(f) < 5 or f[4] != "scram-sha-256":
                errs.append("host method %s" % f[4:])
            try:
                net = ipaddress.ip_network(f[3], strict=True)
                if net not in NETS:
                    errs.append("range %s" % f[3])
            except (ValueError, IndexError):
                errs.append("address %s" % f[3:4])
        else:
            errs.append("entry type %s" % kind)
            continue
        if db == "replication":
            if users != {"replicator"}:
                errs.append("replication users %s" % sorted(users))
        elif users - ROLES or "all" in users:
            errs.append("database users %s" % sorted(users))
        elif "replicator" in users:
            errs.append("replicator on a database entry")
        if re.search(r"\b(trust|password|md5|ident|reject)\b", " ".join(f[3:])):
            errs.append("method in %s" % f)
out("pg_hba.conf scram-sha-256, toolaah roles, 172.31.101.0/24 and 127.0.0.1/32 only", errs)
' "$SITE" "$SCHEMA" "$PG_CONF" "$PG_HBA"

no_topology() {
  local f hits
  for f in "$COMPOSE" "$PG_CONF" "$PG_HBA"; do
    [[ -f $f ]] || { echo "missing $f" >&2; return 1; }
  done
  hits=$(grep -nE 'synchronous_standby_names|vps|FIRST 1' "$COMPOSE" "$PG_CONF" "$PG_HBA")
  [[ -z $hits ]] || { echo "$hits" >&2; return 1; }
}
check "AT-NFR-8-a no standby name or synchronous_standby_names in compose.yaml or deploy/pg" no_topology

# ---- restart-check decisions against a stub psql (ADR-018) ------------------------------------

STUB_BIN="$TMP_DIR/bin"
mkdir -p "$STUB_BIN"
# The stub's state dir is a file next to it, so no environment is needed. Each conninfo maps
# to a key: down_<key> = connection fails, lsn_<key> = LSN it reports; fence = current value of
# default_transaction_read_only; stuck = clearing the fence has no effect.
cat >"$STUB_BIN/psql" <<'STUB'
#!/usr/bin/env bash
S=$(cat "$(dirname "$0")/state")
printf '%s\n' "$*" >>"$S/calls.log"
conn= sqls=()
while [[ $# -gt 0 ]]; do
  case $1 in
    -d) conn=$2; shift 2 ;;
    -c) sqls+=("$2"); shift 2 ;;
    *) shift ;;
  esac
done
key=$(printf '%s' "$conn" | tr -c 'A-Za-z0-9' '_')
if [[ -f $S/down_$key ]]; then
  echo "psql: error: connection to server failed" >&2
  exit 2
fi
for q in "${sqls[@]}"; do
  case $q in
    *pg_current_wal_flush_lsn*) printf '%s|%s\n' "$(cat "$S/lsn_$key")" "$(cat "$S/fence")" ;;
    *pg_last_wal_receive_lsn*) cat "$S/lsn_$key" 2>/dev/null || echo ;;
    *"default_transaction_read_only = off"*) [[ -f $S/stuck ]] || echo off >"$S/fence" ;;
    *"default_transaction_read_only = on"*) echo on >"$S/fence" ;;
    *pg_reload_conf*) echo t ;;
    *"show default_transaction_read_only"*) cat "$S/fence" ;;
    *) echo "stub psql: unexpected sql: $q" >&2; exit 1 ;;
  esac
done
STUB
chmod +x "$STUB_BIN/psql"

# rc_setup <fence> <conn>=<lsn|down>...: fresh stub state for one case.
rc_setup() {
  local s="$TMP_DIR/state.$RANDOM$RANDOM" kv key
  mkdir -p "$s"
  echo "$s" >"$STUB_BIN/state"
  echo "$1" >"$s/fence"
  shift
  for kv in "$@"; do
    key=$(printf '%s' "${kv%=*}" | tr -c 'A-Za-z0-9' '_')
    if [[ ${kv##*=} == down ]]; then touch "$s/down_$key"; else echo "${kv##*=}" >"$s/lsn_$key"; fi
  done
  : >"$s/calls.log"
  RC_STATE=$s
}
# rc_run <args...>: runs restart-check.sh with the stub first on PATH; sets RC_EXIT and RC_LAST.
rc_run() {
  [[ -f $RESTART ]] || { echo "missing $RESTART" >"$TMP_DIR/rc.err"; RC_EXIT=127; RC_LAST=; return; }
  PATH="$STUB_BIN:$PATH" bash "$RESTART" "$@" >"$TMP_DIR/rc.out" 2>"$TMP_DIR/rc.err"
  RC_EXIT=$?
  RC_LAST=$(tail -n 1 "$TMP_DIR/rc.out")
}
# rc_expect <exit> <last line regex>
rc_expect() {
  [[ $RC_EXIT == "$1" ]] || { echo "exit $RC_EXIT, want $1; last [$RC_LAST]; stderr [$(cat "$TMP_DIR/rc.err")]" >&2; return 1; }
  [[ $RC_LAST =~ $2 ]] || { echo "last line [$RC_LAST], want /$2/" >&2; return 1; }
}
issued() { grep -qF -- "$1" "$RC_STATE/calls.log"; }
fence_is() { [[ $(cat "$RC_STATE/fence") == "$1" ]] || { echo "fence $(cat "$RC_STATE/fence"), want $1" >&2; return 1; }; }

P='host=primary'
V='host=vps'
S2='host=s2'
CLEAR='default_transaction_read_only = off'
ARM='default_transaction_read_only = on'

case_primary_ahead() {
  rc_setup on "$P=0/3000000" "$V=0/2000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME primary=0/3000000 max_standby=vps:0/2000000$' || return 1
  issued "$CLEAR" || { echo "fence clear not issued" >&2; return 1; }
  issued pg_reload_conf || { echo "pg_reload_conf not issued" >&2; return 1; }
  fence_is off
}
case_primary_equal() {
  rc_setup on "$P=0/3000000" "$V=0/3000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME primary=0/3000000 max_standby=vps:0/3000000$' && fence_is off
}
case_primary_behind() {
  rc_setup on "$P=0/2000000" "$V=0/3000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/2000000 max_standby=vps:0/3000000$' || return 1
  ! issued "$CLEAR" || { echo "fence clear issued" >&2; return 1; }
  fence_is on
}
case_primary_behind_fence_off() {
  rc_setup off "$P=0/2000000" "$V=0/3000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 3 '^RESTART-CHECK: PROMOTE vps ' || return 1
  issued "$ARM" || { echo "fence not set" >&2; return 1; }
  fence_is on
}
case_one_unreachable_one_behind() {
  rc_setup on "$P=0/2000000" "$V=down" "$S2=0/1000000"
  rc_run --primary "$P" --standby "vps=$V" --standby "s2=$S2"
  rc_expect 0 '^RESTART-CHECK: RESUME primary=0/2000000 max_standby=s2:0/1000000 unreachable=vps$' && fence_is off
}
case_promote_highest() {
  rc_setup on "$P=0/1000000" "$V=0/3000000" "$S2=0/2000000"
  rc_run --primary "$P" --standby "s2=$S2" --standby "vps=$V"
  rc_expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/1000000 max_standby=vps:0/3000000$'
}
case_no_standby_reachable() {
  rc_setup on "$P=0/2000000" "$V=down"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 4 '^RESTART-CHECK: NO_STANDBY primary=0/2000000 max_standby=none unreachable=vps$' || return 1
  ! issued "$CLEAR" || { echo "fence clear issued" >&2; return 1; }
  fence_is on
}
case_fence_stuck() {
  rc_setup on "$P=0/3000000" "$V=0/2000000"
  touch "$RC_STATE/stuck"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 5 '^RESTART-CHECK: FENCE_STUCK primary=0/3000000 max_standby=vps:0/2000000$'
}
case_already_writable() {
  rc_setup off "$P=0/3000000" "$V=0/2000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME ' || return 1
  ! issued "$CLEAR" || { echo "fence clear issued while already off" >&2; return 1; }
}
case_missing_primary() {
  rc_setup on "$V=0/2000000"
  rc_run --standby "vps=$V"
  rc_expect 2 '' || return 1
  [[ ! -s $RC_STATE/calls.log ]] || { echo "psql called" >&2; return 1; }
}
case_primary_unreachable() {
  rc_setup on "$P=down" "$V=0/2000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 2 ''
}
case_lsn_a0_vs_9f() {
  rc_setup on "$P=0/A0000000" "$V=0/9FFFFFFF"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME primary=0/A0000000 max_standby=vps:0/9FFFFFFF$' || return 1
  rc_setup on "$P=0/9FFFFFFF" "$V=0/A0000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/9FFFFFFF max_standby=vps:0/A0000000$'
}
case_lsn_1_0_vs_0_ffffffff() {
  rc_setup on "$P=1/0" "$V=0/FFFFFFFF"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME primary=1/0 max_standby=vps:0/FFFFFFFF$' || return 1
  rc_setup on "$P=0/FFFFFFFF" "$V=1/0"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 3 '^RESTART-CHECK: PROMOTE vps primary=0/FFFFFFFF max_standby=vps:1/0$'
}
case_lsn_digit_count() {
  # String order says 0/10000000 < 0/F000000; numerically it is greater.
  rc_setup on "$P=0/10000000" "$V=0/F000000"
  rc_run --primary "$P" --standby "vps=$V"
  rc_expect 0 '^RESTART-CHECK: RESUME '
}

for c in primary_ahead primary_equal primary_behind primary_behind_fence_off one_unreachable_one_behind \
  promote_highest no_standby_reachable fence_stuck already_writable missing_primary primary_unreachable \
  lsn_a0_vs_9f lsn_1_0_vs_0_ffffffff lsn_digit_count; do
  check "restart_check_$c" "case_$c"
done

# ---- AT-NFR-8-a (role part): 0001-0020 then 0110 twice on a throwaway PG16 --------------------

if [[ $# -eq 1 ]]; then
  SU_URL=$1
  CHECK_DB=toolaah_u214_check
  base="${SU_URL%%\?*}"
  query="${SU_URL#"$base"}"
  if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
    echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
    exit 2
  fi
  CHECK_URL="${base%/*}/$CHECK_DB$query"
  admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }
  sql() { psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -c "$1" 2>&1 | tr -d '\r'; }
  expect() {
    local got
    got=$(sql "$2") || { echo "$got" >&2; return 1; }
    [[ $got == "$1" ]] || { echo "[$2] = [$got], want [$1]" >&2; return 1; }
  }
  apply() { psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$1" >/dev/null 2>"$TMP_DIR/apply.err" \
    || { echo "$1: $(cat "$TMP_DIR/apply.err")" >&2; return 1; }; }

  # Roles are cluster-wide: start from a cluster without toolaah_mon or the app timeout.
  admin "drop database if exists $CHECK_DB" >/dev/null
  admin "drop role if exists toolaah_mon" >/dev/null
  admin "do \$\$ begin if exists (select from pg_roles where rolname = 'toolaah_app') then
           alter role toolaah_app reset statement_timeout; end if; end \$\$" >/dev/null
  admin "create database $CHECK_DB" >/dev/null

  base_files() {
    local f
    for f in contracts/sql/00[0-1][0-9]_*.sql contracts/sql/0020_*.sql; do apply "$f" || return 1; done
  }
  first_apply() { [[ -f $MIGRATION ]] || { echo "missing $MIGRATION" >&2; return 1; }; apply "$MIGRATION"; }
  role_settings() {
    expect t "select pg_has_role('toolaah_mon', 'pg_monitor', 'member')" || return 1
    expect t "select rolcanlogin from pg_roles where rolname = 'toolaah_mon'" || return 1
    expect t "select rolpassword is null from pg_authid where rolname = 'toolaah_mon'" || return 1
    expect "toolaah_app|{statement_timeout=0}
toolaah_mon|{statement_timeout=0}" "select r.rolname, s.setconfig from pg_db_role_setting s
      join pg_roles r on r.oid = s.setrole where s.setdatabase = 0
      and r.rolname in ('toolaah_app', 'toolaah_mon') order by 1" || return 1
    expect 0 "select count(*) from pg_class c, aclexplode(c.relacl) a
      where a.grantee = 'toolaah_mon'::regrole" || return 1
  }
  check "AT-NFR-8-a role: contracts/sql 0001-0020 apply" base_files
  check "AT-NFR-8-a role: 0110 first apply" first_apply
  check "AT-NFR-8-a role: 0110 second apply exits 0" apply "$MIGRATION"
  check "AT-NFR-8-a role: toolaah_mon login, pg_monitor, no password, no table grants, statement_timeout=0" role_settings

  admin "drop database $CHECK_DB" >/dev/null
else
  echo "SKIP AT-NFR-8-a role: no superuser URL given"
fi

exit "$failed"
