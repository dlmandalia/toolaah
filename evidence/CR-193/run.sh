#!/usr/bin/env bash
# CR-193 evidence run: the M12 due-scan bench (ops/bench/due_scan) on a throwaway postgres:16 container.
#
# Run: bash evidence/CR-193/run.sh linux [worktree] 2>&1 | tee evidence/CR-193/linux.log
#
# Writes evidence/CR-193/explain.txt and summary.json. Exits 0 when the baseline is recorded cleanly:
# the bench passed (0) or only missed the 50 ms budget (1, budget_met false in summary.json). Any
# other bench exit (setup error, failed result check) or a leftover container exits non-zero.
set -uo pipefail

RUN=${1:?linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT" || exit 1

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "docker: $(docker --version)"
echo "python: $(python3 --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"
echo

bash ops/bench/due_scan/run.sh --out evidence/CR-193
rc=$?
echo "bench exit: $rc"
if [ "$rc" -eq 1 ]; then
  echo "baseline recorded: p99 budget (50 ms) not met, see summary.json budget_met"
  rc=0
fi

echo
echo "\$ docker ps -a --filter name=cr193-due-scan -q"
left=$(docker ps -a --filter name=cr193-due-scan -q)
echo "${left:-(none)}"
[ -z "$left" ] || rc=1
echo "exit: $rc"
echo "result: $([ "$rc" -eq 0 ] && echo ok || echo FAILED)"
exit "$rc"
