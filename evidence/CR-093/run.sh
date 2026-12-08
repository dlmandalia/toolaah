#!/usr/bin/env bash
# CR-093 evidence run: the toolaah-api and toolaah-core-bin suites, the named acceptance targets,
# the secret-literal leak count and (linux) the ops/gate stub-curl test.
#
# Run: bash evidence/CR-093/run.sh <linux|windows> [worktree] > evidence/CR-093/<run>.log 2>&1
# No DB is needed. The test secrets are matched by pattern only, so the log never holds them.
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
if [ "$RUN" = windows ]; then
  echo "windows: $(powershell.exe -NoProfile -Command '[Environment]::OSVersion.VersionString' | tr -d '\r')"
  echo "note: no Windows-native cargo on this host; cargo runs in the WSL2 VM of the Windows host. WSL2 counts as the Windows host."
fi
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

step() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  echo "exit: $?"
  echo "$out" | grep -E '^test |^test result|^\s+Running|FAILED|panicked'
}

step cargo test -p toolaah-api --test source_trust
step cargo test -p toolaah-core-bin --test wire_outbound gate_key
step cargo test -p toolaah-api
step cargo test -p toolaah-core-bin

echo
echo "\$ cargo test -p toolaah-api -p toolaah-core-bin -- --nocapture 2>&1 | grep -c -e <gate key literal> -e <bridge token literal>"
k1="gate-key-$(printf '7f3a%s' 91)"
k2="bridge-$(printf 'sec%s' ret)"
cargo test -p toolaah-api -p toolaah-core-bin -- --nocapture 2>&1 | grep -c -e "$k1" -e "$k2"

if [ "$RUN" = linux ]; then
  echo
  echo "\$ bash ops/gate/tests/run.sh"
  bash ops/gate/tests/run.sh
  echo "exit: $?"
  echo
  echo "\$ ls -l ops/gate/*.sh"
  ls -l ops/gate/*.sh | awk '{print $1, $NF}'
fi
