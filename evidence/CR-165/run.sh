#!/usr/bin/env bash
# CR-165 evidence run (D-645): the live U3.22 `notes` suite with the WA qty cut and the group
# answer routed through M38 (`InboundFlow::with_qty_cut`). Holds the shared live-U3.22 lock (fixed
# host ports 18080 to 18083), makes the stack secrets, builds the four test images from this
# checkout, then TEMPORARILY edits compose.test.yml (top-level `name:` to toolaah-cr165, the two
# lines that publish 127.0.0.1:55432 removed) so the shared toolaah-test project and its Postgres
# are untouched; the suite's `docker compose -f compose.test.yml exec` sees the same edit. Brings
# the stack up with --wait, sets Settings `default_issuer` in the scratch DB only and restarts
# toolaah-core (the protected stack seed does not set it), runs the notes e2e, captures the stub sends, the outbox, ask and
# settlement rows and the core, bridge and stub logs (also saved as evidence/CR-165/<service>.log)
# before `down -v`, then `git checkout -- compose.test.yml` on every exit path (trap).
#
# Run: bash evidence/CR-165/run.sh [worktree] 2>&1 | tee evidence/CR-165/run.log
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-165"
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR165_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash evidence/CR-165/run.sh $ROOT"
  CR165_LOCKED=1 exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
DC=(docker compose -f compose.test.yml --profile full)

cleanup() {
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr165 ps -a (expect empty)"
  docker compose -p toolaah-cr165 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.22 notes (CR-165)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0

echo
echo "## secrets (names only)"
echo "\$ bash tests/stack-secrets.sh"
bash tests/stack-secrets.sh

echo
echo "## build the test images from this checkout"
echo "\$ bash deploy/images/test/build.sh"
build_log=$(mktemp)
bash deploy/images/test/build.sh > "$build_log" 2>&1
rc=$?
grep -E '^== build|naming to|ERROR' "$build_log" | cut -c1-200
rm -f "$build_log"
echo "build exit: $rc"
[ "$rc" = 0 ] || exit 1

echo
echo "## temporary compose.test.yml edit (reverted by the trap)"
echo "\$ sed: name: toolaah-test -> toolaah-cr165; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr165/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || failed=1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

# D-631: the settle note needs Settings `default_issuer`, and the stack seed (protected
# tests/site/seed.sql) does not set it. Issuer id 1 is the one issuer the notes suite's
# tests/e2e/notes/seed.sql inserts on this fresh stack. Set it in the scratch DB only, then
# restart toolaah-core so its wire-time Settings snapshot reads it.
echo
echo "## scratch-only default_issuer (D-631), then restart toolaah-core"
sql="insert into setting (key, ver, value, set_by) values ('default_issuer', 1, '\"1\"', 'system') on conflict (key, ver) do nothing"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c \"$sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$sql" 2>&1 | mask
[ "${PIPESTATUS[0]}" = 0 ] || failed=1
# --no-deps: a plain `up` would re-run the one-shot seed and token jobs. The bridge and the AI
# adapter are restarted after core so their long-polls reconnect to the new core.
for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter; do
  echo "\$ ${DC[*]} restart $svc && ${DC[*]} up -d --wait --no-deps $svc"
  "${DC[@]}" restart "$svc" 2>&1 | mask
  "${DC[@]}" up -d --wait --no-deps "$svc" 2>&1 | mask
  up=${PIPESTATUS[0]}
  echo "$svc restart up --wait exit: $up"
  [ "$up" = 0 ] || failed=1
done
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## notes e2e"
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "notes e2e exit: $e2e"
[ "$e2e" = 0 ] || failed=1

# The same stack, SC-17 alone: no earlier AT's LKS Delivery post can still be in flight when
# at_fr_128_a's Ctx::start resets the stub (defects.md row 5).
echo
echo "## notes::sc17 e2e alone"
echo "\$ cargo test -p toolaah-e2e notes::sc17 -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes::sc17 -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
sc17=${PIPESTATUS[0]}
echo "notes::sc17 e2e exit: $sc17"
[ "$sc17" = 0 ] || failed=1

echo
echo "## stub sends"
echo "\$ curl -s http://127.0.0.1:18083/test/sends"
curl -s http://127.0.0.1:18083/test/sends | mask
echo

echo
echo "## outbox rows"
sql="select id, kind, state, ask_id, payload->>'chat_jid' as chat_jid, payload->>'reply_to' as reply_to, payload->'mentions' as mentions, payload->>'text' as text from outbox order by id"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c \"$sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c "$sql" 2>&1 | mask
sql="select id, kind, q_no, chat_jid, state from ask order by id"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c \"$sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c "$sql" 2>&1 | mask
sql="select id, trade_id, ask_id, cut_msg_id, qty, amount_rupee from settlement order by id"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c \"$sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c "$sql" 2>&1 | mask
sql="select key, state, http_status, result from msg_claim order by key"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c \"$sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test -c "$sql" 2>&1 | mask

echo
echo "## container logs"
echo "\$ ${DC[*]} logs --no-color toolaah-core toolaah-wa-bridge toolaah-gowa-stub"
"${DC[@]}" logs --no-color toolaah-core toolaah-wa-bridge toolaah-gowa-stub 2>&1 | cut -c1-400 | mask
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > evidence/CR-165/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
done

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
