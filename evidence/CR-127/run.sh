#!/usr/bin/env bash
# CR-127 evidence run (D-607): the toolaah-db-seed step applies the contract SQL and the
# seed as the Postgres superuser. Two runs, each on a fresh volume: down -v, up -d --wait,
# then the seed log and exit code, ps -a, every service log, a toolaah_app read of a seeded
# row, and down -v. Touches only Compose project toolaah-test. No secret value is printed:
# passwords are read from the mounted secret files inside the containers.
# Run: bash evidence/CR-127/run.sh [worktree]
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"
OUT=evidence/CR-127
DC=(docker compose -f compose.test.yml --profile full)

echo "date: $(date -u +%FT%TZ)"
echo "host: $(hostname), $(uname -srm)"
echo "docker: $(docker version --format '{{.Server.Version}}'), $(docker compose version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"

echo
echo "\$ bash tests/stack-secrets.sh"
bash tests/stack-secrets.sh
echo "\$ bash deploy/images/test/build.sh > $OUT/build.log"
bash deploy/images/test/build.sh > "$OUT/build.log" 2>&1
echo "exit: $?"

: > "$OUT/ps.txt"
: > "$OUT/down.log"
: > "$OUT/app-read.txt"
for run in 1 2; do
  echo
  echo "== run $run"
  {
    echo "== run $run: before up"
    echo "\$ ${DC[*]} down -v"
    "${DC[@]}" down -v 2>&1
    echo "exit: $?"
  } >> "$OUT/down.log"

  echo "\$ ${DC[*]} up -d --wait > $OUT/up-run$run.log"
  "${DC[@]}" up -d --wait > "$OUT/up-run$run.log" 2>&1
  rc=$?
  echo "exit: $rc" >> "$OUT/up-run$run.log"
  echo "exit: $rc"

  "${DC[@]}" logs --no-color --no-log-prefix toolaah-db-seed > "$OUT/seed-run$run.log" 2>&1
  seed_rc=$(docker inspect -f '{{.State.ExitCode}}' toolaah-test-toolaah-db-seed-1)
  echo "toolaah-db-seed State.ExitCode: $seed_rc" >> "$OUT/seed-run$run.log"
  echo "seed exit: $seed_rc"

  {
    echo "== run $run"
    echo "\$ ${DC[*]} ps -a"
    "${DC[@]}" ps -a 2>&1
    echo "\$ docker inspect -f '{{.Name}} {{.State.Status}} {{.State.ExitCode}}' (every toolaah-test container)"
    docker inspect -f '{{.Name}} {{.State.Status}} {{.State.ExitCode}}' \
      $(docker ps -aq --filter label=com.docker.compose.project=toolaah-test)
    echo
  } >> "$OUT/ps.txt"

  "${DC[@]}" logs --no-color > "$OUT/logs-run$run.txt" 2>&1

  {
    echo "== run $run"
    echo "\$ ${DC[*]} exec -T toolaah-postgres bash -c 'PGPASSWORD from /run/pg-secrets/pg_app_password; psql -h 127.0.0.1 -U toolaah_app -d toolaah_test -At' <<< \"select current_user, value from setting where key='fr60_bullion_jid';\""
    "${DC[@]}" exec -T toolaah-postgres bash -c \
      'PGPASSWORD=$(tr -d "\n\r" < /run/pg-secrets/pg_app_password); export PGPASSWORD; psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -U toolaah_app -d toolaah_test -At' \
      <<< "select current_user, value from setting where key='fr60_bullion_jid';" 2>&1
    echo "exit: $?"
    echo
  } >> "$OUT/app-read.txt"

  {
    echo "== run $run: after"
    echo "\$ ${DC[*]} down -v"
    "${DC[@]}" down -v 2>&1
    echo "exit: $?"
    echo
  } >> "$OUT/down.log"
done

{
  echo "date: $(date -u +%FT%TZ)"
  echo "\$ docker compose -p toolaah-test ps -a"
  docker compose -p toolaah-test ps -a 2>&1
  echo "\$ docker volume ls --filter label=com.docker.compose.project=toolaah-test"
  docker volume ls --filter label=com.docker.compose.project=toolaah-test 2>&1
  echo "\$ docker volume ls --format '{{.Name}}' | grep toolaah-test   (expect nothing)"
  docker volume ls --format '{{.Name}}' | grep toolaah-test || echo "(no match)"
  echo "\$ docker ps --format '{{.Names}}'   (other projects on the daemon, left alone)"
  docker ps --format '{{.Names}}' | sort
} > "$OUT/after-down.txt"

echo
echo "\$ secret leak check over $OUT (expect no LEAK)"
for f in tests/.secrets/pg_*_password; do
  grep -rlF "$(tr -d '\n\r' < "$f")" "$OUT" && echo "LEAK: $f"
done
echo "done"
