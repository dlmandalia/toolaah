#!/usr/bin/env bash
# CR-223 evidence run: the m21_handoff_bench target (crates/toolaah-outbox/tests/m21_handoff_bench)
# on a throwaway PostgreSQL 16, under CI-like conditions, several times in a row.
#
# Run: CR223_LABEL=after-ci bash evidence/CR-223/run.sh
#      CR223_LABEL=before-serial bash evidence/CR-223/run.sh --test-threads=1
#      CR223_LABEL=pair-t5-contention bash evidence/CR-223/run.sh --exact bench::t5_t6 \
#        lock_order::lock_order_forward_contention
#
# Starts a trust-auth postgres:16 container cr223-pg16-<pid> on 127.0.0.1:$CR223_PG_PORT (default
# 58223) with track_commit_timestamp=on, pinned with --cpuset-cpus to $CR223_CPUS (default 0-3: the
# 4 vCPUs of ubuntu-latest, shared by the server and the tests as on the hosted runner). Then runs
#   cargo test --locked -p toolaah-outbox --features pg-tests --test m21_handoff_bench \
#     -- --include-ignored --nocapture "$@"
# under `taskset -c $CR223_CPUS`, $CR223_RUNS times (default 3). With no arguments that is the CI
# invocation (default test threads). Every output line is prefixed with a wall-clock stamp.
# Writes logs/<label>-<n>.log next to this script and appends one TSV row per CR194-RESULT line to
# results.tsv. Removes only its own container, on every exit path. No other container is named.
set -uo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
PORT=${CR223_PG_PORT:-58223}
CPUS=${CR223_CPUS:-0-3}
RUNS=${CR223_RUNS:-3}
LABEL=${CR223_LABEL:-run}
NAME="cr223-pg16-$$"
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL
mkdir -p "$DIR/logs"

trap 'docker rm -f "$NAME" >/dev/null 2>&1' EXIT

stamp() { while IFS= read -r l; do printf '%s %s\n' "$(date -u +%T.%3N)" "$l"; done; }

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "host cpus: $(nproc --all), pinned to: $CPUS"
echo "rust: $(rustc --version)"
echo "commit: $(git rev-parse --short HEAD) ($(git branch --show-current))"

docker run -d --name "$NAME" --cpuset-cpus "$CPUS" -e POSTGRES_USER=postgres \
  -e POSTGRES_HOST_AUTH_METHOD=trust -p "127.0.0.1:$PORT:5432" postgres:16 \
  -c track_commit_timestamp=on >/dev/null || { echo "docker run failed"; exit 1; }
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$NAME" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$NAME" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
POSTGRES="$(docker exec "$NAME" postgres --version)"
echo "postgres: $POSTGRES"
echo "container: $NAME on 127.0.0.1:$PORT (trust, track_commit_timestamp=on, cpuset $CPUS)"
export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$PORT/postgres"

cargo test --locked -p toolaah-outbox --features pg-tests --test m21_handoff_bench --no-run \
  >/dev/null 2>&1 || { echo "build failed"; exit 1; }
[ -f "$DIR/results.tsv" ] || printf 'label\trun\tname\tp50_ms\tp95_ms\tp99_ms\tmax_ms\tfailures\tcap_ms\tpass\n' >"$DIR/results.tsv"
worst=0
for n in $(seq "$RUNS"); do
  log="$DIR/logs/$LABEL-$n.log"
  cmd="cargo test --locked -p toolaah-outbox --features pg-tests --test m21_handoff_bench -- --include-ignored --nocapture $*"
  {
    echo "label: $LABEL run $n/$RUNS, commit $(git rev-parse --short HEAD), $POSTGRES, cpus $CPUS"
    echo "load: $(cat /proc/loadavg)"
    echo "\$ TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL taskset -c $CPUS $cmd"
  } | stamp >"$log"
  # shellcheck disable=SC2086
  taskset -c "$CPUS" $cmd 2>&1 | stamp >>"$log"
  status=${PIPESTATUS[0]}
  echo "exit: $status" | stamp >>"$log"
  [ "$status" -ne 0 ] && worst=$status
  grep -o 'CR194-RESULT {"name":"[a-z0-9_]*","n":.*}' "$log" | sed 's/^CR194-RESULT //' | while IFS= read -r j; do
    printf '%s\t%s\t%s\n' "$LABEL" "$n" "$(echo "$j" | python3 -c 'import json,sys; r=json.load(sys.stdin); print("\t".join(str(r[k]) for k in ("name","p50_ms","p95_ms","p99_ms","max_ms","failures","cap_ms","pass")))')"
  done >>"$DIR/results.tsv"
  echo "run $n: exit $status ($log)"
  grep -o 'CR194-RESULT {"name":"[a-z0-9_]*","n":[0-9]*,"p50_ms":[0-9.]*,"p95_ms":[0-9.]*,"p99_ms":[0-9.]*,"max_ms":[0-9.]*,"failures":[0-9]*,"cap_ms":[0-9]*,"pass":[a-z]*' "$log" | sed 's/^CR194-RESULT //'
  grep -E '^[0-9:.]+ test (bench|lock_order)::.* \.\.\. |test result' "$log"
done
echo "result: $([ "$worst" -eq 0 ] && echo ok || echo FAILED)"
exit "$worst"
