#!/usr/bin/env bash
# Issue #955 proof: evidence/CR-201/run.sh and evidence/CR-195/run.sh scope every compose call
# to their scratch project (-p toolaah-cr201 / -p toolaah-cr195) and refuse an empty project or
# toolaah-test, so the trap's `down -v` can never reach the shared toolaah-test stack.
#
# Never touches a real stack. It makes a throwaway checkout (git worktree add --detach into a
# mktemp -d dir) of HEAD with the two working-tree run.sh files copied in, puts stand-ins first
# on PATH (docker records its argv to a file and exits 0; cargo and curl do no build or network
# work), and runs each script with CR201_LOCKED=1 / CR195_LOCKED=1 (no wait on the shared live
# lock) for these cases, each with a fresh record:
#   (a) docker build exits 1 (before the compose.test.yml rename)
#   (b) docker compose ... up exits 1 (after the rename)
#   (c) no injected failure
#   (d) a copy of the script with PROJECT=toolaah-test
#   (e) a copy of the script with PROJECT= (empty)
# (a)-(c): every recorded compose call carries -p <scratch>, no line names toolaah-test, a
# `down -v` carries -p <scratch>, and compose.test.yml is clean afterwards.
# (d)-(e): non-zero exit, empty record, clean compose.test.yml.
# CR-195 (c) exits 1 inside the bench ("no top party in seed.json": the stand-in has no data),
# after its compose calls and before any HTTP step; only the compose scope is asserted here.
# The committed evidence/CR-195 and evidence/CR-201 logs and the real compose.test.yml are
# never written. The throwaway worktree is removed on exit.
#
# Run: bash evidence/issue-955/run.sh <linux|windows|red> [worktree] 2>&1 | tee evidence/issue-955/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/issue-955/run.sh windows <worktree>
set -uo pipefail

RUN=${1:?linux, windows or red}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

TMP=$(mktemp -d)
CO="$TMP/checkout"
BIN="$TMP/bin"
cleanup() {
  git -C "$ROOT" worktree remove --force "$CO" >/dev/null 2>&1
  git -C "$ROOT" worktree prune
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "run: issue-955 compose scope proof ($RUN)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main), $ROOT"
for s in CR-201 CR-195; do
  same=no
  git diff --quiet origin/main -- "evidence/$s/run.sh" && same=yes
  echo "evidence/$s/run.sh: sha256 $(sha256sum "evidence/$s/run.sh" | cut -c1-16), same as origin/main: $same"
done

echo
echo "\$ git worktree add --detach <tmp>/checkout HEAD"
git worktree add --quiet --detach "$CO" HEAD || exit 3
cp evidence/CR-201/run.sh "$CO/evidence/CR-201/run.sh"
cp evidence/CR-195/run.sh "$CO/evidence/CR-195/run.sh"

mkdir -p "$BIN"
# docker: one argv line per call to $STANDIN_RECORD. STANDIN_FAIL=build fails `docker build`,
# STANDIN_FAIL=up fails `docker compose ... up`. Dummy output only where a script reads it.
cat >"$BIN/docker" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$STANDIN_RECORD"
case "${STANDIN_FAIL:-}" in
  build) [ "$1" = build ] && exit 1 ;;
  up) [ "$1" = compose ] && [[ " $* " == *" up "* ]] && exit 1 ;;
esac
case " $* " in
  " version "*) echo standin ;;
  *" -At "*) echo 1 ;;
  " ps -q "*) echo standin-ctr ;;
  " port "*) echo 0.0.0.0:1 ;;
  " inspect "*) echo "/standin-ctr postgres:standin" ;;
esac
exit 0
EOF
cat >"$BIN/cargo" <<'EOF'
#!/usr/bin/env bash
echo "standin cargo: $*"
exit 0
EOF
# curl: writes an empty -o file and a dummy status, no network.
cat >"$BIN/curl" <<'EOF'
#!/usr/bin/env bash
while (($#)); do
  [ "$1" = -o ] && { : >"$2"; shift; }
  shift
done
printf '000 standin'
exit 0
EOF
chmod +x "$BIN/docker" "$BIN/cargo" "$BIN/curl"

fails=0
check() { # check <ok 0|1> <text>
  if [ "$1" = 0 ]; then echo "  ok: $2"; else echo "  FAIL: $2"; fails_case=1; fi
}

run_case() { # run_case <CR-201|CR-195> <a|b|c|d|e>
  local s=$1 c=$2 project script lock rec out rc fail='' desc want=''
  project=toolaah-$(tr 'A-Z' 'a-z' <<<"${s//-/}")
  lock=${s//-/}_LOCKED
  script="$CO/evidence/$s/run.sh"
  case $c in
    a) desc="docker build exits 1 (before the rename)"; fail=build ;;
    b) desc="compose up exits 1 (after the rename)"; fail=up ;;
    c) desc="no injected failure" ;;
    d) desc="copy with PROJECT=toolaah-test"; want=toolaah-test ;;
    e) desc="copy with PROJECT= (empty)"; want='' ;;
  esac
  if [ "$c" = d ] || [ "$c" = e ]; then
    script="$CO/evidence/$s/run-955-$c.sh"
    sed "s/^PROJECT=$project\$/PROJECT=$want/" "$CO/evidence/$s/run.sh" >"$script"
  fi
  rec="$TMP/record-$s-$c.txt"
  out="$TMP/out-$s-$c.txt"
  : >"$rec"
  echo
  echo "## $s ($c) $desc"
  echo "\$ $lock=1 STANDIN_FAIL=${fail:-} bash evidence/$s/$(basename "$script") <checkout>"
  env "$lock=1" STANDIN_RECORD="$rec" STANDIN_FAIL="$fail" PATH="$BIN:$PATH" \
    bash "$script" "$CO" >"$out" 2>&1
  rc=$?
  echo "exit: $rc"
  grep -m3 -E '^run.sh: |^result: ' "$out" | sed 's/^/  script: /'
  echo "recorded docker calls: $(wc -l <"$rec")"
  sed 's/^/  docker /' "$rec"
  fails_case=0
  if [ "$c" = d ] || [ "$c" = e ]; then
    check "$(grep -qx "PROJECT=$want" "$script"; echo $?)" "the copy sets PROJECT=$want"
    rm -f "$script"
    echo "  stderr/stdout: $(grep -m1 'refused:' "$out" || head -1 "$out")"
    check "$([ "$rc" != 0 ]; echo $?)" "non-zero exit ($rc)"
    check "$([ ! -s "$rec" ]; echo $?)" "record is empty ($(wc -l <"$rec") lines)"
  else
    local bad
    bad=$(grep '^compose ' "$rec" | grep -v -- " -p $project " || true)
    check "$([ -z "$bad" ]; echo $?)" "every compose call carries -p $project$([ -n "$bad" ] && printf ' (without: %s)' "$(wc -l <<<"$bad")")"
    [ -n "$bad" ] && sed 's/^/    no -p: docker /' <<<"$bad"
    check "$(! grep -q toolaah-test "$rec"; echo $?)" "no recorded call names toolaah-test"
    check "$(grep '^compose ' "$rec" | grep -- " -p $project " | grep -q ' down -v$'; echo $?)" "a down -v carries -p $project"
  fi
  local st
  st=$(git -C "$CO" status --porcelain -- compose.test.yml)
  check "$([ -z "$st" ]; echo $?)" "git status --porcelain -- compose.test.yml is empty${st:+ ($st)}"
  git -C "$CO" checkout -q -- compose.test.yml
  if [ "$fails_case" = 0 ]; then echo "PASS $s ($c)"; else echo "FAIL $s ($c)"; fails=$((fails + 1)); fi
}

for s in CR-201 CR-195; do
  for c in a b c d e; do
    run_case "$s" "$c"
  done
done

echo
echo "## the real checkout is untouched"
echo "\$ git status --porcelain -- evidence/CR-201 evidence/CR-195 compose.test.yml (expect only the files under change)"
git status --porcelain -- evidence/CR-201 evidence/CR-195 compose.test.yml
echo
if [ "$fails" = 0 ]; then echo "result: PASS"; else echo "result: FAIL ($fails of 10 cases)"; fi
[ "$fails" = 0 ]
