#!/usr/bin/env bash
# U1.100 tests: M33 image Dockerfiles pinned by digest (NFR-20), runtime rule
# (NFR-5), no config or secrets in images (NFR-13, NFR-23).
#
# Usage: bash deploy/images/test.sh
# Static only: no Docker daemon, no network. Reads no environment variables.
# Writes only to its own mktemp -d folders, which it removes on exit.
# Prints one PASS/FAIL line per test; exits non-zero if any test fails.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
PC="$HERE/pin-check.sh"
FX="$HERE/test-fixtures"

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

# The five image names, ignoring blank lines, comments and a trailing \r.
mapfile -t IMAGES < <(sed -e 's/\r$//' -e '/^[[:space:]]*#/d' -e '/^[[:space:]]*$/d' "$FX/expected-images.txt")

# Runs pin-check.sh with the given args from a fresh empty folder.
# Sets PC_CODE, PC_ERR and PC_DIR (the folder, for the zero-writes check).
run_pc() {
  newtmp; PC_DIR=$NEWTMP
  PC_ERR="$( (cd "$PC_DIR" && bash "$PC" "$@") 2>&1 >/dev/null)"
  PC_CODE=$?
}

# Lines from the last FROM to the end of a Dockerfile (the final stage).
final_stage() {
  sed 's/\r$//' "$1" | awk 'tolower($1) == "from" { buf = "" } { buf = buf $0 "\n" } END { printf "%s", buf }'
}

# Offending lines for AT-NFR-5-a in a final stage: Node or another managed runtime.
runtime_offences() {
  final_stage "$1" | grep -inE 'node|npm|python|java|dotnet'
}

# Offending lines for images_no_env_no_secrets.
env_secret_offences() {
  sed 's/\r$//' "$1" | grep -inE \
    -e '^[[:space:]]*(env|arg)([[:space:]]|$)' \
    -e 'latest' \
    -e '^[[:space:]]*(copy|add)[[:space:]].*(secrets/|site\.toml|deploy/site|credential|auth\.json|\.pem|\.key([[:space:]]|$)|id_rsa|id_ed25519|\.env([[:space:]]|$))'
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

# Succeeds and prints both lists when the image folders under <root> differ
# from the expected list; fails when they match.
image_set_diff() {
  local root=$1 d want actual
  want="$(printf '%s\n' "${IMAGES[@]}" | sort)"
  actual="$(for d in "$root"/*/Dockerfile; do [[ -f $d ]] && basename "$(dirname "$d")"; done | sort)"
  [[ $want != "$actual" ]] && echo "want [$(echo $want)] got [$(echo $actual)]"
}

STATUS_BEFORE="$(git -C "$ROOT" status --porcelain --untracked-files=all 2>&1)"

# AT-NFR-20-a: unpinned references are rejected with file and line; pinned ones pass.
t_nfr20() {
  local errs=() f line
  for f in unpinned-from-tag.Dockerfile:2 unpinned-from-latest.Dockerfile:2 unpinned-from-bare.Dockerfile:2 \
    unpinned-from-var-braces.Dockerfile:2 unpinned-from-var.Dockerfile:2 unpinned-digest-short.Dockerfile:2 \
    unpinned-digest-upper.Dockerfile:2 unpinned-copy-from-tag.Dockerfile:3 unpinned-compose-tag.yaml:4; do
    line=${f##*:}; f="$FX/${f%:*}"
    run_pc "$f"
    [[ $PC_CODE -eq 1 ]] || errs+=("${f##*/} exit $PC_CODE, want 1;")
    [[ $PC_ERR == *"$f:$line: "?* ]] || errs+=("${f##*/} no '$f:$line: <reason>' line;")
  done
  local crlf
  newtmp; crlf="$NEWTMP/pinned-crlf.Dockerfile"
  sed 's/$/\r/' "$FX/pinned.Dockerfile" >"$crlf"
  for f in "$FX/pinned.Dockerfile" "$FX/pinned-compose.yaml" "$crlf"; do
    run_pc "$f"
    [[ $PC_CODE -eq 0 && -z $PC_ERR ]] || errs+=("${f##*/} exit $PC_CODE, want 0 ($PC_ERR);")
  done
  local real=()
  for f in "${IMAGES[@]}"; do real+=("$HERE/$f/Dockerfile"); done
  run_pc "${real[@]}"
  [[ $PC_CODE -eq 0 && -z $PC_ERR ]] || errs+=("real Dockerfiles exit $PC_CODE, want 0 ($PC_ERR);")
  report AT-NFR-20-a "${errs[@]}"
}

# AT-NFR-5-a: no Node or other runtime in the core final stage; Node only in
# wa-bridge and ai-adapter; a core fixture with Node is caught.
t_nfr5() {
  local errs=() core="$HERE/toolaah-core/Dockerfile" f img with_node=()
  if [[ -f $core ]] && runtime_offences "$core" >/dev/null; then
    errs+=("toolaah-core final stage: $(runtime_offences "$core" | head -1);")
  fi
  for img in "${IMAGES[@]}"; do
    f="$HERE/$img/Dockerfile"
    [[ -f $f ]] || { errs+=("missing $img/Dockerfile;"); continue; }
    grep -qiE 'node|npm' "$f" && with_node+=("$img")
  done
  for img in "${with_node[@]}"; do
    [[ $img == toolaah-wa-bridge || $img == toolaah-ai-adapter ]] || errs+=("Node in $img;")
  done
  runtime_offences "$FX/core-with-node.Dockerfile" >/dev/null || errs+=("core-with-node fixture not detected;")
  report AT-NFR-5-a "${errs[@]}"
}

# images_implements_port_against_mock: the image folders equal expected-images.txt;
# a missing or an extra folder is detected.
t_port() {
  local errs=() d img out
  out="$(image_set_diff "$HERE")" && errs+=("image set differs: $out;")
  newtmp; d=$NEWTMP
  for img in "${IMAGES[@]:1}"; do mkdir "$d/$img" && : >"$d/$img/Dockerfile"; done
  image_set_diff "$d" >/dev/null || errs+=("missing folder not detected;")
  newtmp; d=$NEWTMP
  for img in "${IMAGES[@]}" toolaah-extra; do mkdir "$d/$img" && : >"$d/$img/Dockerfile"; done
  image_set_diff "$d" >/dev/null || errs+=("extra folder not detected;")
  [[ ${#IMAGES[@]} -eq 5 ]] || errs+=("expected-images.txt has ${#IMAGES[@]} names, want 5;")
  report images_implements_port_against_mock "${errs[@]}"
}

# images_no_env_no_secrets: no ENV/ARG, no latest, no secrets or credentials copied,
# non-root USER in every final stage but postgres; each rule's fixture is caught.
t_env() {
  local errs=() img f u
  for img in "${IMAGES[@]}"; do
    f="$HERE/$img/Dockerfile"
    [[ -f $f ]] || { errs+=("missing $img/Dockerfile;"); continue; }
    env_secret_offences "$f" >/dev/null && errs+=("$img: $(env_secret_offences "$f" | head -1);")
    if [[ $img != toolaah-postgres ]]; then
      u="$(user_offence "$f")"
      [[ -z $u ]] || errs+=("$img: $u;")
    fi
  done
  for f in bad-env bad-arg bad-latest bad-copy-secrets bad-add-credentials bad-copy-site-toml; do
    env_secret_offences "$FX/$f.Dockerfile" >/dev/null || errs+=("$f fixture not detected;")
  done
  for f in bad-user-root bad-user-missing; do
    [[ -n "$(user_offence "$FX/$f.Dockerfile")" ]] || errs+=("$f fixture not detected;")
  done
  report images_no_env_no_secrets "${errs[@]}"
}

# images_errors_typed_zero_writes: documented exit codes with a named reason; each
# call leaves its empty folder empty; the repo's git status is unchanged.
t_errors() {
  local errs=() want reason missing dir
  newtmp; missing="$NEWTMP/does-not-exist"
  newtmp; dir=$NEWTMP
  check() { # <want code> <reason substring> <args...>
    want=$1 reason=$2; shift 2
    run_pc "$@"
    [[ $PC_CODE -eq $want ]] || errs+=("'pin-check.sh $*' exit $PC_CODE, want $want;")
    [[ $PC_ERR == *"$reason"* ]] || errs+=("'pin-check.sh $*' does not name '$reason';")
    [[ -z "$(ls -A "$PC_DIR")" ]] || errs+=("'pin-check.sh $*' wrote into its cwd;")
  }
  check 2 usage
  check 2 "$missing" "$missing"
  check 2 "$dir" "$dir"
  check 1 "$FX/unpinned-from-tag.Dockerfile:2: " "$FX/unpinned-from-tag.Dockerfile"
  [[ -z "$(ls -A "$dir")" ]] || errs+=("directory argument was written to;")
  [[ "$(git -C "$ROOT" status --porcelain --untracked-files=all 2>&1)" == "$STATUS_BEFORE" ]] ||
    errs+=("git status changed during the run;")
  report images_errors_typed_zero_writes "${errs[@]}"
}

t_nfr20
t_nfr5
t_port
t_env
t_errors

exit "$failed"
