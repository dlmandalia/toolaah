#!/usr/bin/env bash
# Checks the Postgres and Compose bind rules (CR-101, Agastya S-01): every published port is on
# 127.0.0.1, the compose default network is a pinned private /24 with toolaah-postgres on a fixed
# address in it, listen_addresses names only loopback and that address, and pg_hba.conf is
# scram-only with no trust and no source wider than the pinned subnet or 127.0.0.1/32. CR-111:
# postgresql.conf has no include, include_if_exists or include_dir directive, and no service
# command: sets listen_addresses (or listen-addresses).
# The compose rules run on the effective config, the output of "docker compose config" with every
# profile and any compose.override.yaml/.yml or docker-compose.override.yaml/.yml beside the compose
# file, so ${...} interpolation (environment and .env), override files and YAML anchors/aliases are
# all resolved. They also run on the compose file's text, for line numbers: its violations are the
# ones printed, and the effective config's (as "<file>:effective: <reason>") only when it has none.
# A compose file docker compose cannot render is a violation.
# Needs bash, awk, sed and the docker compose CLI (no daemon); writes no file.
# Usage: bash bind-check.sh <compose-file> <postgresql.conf> <pg_hba.conf>
# Exit 0 clean; 1 with "<file>:<line>: <reason>" lines on stderr; 2 on usage, unreadable input or
# no docker compose.
set -euo pipefail

me=${0##*/}
if [ $# -ne 3 ]; then
  echo "$me: usage: $me <compose-file> <postgresql.conf> <pg_hba.conf>" >&2
  exit 2
fi
for f in "$@"; do
  if [ ! -f "$f" ] || [ ! -r "$f" ]; then
    echo "$me: cannot read $f" >&2
    exit 2
  fi
done

# Shared awk helpers: trim, unquote and IPv4 parsing.
lib='
function trim(s) {
  sub(/^[ \t]+/, "", s)
  sub(/[ \t]+$/, "", s)
  return s
}
function unq(s) {
  s = trim(s)
  if (length(s) >= 2 && (s ~ /^".*"$/ || s ~ /^\047.*\047$/)) s = substr(s, 2, length(s) - 2)
  return s
}
# Splits a dotted quad into O[1..4]; returns 0 when s is not one.
function ipv4(s,   i, cnt) {
  if (s !~ /^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$/) return 0
  cnt = split(s, O, ".")
  for (i = 1; i <= cnt; i++) if (O[i] + 0 > 255) return 0
  return 1
}
# tag, when set, replaces the line number (the effective config has no source lines).
function viol(where, reason) {
  print file ":" (tag != "" ? tag : where) ": " reason
}
'

# Effective config: the compose file plus the override files docker compose would merge beside it.
if ! docker compose version >/dev/null 2>&1; then
  echo "$me: docker compose is required to render the effective config of $1" >&2
  exit 2
fi
dir=$(dirname "$1")
files=(-f "$1")
for o in compose.override.yaml compose.override.yml docker-compose.override.yaml docker-compose.override.yml; do
  if [ -f "$dir/$o" ] && [ "$dir/$o" != "$1" ]; then files+=(-f "$dir/$o"); fi
done

# Compose: ports, the pinned subnet, the toolaah-postgres address and listen_addresses on any
# service command:. The last stdout line is "NET <subnet> <address>", empty fields when the pin
# is missing or bad.
compose_awk='
# Drops a "#" comment that sits outside quotes and starts the line or follows a blank.
function strip_comment(s,   i, c, q) {
  q = ""
  for (i = 1; i <= length(s); i++) {
    c = substr(s, i, 1)
    if (q != "") {
      if (c == q) q = ""
      continue
    }
    if ((c == "\"" || c == "\047") && (i == 1 || substr(s, i - 1, 1) ~ /[ \t\[{,:-]/)) {
      q = c
      continue
    }
    if (c == "#" && (i == 1 || substr(s, i - 1, 1) ~ /[ \t]/)) return substr(s, 1, i - 1)
  }
  return s
}
# Splits "key: value" into K and V; returns 0 when s is not a mapping entry.
function splitkv(s) {
  K = ""
  V = ""
  if (!match(s, /:([ \t]|$)/)) return 0
  K = unq(substr(s, 1, RSTART - 1))
  V = trim(substr(s, RSTART + 1))
  return 1
}
function path(   i, p) {
  p = fk[1]
  for (i = 2; i <= n; i++) p = p "/" fk[i]
  return p
}
function push(i, k) {
  n++
  fi[n] = i
  fk[n] = k
}
# Net count of "[" minus "]" outside quotes.
function brackets(s,   i, c, q, d) {
  q = ""
  d = 0
  for (i = 1; i <= length(s); i++) {
    c = substr(s, i, 1)
    if (q != "") {
      if (q == "\"" && c == "\\") i++
      else if (c == q) q = ""
    } else if (c == "\"" || c == "\047") {
      q = c
    } else if (c == "[") {
      d++
    } else if (c == "]") {
      d--
    }
  }
  return d
}
function cmd_check(t) {
  if (tolower(t) ~ /listen[-_]addresses/) viol(NR, "command overrides listen_addresses in service " cmd_svc)
}
# Starts a command: value (or block-list item) at indent ind: deeper lines, and the rest of a
# flow list that t opens, belong to it.
function cmd_open(t) {
  cmd_svc = fk[2]
  cmd_ind = ind
  cmd_on = 1
  flow = (t ~ /^\[/) ? brackets(t) : 0
  cmd_check(t)
}
function close_long() {
  if (long_line && long_ip != "127.0.0.1") viol(long_line, "long-syntax port without host_ip: 127.0.0.1")
  long_line = 0
  long_ip = ""
}
{
  line = strip_comment($0)
  if (line ~ /^[ \t]*$/ || line ~ /^(---|\.\.\.)([ \t]|$)/) next
  match(line, /^ */)
  ind = RLENGTH
  s = substr(line, ind + 1)
  sub(/[ \t]+$/, "", s)
  if (cmd_on) {
    if (ind > cmd_ind || flow > 0) {
      cmd_check(s)
      if (flow > 0) flow += brackets(s)
      next
    }
    cmd_on = 0
  }
  if (s ~ /^-([ \t]|$)/) {
    while (n > 0 && (fi[n] > ind || (fi[n] == ind && fk[n] == "-"))) n--
    push(ind, "-")
    rest = substr(s, 2)
    match(rest, /^[ \t]*/)
    s = substr(rest, RLENGTH + 1)
    kind = ind + 1 + RLENGTH
    p = path()
    if (p ~ /^services\/[^\/]+\/command\/-$/) {
      cmd_open(s)
      next
    }
    if (p ~ /^services\/[^\/]+\/ports\/-$/) {
      close_long()
      if (!splitkv(s)) {
        if (unq(s) !~ /^127\.0\.0\.1:/) viol(NR, "port " unq(s) " is not published on 127.0.0.1")
        next
      }
      long_line = NR
    }
    if (s == "" || !splitkv(s)) next
    ind = kind
  } else if (!splitkv(s)) {
    next
  }
  while (n > 0 && fi[n] >= ind) n--
  push(ind, K)
  p = path()
  if (p !~ /^services\/[^\/]+\/ports\//) close_long()
  if (p ~ /^services\/[^\/]+\/ports$/ && V != "") viol(NR, "ports must be a block list of 127.0.0.1 entries")
  else if (p ~ /^services\/[^\/]+\/ports\/-\/host_ip$/) long_ip = unq(V)
  else if (p ~ /^services\/[^\/]+\/command$/) cmd_open(V)
  else if (p == "networks/default/ipam/config/-/subnet") {
    if (subnet != "") viol(NR, "more than one pinned subnet")
    subnet = unq(V)
    subnet_line = NR
  } else if (p == "services/toolaah-postgres/networks/default/ipv4_address") {
    addr = unq(V)
    addr_line = NR
  }
}
END {
  close_long()
  net = ""
  pg = ""
  if (subnet == "") {
    viol("-", "no pinned subnet (networks: default: ipam: config: - subnet:)")
  } else if (subnet !~ /\/24$/ || !ipv4(substr(subnet, 1, length(subnet) - 3)) || O[4] != 0) {
    viol(subnet_line, "subnet " subnet " is not a /24 network address")
  } else if (!(O[1] == 10 || (O[1] == 172 && O[2] >= 16 && O[2] <= 31) || (O[1] == 192 && O[2] == 168))) {
    viol(subnet_line, "subnet " subnet " is not in a private range")
  } else {
    net = subnet
    prefix = O[1] "." O[2] "." O[3] "."
  }
  if (addr == "") {
    viol("-", "toolaah-postgres has no ipv4_address on the default network")
  } else if (!ipv4(addr) || (net != "" && index(addr, prefix) != 1) || O[4] == 0 || O[4] == 255) {
    viol(addr_line, "toolaah-postgres ipv4_address " addr " is not a host in the pinned subnet")
  } else if (net != "") {
    pg = addr
  }
  print "NET " net " " pg
}
'
raw_out=$(sed 's/\r$//' "$1" | awk -v file="$1" "$lib$compose_awk")
if effective=$(docker compose "${files[@]}" --profile '*' config 2>/dev/null </dev/null); then
  eff_out=$(printf '%s\n' "$effective" | awk -v file="$1" -v tag=effective "$lib$compose_awk")
else
  # Compose would not run it either; a violation, never a pass on the text alone.
  err=$(docker compose "${files[@]}" --profile '*' config 2>&1 >/dev/null </dev/null | tr '\n' ' ' || true)
  eff_out="$1:-: docker compose config cannot render it: ${err% }"$'\n'"${raw_out##*$'\n'}"
fi
out=${raw_out%"${raw_out##*$'\n'}"}
if [ -z "${out//$'\n'/}" ]; then out=${eff_out%"${eff_out##*$'\n'}"}; fi
# The pinned pair comes from the effective config (the text's when it cannot be rendered).
net_line=${eff_out##*$'\n'}
rest=${net_line#NET }
subnet=${rest%% *}
pgaddr=${rest#* }

# postgresql.conf: no include directive; the last active listen_addresses wins, as in PostgreSQL.
out+=$(sed 's/\r$//' "$2" | awk -v file="$2" -v pg="$pgaddr" "$lib"'
{
  line = $0
  sub(/#.*/, "", line)
  if (tolower(line) ~ /^[ \t]*include(_if_exists|_dir)?([ \t]|=)/) {
    match(tolower(line), /include[a-z_]*/)
    viol(NR, substr(tolower(line), RSTART, RLENGTH) " directive is not allowed")
    next
  }
  if (tolower(line) !~ /^[ \t]*listen_addresses([ \t]*=|[ \t])/) next
  sub(/^[ \t]*[A-Za-z_]+[ \t]*=?[ \t]*/, "", line)
  value = unq(line)
  where = NR
}
END {
  if (where == "") {
    viol("-", "no listen_addresses (want 127.0.0.1 and the toolaah-postgres address)")
    exit
  }
  cnt = split(value, a, ",")
  for (i = 1; i <= cnt; i++) {
    h = trim(a[i])
    if (h == "*" || h == "0.0.0.0" || h == "::" || tolower(h) == "localhost") viol(where, "listen_addresses has " h)
    else if (h != "127.0.0.1" && (pg == "" || h != pg)) viol(where, "listen_addresses has " h ", not 127.0.0.1 or the toolaah-postgres ipv4_address")
  }
}
')
out+=$'\n'

# pg_hba.conf: scram-sha-256 only (peer for the local postgres line), no trust, and host sources
# limited to the pinned subnet and 127.0.0.1/32.
out+=$(sed 's/\r$//' "$3" | awk -v file="$3" -v net="$subnet" "$lib"'
{
  line = $0
  sub(/#.*/, "", line)
  cnt = split(line, f, /[ \t]+/)
  # split keeps an empty first field when the line starts with a blank.
  k = 0
  split("", g)
  for (i = 1; i <= cnt; i++) if (f[i] != "") g[++k] = f[i]
  if (k == 0) next
  for (i = 1; i <= k; i++) if (tolower(g[i]) == "trust") { viol(NR, "trust is not allowed"); next }
  type = g[1]
  if (type == "local") {
    m = g[4]
    if (m == "peer" && g[3] == "postgres") next
    if (m == "peer") viol(NR, "local peer is only for user postgres")
    else if (m != "scram-sha-256") viol(NR, "local method " m " is not scram-sha-256")
    next
  }
  if (type !~ /^(host|hostssl|hostnossl|hostgssenc)$/) {
    viol(NR, "unsupported line type " type)
    next
  }
  a = g[4]
  if (a != "127.0.0.1/32" && (net == "" || a != net)) {
    viol(NR, "address " a " is not the pinned subnet or 127.0.0.1/32")
    next
  }
  if (g[5] != "scram-sha-256") viol(NR, "host method " g[5] " is not scram-sha-256")
}
')

out=$(printf '%s\n' "$out" | sed '/^$/d')
if [ -n "$out" ]; then
  printf '%s\n' "$out" >&2
  exit 1
fi
