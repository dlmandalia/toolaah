#!/usr/bin/env bash
# Self-test for ops/pc-e2e/run.sh (CR-210). Needs no Docker stack: every case
# runs run.sh against a fake repo tree under mktemp -d, so it stops in
# preflight or at the flag check, before anything is created. The docker CLI
# is used only to count toolaah-pce2e containers before and after.
# Usage: bash ops/pc-e2e/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUN=$HERE/run.sh
PROJECT=toolaah-pce2e
STEPS='preflight boot ui import wa_shadow wa_outbound backup_restore restart teardown'
# The files preflight checks (spec Requirement 3), relative to the repo root.
DEPS=(
  ops/pc-deploy/init-site.sh ops/pc-deploy/build-images.sh ops/pc-deploy/start.sh
  ops/pc-deploy/stop.sh ops/pc-deploy/migrate.sh ops/pc-deploy/seed-settings.sh
  ops/pc-backup/backup.sh ops/pc-backup/restore.sh ops/sheet/dry-run.sh ops/sheet/import.sh
  deploy/compose.pc-only.yaml toolaah-gowa-stub/
)
W=$(mktemp -d)
FAILS=0
trap 'rm -rf -- "$W"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for t in docker python3; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done

fail() { echo "  $*" >&2; exit 1; }
case_() {
  local name=$1
  shift
  if ("$@"); then echo "PASS $name"; else echo "FAIL $name"; FAILS=$((FAILS + 1)); fi
}
containers() { docker ps -a --filter "label=com.docker.compose.project=$PROJECT" -q | wc -l; }

# fake_repo DIR MISSING: a tree with every preflight file except MISSING
# (empty scripts and dirs; none is ever run, because preflight fails).
fake_repo() {
  local d=$1 missing=$2 f
  for f in "${DEPS[@]}"; do
    [[ $f != "$missing" ]] || continue
    if [[ $f == */ ]]; then
      mkdir -p "$d/$f"
    else
      mkdir -p "$d/$(dirname "$f")"
      printf '#!/usr/bin/env bash\nexit 99\n' > "$d/$f"
    fi
  done
}

# run_fake TAG MISSING: run.sh on a fake repo missing MISSING; sets RC, OUT, EV.
run_fake() {
  local tag=$1
  rm -rf -- "${W:?}/$tag"
  mkdir -p "$W/$tag/ev"
  fake_repo "$W/$tag/repo" "$2"
  OUT=$W/$tag/out EV=$W/$tag/ev
  set +e
  bash "$RUN" --repo "$W/$tag/repo" --evidence-dir "$EV" > "$OUT" 2>&1
  RC=$?
  set -e
}

# results FILE: "<step>=<result>" for every step of a summary.json, in order.
results() {
  python3 -I -c 'import json,sys; print(" ".join("%s=%s" % (k, v["result"]) for k, v in json.load(open(sys.argv[1]))["steps"].items()))' "$1"
}

missing_dependency_preflight() {
  local f s before after want=preflight=fail
  for s in ${STEPS#preflight }; do want+=" $s=not_run"; done
  before=$(containers)
  for f in "${DEPS[@]}"; do
    run_fake missing "$f"
    after=$(containers)
    [[ $RC == 3 ]] || fail "$f missing: exit $RC, want 3"
    grep -qF -- "missing: $f" "$OUT" || fail "$f missing: output does not name it: $(tail -n 3 "$OUT")"
    [[ $after == "$before" && $after == 0 ]] || fail "$f missing: $after $PROJECT containers (before: $before)"
    [[ -f $EV/summary.json ]] || fail "$f missing: no summary.json"
    [[ $(results "$EV/summary.json") == "$want" ]] || fail "$f missing: steps $(results "$EV/summary.json")"
    python3 -I -c 'import json,sys; s=json.load(open(sys.argv[1])); sys.exit(sys.argv[2] not in s["steps"]["preflight"]["reason"])' \
      "$EV/summary.json" "$f" || fail "$f missing: preflight reason does not name it"
  done
}

overrides_refused() {
  local args rc
  for args in '--project toolaah' '--project toolaah-test' '--port 5432' '--port 8080' '--port 55432' '--compose-file x'; do
    rm -rf -- "${W:?}/ov"
    mkdir -p "$W/ov"
    set +e
    # shellcheck disable=SC2086 # the flag and its value are two words on purpose
    bash "$RUN" $args --evidence-dir "$W/ov" > "$W/ov.out" 2>&1
    rc=$?
    set -e
    [[ $rc == 2 ]] || fail "'$args': exit $rc, want 2"
    grep -q '^usage:' "$W/ov.out" || fail "'$args': no usage line"
    [[ -z $(ls -A "$W/ov") ]] || fail "'$args': wrote $(ls -A "$W/ov")"
    [[ $(containers) == 0 ]] || fail "'$args': $PROJECT containers exist"
  done
}

summary_shape() {
  run_fake shape ops/pc-backup/restore.sh
  python3 -I - "$EV/summary.json" "$STEPS" << 'EOF' || fail "summary.json shape"
import json, sys
s = json.load(open(sys.argv[1]))
want = sys.argv[2].split()
assert list(s["steps"]) == want, list(s["steps"])
assert s["unit"] == "CR-210" and s["project"] == "toolaah-pce2e", (s["unit"], s["project"])
for k in ("sha", "clean"):
    assert k in s["commit"], k
for k in ("date", "os", "core_exit", "import", "wa", "backup_restore", "restart", "teardown", "secret_grep"):
    assert k in s, k
for k, v in s["steps"].items():
    assert v["result"] in ("pass", "fail", "not_run"), (k, v)
    assert (v["result"] == "fail") == bool(v.get("reason")), (k, v)
EOF
}

deny_list_only_in_guard() {
  local hits
  hits=$(grep -nE 'compose\.test\.yml|test-clock|55432|toolaah-rsc-pg|rakazo|bullion|wa-vm' "$RUN" |
    grep -vE '^[0-9]+:[[:space:]]*#' | grep -v 'deny-list guard' || true)
  [[ -z $hits ]] || fail "deny-list names outside the guard: $hits"
  [[ $(grep -c -- '--confirm''-prod' "$RUN" || true) == 0 ]] || fail "run.sh names the confirm-prod flag"
}

case_ missing_dependency_preflight missing_dependency_preflight
case_ overrides_refused overrides_refused
case_ summary_shape summary_shape
case_ deny_list_only_in_guard deny_list_only_in_guard

if [[ $FAILS == 0 ]]; then
  echo "test: all cases passed"
  exit 0
fi
echo "test: $FAILS case(s) failed" >&2
exit 1
