#!/usr/bin/env bash
# CR-193 M12 due-scan bench (G7 M-3): EXPLAIN (ANALYZE, BUFFERS) and latency of DUE_SELL_TRADES,
# CANDIDATES and NOT_DUE_UNTIL on a seeded 5-year dataset in a throwaway postgres:16 container.
#   bash ops/bench/due_scan/run.sh [--out DIR]
# Default --out is evidence/CR-193. Writes explain.txt and summary.json there; stdout is the log.
# Exit 0: final_pass. 1: a final p99 over budget, every result check passed (a clean baseline).
# 2: setup or input error. 3: a result check failed or a query has fewer than 200 timings.
# Never touches: the shared test PG or any long-lived container (it names, starts and connects to
# none), and never reads the test PG URL variables. It publishes no host port; all SQL goes through
# docker exec psql.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out="$root/evidence/CR-193"
while (($#)); do
  case $1 in
    --out)
      out=${2:?--out needs a value}
      shift 2
      ;;
    *)
      echo "usage: run.sh [--out DIR]" >&2
      exit 2
      ;;
  esac
done
mkdir --parents "$out"
out=$(cd "$out" && pwd)
idx="$root/contracts/sql/0227_trade_promised_date_due_ix.sql"
py="$here/due_scan.py"
name="cr193-due-scan-$$"
work=$(mktemp -d)

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# Fail before starting anything if a constant is missing or does not parse.
python3 "$py" sql >"$work/sql.json"

rm -f "$out/explain.txt" "$out/summary.json"
echo "== container $name (postgres:16, trust auth, no published port)"
docker run -d --name "$name" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16 >/dev/null
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$name" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$name" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
echo "server: $(docker exec "$name" postgres --version)"

su_psql() {
  docker exec -i "$name" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d postgres "$@"
}

echo
echo "== migrations (superuser, byte-wise name order, 0227 held back for the after phase)"
count=0
while IFS= read -r f; do
  [[ $f == "$idx" ]] && continue
  su_psql <"$f" >/dev/null 2>"$work/apply.err" || {
    cat "$work/apply.err" >&2
    echo "apply failed: ${f#"$root"/}" >&2
    exit 2
  }
  count=$((count + 1))
done < <(LC_ALL=C ls -1 "$root"/contracts/sql/*.sql)
echo "applied $count files, last $(LC_ALL=C ls -1 "$root"/contracts/sql/*.sql | grep -v 0227_ | tail -1 | xargs basename)"

echo
echo "== seed (ops/bench/due_scan/seed.sql, setseed(0.193), bench today 2026-12-21)"
start=$(date +%s)
su_psql <"$here/seed.sql" >/dev/null
echo "seeded and analyzed in $(($(date +%s) - start)) s"
python3 "$py" dataset "$name" >"$work/dataset.json"
echo "dataset: $(cat "$work/dataset.json")"

echo
echo "== before phase (no 0227), as toolaah_app: one psql session and PREPARE per query, 10 warm-up, EXPLAIN (ANALYZE, BUFFERS), 200 timed EXECUTEs"
python3 "$py" measure "$name" before "$out" "$work/dataset.json"
phases=(before)
has_idx=0
if [[ -f $idx ]]; then
  has_idx=1
  echo
  echo "== apply contracts/sql/0227_trade_promised_date_due_ix.sql, ANALYZE trade"
  su_psql <"$idx" >/dev/null
  su_psql -c 'ANALYZE trade' >/dev/null
  docker exec "$name" psql -X -U postgres -d postgres -c '\d trade' | grep -E '^ +"trade_promised' || true
  echo
  echo "== after phase (0227 applied), as toolaah_app"
  python3 "$py" measure "$name" after "$out" "$work/dataset.json"
  phases+=(after)
fi

echo
echo "== summary ($out/summary.json)"
rc=0
python3 "$py" summary "$out" "$work/dataset.json" "$has_idx" "${phases[@]}" || rc=$?
rm -f "$out"/phase-*.json
exit "$rc"
