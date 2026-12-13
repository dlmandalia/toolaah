#!/usr/bin/env bash
# CR-124 tests: test-stack Dockerfiles pinned by digest (NFR-20), no Node in the
# core test image (NFR-5), no config or secrets in images (NFR-13, NFR-23), and
# tests/stack-secrets.sh (mode 0600, idempotent, never prints a value).
#
# Usage: bash deploy/images/test/test.sh
# Static only: no Docker daemon, no network. Reads no environment variables.
# Writes only to its own mktemp -d folders, which it removes on exit.
# Prints one PASS/FAIL line per test; exits non-zero if any test fails.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
PC="$ROOT/deploy/images/pin-check.sh"
DIGESTS="$ROOT/evidence/U1.100/digests.md"
SECRETS_SH="$ROOT/tests/stack-secrets.sh"

TMPS=()
cleanup() { [[ ${#TMPS[@]} -gt 0 ]] && rm -rf "${TMPS[@]}"; }
trap cleanup EXIT
newtmp() { NEWTMP="$(mktemp -d)"; TMPS+=("$NEWTMP"); } # sets NEWTMP

failed=0
report() { # <name> <reasons...>
  local name=$1; shift
  if [[ $# -eq 0 ]]; then
    echo "PASS $name"
  else
    echo "FAIL $name: $*"
    failed=1
  fi
}

IMAGES=(toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub)
SECRETS=(pg_app_password pg_mon_password pg_repl_password pg_super_password)

# Lines from the last FROM to the end of a Dockerfile (the final stage).
final_stage() {
  sed 's/\r$//' "$1" | awk 'tolower($1) == "from" { buf = "" } { buf = buf $0 "\n" } END { printf "%s", buf }'
}

# Offending lines in a final stage: Node or another managed runtime (as deploy/images/test.sh).
runtime_offences() {
  final_stage "$1" | grep -inE 'node|npm|python|java|dotnet'
}

# Offending lines: ENV/ARG, latest, or a COPY/ADD of secrets, site.toml or credentials.
env_secret_offences() {
  sed 's/\r$//' "$1" | grep -inE \
    -e '^[[:space:]]*(env|arg)([[:space:]]|$)' \
    -e 'latest' \
    -e '^[[:space:]]*(copy|add)[[:space:]].*(secrets/|\.secrets|site\.toml|deploy/site|tests/site|credential|auth\.json|\.pem|\.key([[:space:]]|$)|id_rsa|id_ed25519|\.env([[:space:]]|$))'
}

# Prints a reason when the final stage has no USER or runs as root.
user_offence() {
  local user
  user="$(final_stage "$1" | awk 'tolower($1) == "user" { u = $2 } END { print u }')"
  case "${user%%:*}" in
    "") echo "no USER in final stage" ;;
    root | 0) echo "final stage USER is $user" ;;
  esac
}

# (a) pin-check.sh exits 0 on the four test Dockerfiles, the glob matches exactly
# those four, and every sha256 in them is recorded in evidence/U1.100/digests.md.
t_pins() {
  local errs=() files=() want got f d out code
  for f in "$HERE"/*.Dockerfile; do [[ -f $f ]] && files+=("$f"); done
  want="$(printf '%s.Dockerfile\n' "${IMAGES[@]}" | sort)"
  got="$(for f in "${files[@]}"; do basename "$f"; done | sort)"
  [[ $want == "$got" ]] || errs+=("Dockerfiles want [$(echo $want)] got [$(echo $got)];")
  if [[ ${#files[@]} -gt 0 ]]; then
    newtmp
    out="$( (cd "$NEWTMP" && bash "$PC" "${files[@]}") 2>&1 >/dev/null)"
    code=$?
    [[ $code -eq 0 && -z $out ]] || errs+=("pin-check exit $code, want 0 ($out);")
  fi
  for f in "${files[@]}"; do
    while read -r d; do
      grep -qF "$d" "$DIGESTS" || errs+=("${f##*/}: $d not in digests.md;")
    done < <(grep -oE 'sha256:[0-9a-f]{64}' "$f")
    grep -qE '@sha256:' "$f" || errs+=("${f##*/}: no pinned base;")
  done
  report CR-124-a_pin_check "${errs[@]}"
}

# (b) no ARG/ENV, no secret or site.toml copied, a non-root USER; fixtures are caught.
t_env() {
  local errs=() img f u bad
  for img in "${IMAGES[@]}"; do
    f="$HERE/$img.Dockerfile"
    [[ -f $f ]] || { errs+=("missing $img.Dockerfile;"); continue; }
    env_secret_offences "$f" >/dev/null && errs+=("$img: $(env_secret_offences "$f" | head -1);")
    u="$(user_offence "$f")"
    [[ -z $u ]] || errs+=("$img: $u;")
  done
  newtmp
  for bad in 'ENV A=1' 'ARG A' 'COPY tests/.secrets/pg_app_password /x' 'COPY tests/site/stack.toml /etc/toolaah/site.toml'; do
    printf 'FROM scratch\n%s\nUSER 65532\n' "$bad" >"$NEWTMP/bad.Dockerfile"
    env_secret_offences "$NEWTMP/bad.Dockerfile" >/dev/null || errs+=("'$bad' fixture not detected;")
  done
  for bad in 'USER root' 'USER 0:0' ''; do
    printf 'FROM scratch\n%s\n' "$bad" >"$NEWTMP/user.Dockerfile"
    [[ -n "$(user_offence "$NEWTMP/user.Dockerfile")" ]] || errs+=("'${bad:-no USER}' fixture not detected;")
  done
  report CR-124-b_no_env_no_secrets_nonroot "${errs[@]}"
}

# (c) the core test image's final stage has no Node or other runtime; a fixture is caught.
t_nfr5() {
  local errs=() core="$HERE/toolaah-core.Dockerfile"
  if [[ ! -f $core ]]; then
    errs+=("missing toolaah-core.Dockerfile;")
  elif runtime_offences "$core" >/dev/null; then
    errs+=("core final stage: $(runtime_offences "$core" | head -1);")
  fi
  newtmp
  printf 'FROM a AS build\nFROM b\nRUN apt-get install -y nodejs\nUSER 65532\n' >"$NEWTMP/core.Dockerfile"
  runtime_offences "$NEWTMP/core.Dockerfile" >/dev/null || errs+=("core-with-node fixture not detected;")
  report CR-124-c_core_no_node "${errs[@]}"
}

# (d) tests/stack-secrets.sh in a temp root: four 0600 hex files, a second run keeps
# them byte-identical, and no run prints any value.
t_secrets() {
  local errs=() root out1 out2 sum1 sum2 n f v
  [[ -f $SECRETS_SH ]] || { report CR-124-d_stack_secrets "missing tests/stack-secrets.sh;"; return; }
  newtmp; root=$NEWTMP
  mkdir "$root/tests"
  cp "$SECRETS_SH" "$root/tests/stack-secrets.sh"
  out1="$(bash "$root/tests/stack-secrets.sh" 2>&1)" || errs+=("first run failed;")
  [[ "$(stat -c %a "$root/tests/.secrets" 2>/dev/null)" == 700 ]] || errs+=("tests/.secrets not mode 700;")
  for n in "${SECRETS[@]}"; do
    f="$root/tests/.secrets/$n"
    [[ -f $f ]] || { errs+=("$n not created;"); continue; }
    [[ "$(stat -c %a "$f")" == 600 ]] || errs+=("$n mode $(stat -c %a "$f"), want 600;")
    v="$(cat "$f")"
    [[ $v =~ ^[0-9a-f]{32,}$ ]] || errs+=("$n is not 32+ lowercase hex;")
  done
  sum1="$(cd "$root/tests/.secrets" && sha256sum * 2>/dev/null)"
  out2="$(bash "$root/tests/stack-secrets.sh" 2>&1)" || errs+=("second run failed;")
  sum2="$(cd "$root/tests/.secrets" && sha256sum * 2>/dev/null)"
  [[ -n $sum1 && $sum1 == "$sum2" ]] || errs+=("second run changed the files;")
  for n in "${SECRETS[@]}"; do
    f="$root/tests/.secrets/$n"
    [[ -s $f ]] || continue
    v="$(cat "$f")"
    [[ $out1 != *"$v"* && $out2 != *"$v"* ]] || errs+=("$n value printed;")
  done
  report CR-124-d_stack_secrets "${errs[@]}"
}

t_pins
t_env
t_nfr5
t_secrets

exit "$failed"
