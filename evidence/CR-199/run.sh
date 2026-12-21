#!/usr/bin/env bash
# CR-199 evidence run: the M12 due-scan bench (ops/bench/due_scan) with contracts/sql/0227_due_scan_perf.sql,
# then the equivalence and concurrency checks (equiv.sh), each on its own throwaway postgres:16 container.
#
# Run: bash evidence/CR-199/run.sh linux [worktree] 2>&1 | tee evidence/CR-199/linux.log
#
# Writes evidence/CR-199/explain.txt and summary.json. Exits 0 only when the bench passed (0: every p99
# <= 50 ms and every result check passed), equiv.sh passed and no container of the run is left
# (cr193-due-scan-<pid> from the bench, cr199-equiv-<pid> from equiv.sh). Unlike CR-193, a missed budget
# (bench exit 1) is a failure.
set -uo pipefail

RUN=${1:?linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT" || exit 1

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "host: $(nproc) CPUs, load average $(cut -d' ' -f1-3 /proc/loadavg)"
echo "docker: $(docker --version)"
echo "python: $(python3 --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"
echo "migration: contracts/sql/0227_due_scan_perf.sql (applied by the bench with the other migrations, before the seed)"
echo

rc=0
# Background + wait gives each script's PID, so the leftover check names exactly its containers
# (cr193-due-scan-<pid>, cr199-equiv-<pid>) and never another job's.
bash ops/bench/due_scan/run.sh --out evidence/CR-199 &
bpid=$!
wait "$bpid"
brc=$?
echo "bench exit: $brc"
if [ "$brc" -eq 1 ]; then
  echo "p99 budget (50 ms) not met, see summary.json budget_met: a failure for CR-199"
fi
[ "$brc" -eq 0 ] || rc=1

echo
echo "== equivalence and concurrency checks (evidence/CR-199/equiv.sh)"
bash evidence/CR-199/equiv.sh "$ROOT" &
epid=$!
wait "$epid"
erc=$?
echo "equiv exit: $erc"
[ "$erc" -eq 0 ] || rc=1

echo
echo "host after: load average $(cut -d' ' -f1-3 /proc/loadavg)"
echo "\$ docker ps -a --filter name=^cr193-due-scan-$bpid\$ -q; docker ps -a --filter name=^cr199-equiv-$epid\$ -q"
left=$( (docker ps -a --filter "name=^cr193-due-scan-$bpid\$" -q; docker ps -a --filter "name=^cr199-equiv-$epid\$" -q) | sort -u)
echo "${left:-(none)}"
[ -z "$left" ] || rc=1
echo "exit: $rc"
echo "result: $([ "$rc" -eq 0 ] && echo ok || echo FAILED)"
exit "$rc"
