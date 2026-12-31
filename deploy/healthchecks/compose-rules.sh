#!/usr/bin/env bash
# Checks one Compose file for NFR-11 (one file), NFR-15 (data on the five named volumes only,
# plus the two CR-214 secret volumes and the two read-only Postgres config binds) and NFR-21 (a live healthcheck on every service). Plain
# bash and awk; writes no file.
# Usage: bash compose-rules.sh <compose-file>
# Exit 0 clean; 1 with "<file>:<service>: <reason>" lines on stderr; 2 on usage or unreadable input.
set -euo pipefail

me=${0##*/}
if [ $# -eq 0 ]; then
  echo "$me: usage: $me <compose-file>" >&2
  exit 2
fi
for f in "$@"; do
  if [ ! -f "$f" ] || [ ! -r "$f" ]; then
    echo "$me: cannot read $f" >&2
    exit 2
  fi
done
if [ $# -gt 1 ]; then
  echo "$1:-: more than one compose file (NFR-11)" >&2
  exit 1
fi

out=$(awk -v file="$1" '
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
function splitkv(s,   c, i, rest) {
  K = ""
  V = ""
  c = substr(s, 1, 1)
  if (c == "\"" || c == "\047") {
    i = index(substr(s, 2), c)
    if (i == 0) return 0
    rest = substr(s, i + 2)
    if (rest !~ /^:([ \t]|$)/) return 0
    K = substr(s, 2, i - 1)
    V = trim(substr(rest, 2))
    return 1
  }
  if (c ~ /[\[{|>]/) return 0
  if (!match(s, /:([ \t]|$)/)) return 0
  K = trim(substr(s, 1, RSTART - 1))
  V = trim(substr(s, RSTART + 1))
  return 1
}
function viol(svc, reason) {
  print file ":" svc ": " reason
}
function svc_here() {
  return (n >= 2 && fk[1] == "services") ? fk[2] : "-"
}
# Reports anchors, aliases, merge keys and flow style in the structural places this parser reads.
function unsupported(key, val, structural) {
  if (key == "<<") { viol(svc_here(), "unsupported yaml: merge key"); return 1 }
  if (val ~ /^&/) { viol(svc_here(), "unsupported yaml: anchor"); return 1 }
  if (val ~ /^\*/) { viol(svc_here(), "unsupported yaml: alias"); return 1 }
  if (structural && val ~ /^\{/) { viol(svc_here(), "unsupported yaml: flow mapping"); return 1 }
  if (structural && val ~ /^\[/) { viol(svc_here(), "unsupported yaml: flow sequence"); return 1 }
  return 0
}
function is_path(s) {
  return s ~ /^(\/|~|\.\.?(\/|$))/ || s ~ /^[A-Za-z]:[\\\/]/
}
function is_mnt_c(s) {
  return tolower(s) ~ /^\/mnt\/c(\/|$)/ || s ~ /^[Cc]:[\\\/]/
}
function flow_first(v,   parts) {
  v = trim(v)
  sub(/^\[/, "", v)
  sub(/\]$/, "", v)
  split(v, parts, ",")
  return unq(parts[1])
}
function short_volume(i, v,   pre, cnt, parts) {
  pre = ""
  if (v ~ /^[A-Za-z]:[\\\/]/) {
    pre = substr(v, 1, 2)
    v = substr(v, 3)
  }
  vraw[i] = pre v
  cnt = split(v, parts, ":")
  parts[1] = pre parts[1]
  vkind[i] = "short"
  if (cnt == 1 && pre == "") {
    vtgt[i] = parts[1]
    return
  }
  vsrc[i] = parts[1]
  vtgt[i] = parts[2]
  vro[i] = (cnt >= 3 && ("," parts[3] ",") ~ /,ro,/)
}
function check_volume(i,   svc, src, tgt, ro, type) {
  svc = vsvc[i]
  if (vkind[i] == "long") {
    type = tolower(vf[i, "type"])
    if (type == "tmpfs") return
    src = vf[i, "source"]
    tgt = vf[i, "target"]
    ro = (tolower(vf[i, "read_only"]) == "true")
    if (type != "bind" && src == "") {
      viol(svc, "anonymous volume " tgt " (NFR-15)")
      return
    }
    if (type == "bind" || is_path(src)) {
      check_bind(svc, src, ro)
      return
    }
  } else if (vkind[i] == "short") {
    src = vsrc[i]
    tgt = vtgt[i]
    ro = vro[i]
    if (src == "") {
      viol(svc, "anonymous volume " tgt " (NFR-15)")
      return
    }
    if (is_path(src)) {
      if (!(svc == "toolaah-postgres" && (vraw[i] in pgbind))) check_bind(svc, src, ro)
      return
    }
  } else {
    return
  }
  if (!(src in owner)) viol(svc, "unknown volume " src " (NFR-15)")
  else if ((src in reader) && reader[src] == svc) {
    if (!ro) viol(svc, "volume " src " must be read-only on " svc " (NFR-15)")
  } else if (owner[src] != svc) viol(svc, "volume " src " belongs to " owner[src] " (NFR-15)")
  if (!(src in declared)) viol(svc, "volume " src " not declared (NFR-15)")
}
function check_bind(svc, src, ro) {
  if (is_mnt_c(src)) viol(svc, "/mnt/c path " src " (NFR-15)")
  else if (!(ro && (src ~ /site\.toml$/ || index(src, "deploy/site/")))) viol(svc, "bind mount " src " (NFR-15)")
}
BEGIN {
  owner["pgdata"] = "toolaah-postgres"
  owner["walarchive"] = "toolaah-backup"
  owner["models"] = "toolaah-qwen"
  owner["ai-cli-home"] = "toolaah-ai-adapter"
  owner["waqueue"] = "toolaah-wa-bridge"
  # CR-214: written only by toolaah-secrets-init, mounted read-only by its one consumer.
  owner["core-secrets"] = "toolaah-secrets-init"
  reader["core-secrets"] = "toolaah-core"
  owner["bridge-secrets"] = "toolaah-secrets-init"
  reader["bridge-secrets"] = "toolaah-wa-bridge"
  # CR-214 (ADR-052): the two read-only config binds deploy/compose.yaml gives toolaah-postgres,
  # allowed only as these exact short-syntax entries on that one service.
  pgbind["./pg/postgresql.conf:/etc/toolaah/pg/postgresql.conf:ro"] = 1
  pgbind["./pg/pg_hba.conf:/etc/toolaah/pg/pg_hba.conf:ro"] = 1
  n = 0
  nv = 0
  ns = 0
  skip = -1
}
{
  sub(/\r$/, "")
  line = $0
  # Lines of a block scalar (| or >) are text, not structure.
  if (skip >= 0) {
    if (line ~ /^[ \t]*$/) next
    match(line, /^ */)
    if (RLENGTH > skip) next
    skip = -1
  }
  line = strip_comment(line)
  if (line ~ /^[ \t]*$/ || line ~ /^(---|\.\.\.)([ \t]|$)/) next
  match(line, /^ */)
  ind = RLENGTH
  s = substr(line, ind + 1)
  sub(/[ \t]+$/, "", s)

  if (s ~ /^-([ \t]|$)/) {
    # A list item ends deeper frames and any previous item at the same indent.
    while (n > 0 && (fi[n] > ind || (fi[n] == ind && fk[n] == "-"))) n--
    n++
    fi[n] = ind
    fk[n] = "-"
    rest = substr(s, 2)
    match(rest, /^[ \t]*/)
    s = substr(rest, RLENGTH + 1)
    kind = ind + 1 + RLENGTH
    vol_item = (n == 4 && fk[1] == "services" && fk[3] == "volumes")
    if (vol_item) {
      nv++
      vsvc[nv] = fk[2]
    }
    if (s == "") next
    if (!splitkv(s)) {
      if (unsupported("", s, vol_item)) next
      if (s ~ /^[|>][-+0-9]*$/) {
        skip = ind
        next
      }
      if (vol_item) short_volume(nv, unq(s))
      if (n == 5 && fk[1] == "services" && fk[3] == "healthcheck" && fk[4] == "test" && !(fk[2] in hctest)) {
        hctest[fk[2]] = 1
        if (unq(s) == "NONE") hcoff[fk[2]] = 1
      }
      next
    }
    ind = kind
  } else if (!splitkv(s)) {
    next
  }

  while (n > 0 && fi[n] >= ind) n--
  n++
  fi[n] = ind
  fk[n] = K
  svc = svc_here()
  structural = (n == 1 && (K == "services" || K == "volumes")) || (n == 2 && (fk[1] == "services" || fk[1] == "volumes")) || (n == 3 && fk[1] == "services" && (K == "volumes" || K == "healthcheck" || K == "extends"))
  if (unsupported(K, V, structural)) next
  if (V ~ /^[|>][-+0-9]*$/) skip = ind

  if (n == 1 && K == "include") viol("-", "include/extends another file (NFR-11)")
  else if (n == 2 && fk[1] == "services") svcs[++ns] = K
  else if (n == 2 && fk[1] == "volumes") declared[K] = 1
  else if (n == 3 && fk[1] == "services" && K == "healthcheck") hc[svc] = 1
  else if (n == 4 && fk[1] == "services" && fk[3] == "healthcheck") {
    if (K == "disable" && tolower(unq(V)) == "true") hcoff[svc] = 1
    if (K == "test" && V != "") {
      hctest[svc] = 1
      if (unq(V) == "NONE" || (V ~ /^\[/ && flow_first(V) == "NONE")) hcoff[svc] = 1
    }
  } else if (n == 4 && fk[1] == "services" && fk[3] == "extends" && K == "file") viol(svc, "include/extends another file (NFR-11)")
  else if (n == 5 && fk[1] == "services" && fk[3] == "volumes" && fk[4] == "-") {
    vkind[nv] = "long"
    vf[nv, K] = unq(V)
  }
}
END {
  for (i = 1; i <= nv; i++) check_volume(i)
  for (i = 1; i <= ns; i++) {
    if (!(svcs[i] in hc)) viol(svcs[i], "no healthcheck (NFR-21)")
    else if (svcs[i] in hcoff) viol(svcs[i], "healthcheck disabled (NFR-21)")
  }
}
' "$1")
if [ -n "$out" ]; then
  printf '%s\n' "$out" >&2
  exit 1
fi
