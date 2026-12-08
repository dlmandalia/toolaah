#!/usr/bin/env bash
# CR-096 evidence run: factory/bin/hidden-gate fails closed against a synthetic holdout.
#
# Run: bash evidence/CR-096/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-096/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-096/run.sh windows <worktree>
#
# 1. python3 evidence/CR-096/test_hidden_gate.py -v (synthetic fixtures built in temp dirs).
# 2. Two manual helper runs with HOME pointed at a temp dir holding a synthetic hidden-gate.conf
#    (local_dir only) and a synthetic local holdout dir:
#    (a) green: two manifests whose runners are `true` -> must exit 0
#    (b) red: one runner is `false` -> must exit 1
# No real key, no real holdout. Temp paths are logged as <tmp>.
# Exit 0 only when the unit tests pass, (a) exits 0 and (b) exits 1.
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT" || exit 1
FAKE=$(mktemp -d)
trap 'rm -rf "$FAKE"' EXIT
redact() { sed -e "s#$FAKE#<tmp>#g"; }

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "python: $(python3 --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"
rc=0

echo
echo "== unit tests: python3 evidence/CR-096/test_hidden_gate.py -v"
python3 evidence/CR-096/test_hidden_gate.py -v 2>&1 | redact
[ "${PIPESTATUS[0]}" -eq 0 ] || rc=1

mkdir -p "$FAKE/home/.config/toolaah" "$FAKE/holdout/manifest" "$FAKE/wt" "$FAKE/tmp"
printf 'local_dir=%s\n' "$FAKE/holdout" >"$FAKE/home/.config/toolaah/hidden-gate.conf"
manifest() {
  printf '{"job": "%s", "issue": 0, "runner": "%s", "tests": {"%s-T1": "FR-1", "%s-T2": "FR-2"}}\n' \
    "$1" "$2" "$1" "$1" >"$FAKE/holdout/manifest/$1.json"
}
gate() {
  echo "\$ HOME=<tmp>/home TMPDIR=<tmp>/tmp factory/bin/hidden-gate <tmp>/wt synthetic-job"
  HOME="$FAKE/home" TMPDIR="$FAKE/tmp" factory/bin/hidden-gate "$FAKE/wt" synthetic-job 2>&1 | redact
  status=${PIPESTATUS[0]}
  echo "exit: $status"
}

echo
echo "== (a) green: synthetic-job and other-job runners are true"
manifest synthetic-job true
manifest other-job true
gate
[ "$status" -eq 0 ] || rc=1

echo
echo "== (b) red: other-job runner is false"
manifest other-job false
gate
[ "$status" -eq 1 ] || rc=1

echo
echo "result: $([ "$rc" -eq 0 ] && echo ok || echo FAILED)"
exit "$rc"
