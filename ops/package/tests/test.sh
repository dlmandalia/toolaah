#!/usr/bin/env bash
# U4.01a tests for packaging/scripts (install.sh and its .ps1 wrappers) and the install docs.
# Usage: bash ops/package/tests/test.sh   (from the repo root or any directory)
# Needs bash, python3 (3.11+, jsonschema), Docker Engine with the compose plugin and the local
# postgres:16 image; powershell.exe (WSL interop) is used when reachable. Reads no env vars for
# its own config. Every Docker case uses its own throwaway project toolaah-pkgtest-<random>-<case>
# from fixtures/compose.yaml.in, and install dirs live under one mktemp -d /tmp/toolaah-pkgtest-*
# (never /mnt/c, where file modes are not reliable). The EXIT trap tears it all down, then fails
# the run if any container, network or volume of those projects or the temp dir is left.
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
scripts="$root/packaging/scripts"
inst="$scripts/install.sh"
template="$scripts/templates/site.toml"
check_site="$root/deploy/site/common/check_site.py"
readme="$root/packaging/README-INSTALL.md"
fixture="$here/fixtures/compose.yaml.in"

rand=$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
base="toolaah-pkgtest-$rand"
work=$(mktemp -d "/tmp/$base.XXXXXX")
cap="$work/cap"
mkdir -p "$cap"
projects=()
listener_pid=""

failed=0
errs=()
n=0
rc=0
out=""
err=""

cleanup() {
  local status=$? p left=""
  [[ -n $listener_pid ]] && kill "$listener_pid" 2>/dev/null
  for p in "${projects[@]}"; do
    docker compose -p "$p" down -v --remove-orphans >/dev/null 2>&1
  done
  rm -rf "$work"
  for p in "${projects[@]}"; do
    left+=$(docker ps -aq --filter "label=com.docker.compose.project=$p" 2>/dev/null)
    left+=$(docker network ls -q --filter "label=com.docker.compose.project=$p" 2>/dev/null)
    left+=$(docker volume ls -q --filter "label=com.docker.compose.project=$p" 2>/dev/null)
  done
  [[ -e $work ]] && left+=" $work"
  if [[ -n $left ]]; then
    echo "FAIL leftover_check"
    echo "  - left behind: $left"
    exit 1
  fi
  echo "PASS leftover_check"
  exit "$status"
}
trap cleanup EXIT

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    failed=1
  fi
  errs=()
}

# run <args...>: runs install.sh; sets rc, out, err. Every output is kept under $cap so the
# secrets case can scan it.
run() {
  n=$((n + 1))
  bash "$inst" "$@" >"$cap/$n.out" 2>"$cap/$n.err"
  rc=$?
  out=$(cat "$cap/$n.out")
  err=$(cat "$cap/$n.err")
}

rc_is() { [[ $rc == "$1" ]]; }
rc_not() { [[ $rc != "$1" ]]; }
has_out() { grep -qE -- "$1" <<<"$out"; }
has_err() { grep -qE -- "$1" <<<"$err"; }
absent() { [[ ! -e $1 ]]; }
not() { ! "$@"; }

docker_ok=0
docker_why="docker not on PATH"
if command -v docker >/dev/null 2>&1; then
  if docker info >/dev/null 2>&1; then
    docker_ok=1
  else
    docker_why="docker info failed"
  fi
fi
need_docker() { ((docker_ok)) || errs+=("Docker not reachable: $docker_why"); ((docker_ok)); }

free_port() {
  python3 -I -B -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
}

# new_case <short>: sets P (project), D (install dir), O (the --install-dir/--project options),
# C (filled compose), S (site.toml with free ports HP and DP).
new_case() {
  P="$base-$1"
  projects+=("$P")
  D="$work/toolaah-pkgtest-$1"
  HP=$(free_port)
  DP=$(free_port)
  while [[ $DP == "$HP" ]]; do DP=$(free_port); done
  C="$work/$1.compose.yaml"
  S="$work/$1.site.toml"
  O=(--install-dir "$D" --project "$P")
  sed -e "s|@PROJECT@|$P|" -e "s|@HTTP_PORT@|$HP|" -e "s|@DB_PORT@|$DP|" "$fixture" >"$C"
  if [[ -f $template ]]; then
    sed -e "s|^port = 8080$|port = $HP|" -e "s|toolaah-postgres:5432|toolaah-postgres:$DP|" "$template" >"$S"
  fi
}

install_args=()
set_install_args() { install_args=(--install-dir "$D" --compose-file "$C" --site-config "$S" --project "$P"); }

no_resources() {
  [[ -z $(docker ps -aq --filter "label=com.docker.compose.project=$P") &&
    -z $(docker network ls -q --filter "label=com.docker.compose.project=$P") &&
    -z $(docker volume ls -q --filter "label=com.docker.compose.project=$P") ]]
}
running() {
  local s
  s=$(docker ps -a --filter "label=com.docker.compose.project=$P" --format '{{.State}}')
  [[ -n $s && -z $(grep -v '^running$' <<<"$s") ]]
}
volume_exists() { docker volume inspect "${P}_pgdata" >/dev/null 2>&1; }
# docker run -v would create a missing volume, so look only when it exists.
marker_is() {
  volume_exists && [[ $(docker run --rm --name "$P-probe" --entrypoint cat -v "${P}_pgdata:/d:ro" postgres:16 /d/marker 2>/dev/null) == "$1" ]]
}

gen_names=(pg_app_password pg_mon_password pg_repl_password pg_superuser_password core_bridge_token)
ext_names=(openai_key codex_auth.json claude_credentials.json sheets_sa.json smtp_password)

maps_paths() {
  grep -qF 'wsl(\.localhost|\$)' "$1" && grep -qF "'/mnt/' + \$root.Substring(0, 1).ToLower()" "$1"
}

t_ps1() {
  local f wrappers=(install start stop status uninstall backup rollback) w
  for w in "${wrappers[@]}"; do
    f="$scripts/$w.ps1"
    check "$w.ps1 exists" test -f "$f"
    [[ -f $f ]] || continue
    check "$w.ps1 calls wsl -d Ubuntu -e bash .../install.sh $w @args" \
      grep -qE "^wsl -d Ubuntu -e bash \\\$script $w @args\$" "$f"
    # `wsl ... -- cmd` re-parses the arguments in the Linux shell; only -e/--exec passes them as is.
    check "$w.ps1 never calls wsl with -- (shell re-parse)" bash -c "! grep -qE '^[^#]*\\bwsl(\\.exe)? .* -- ' '$f'"
    check "$w.ps1 passes the WSL exit code" grep -qE '^exit \$LASTEXITCODE$' "$f"
    check "$w.ps1 maps \\\\wsl.localhost\\..., \\\\wsl$\\... and C:\\... paths" maps_paths "$f"
  done
  local scan=()
  while IFS= read -r f; do scan+=("$f"); done < <(find "$scripts" -type f \( -name '*.ps1' -o -name '*.sh' \) 2>/dev/null)
  check "scripts to scan found" test "${#scan[@]}" -ge 8
  for f in "${scan[@]}"; do
    check "no elevation or installer in ${f#"$root"/}" \
      bash -c "! grep -nE 'RunAsAdministrator|-Verb|RunAs|\\bsudo\\b|\\bsu |pkexec|winget|choco|Docker ?Desktop' '$f'"
    check "no apt/apt-get run as a command in ${f#"$root"/}" \
      bash -c "! grep -nE '(^|[;&|(]|then|do)[[:space:]]*(apt|apt-get)[[:space:]]' '$f'"
  done
  check "install.ps1 checks wsl.exe and the Ubuntu distro" \
    bash -c "grep -q 'wsl --install -d Ubuntu' '$scripts/install.ps1' && grep -q 'Get-Command wsl.exe' '$scripts/install.ps1'"
  if command -v powershell.exe >/dev/null 2>&1 && (cd /tmp && powershell.exe -NoProfile -Command 'exit 0') >/dev/null 2>&1; then
    need_docker || { finish install_ps1_dry_run_no_admin; return; }
    new_case ps1
    set_install_args
    n=$((n + 1))
    (cd /tmp && powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(wslpath -w "$scripts/install.ps1")" \
      --dry-run "${install_args[@]}") >"$cap/$n.out" 2>"$cap/$n.err"
    rc=$?
    out=$(tr -d '\r' <"$cap/$n.out")
    err=$(tr -d '\r' <"$cap/$n.err")
    check "powershell install.ps1 --dry-run (the install dry run) exit 0 (got $rc): $err" rc_is 0
    check "DRY-RUN: lines" has_out '^DRY-RUN: '
    check "secret write line" has_out '^DRY-RUN: write secrets/pg_app_password \(mode 600\)$'
    check "install dir not created" absent "$D"
    check "no Docker resource for $P" no_resources
    # Arguments and the wrapper's own folder must reach install.sh unchanged: a copy in a folder
    # named with a space, $HOME, ; and (), called with a --project holding $x and ;.
    local odd="$work/toolaah ps1 (1) \$HOME;x" bad='toolaah$x;echo INJECTED'
    mkdir -p "$odd"
    cp "$inst" "$scripts/status.ps1" "$odd/"
    n=$((n + 1))
    (cd /tmp && powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(wslpath -w "$odd/status.ps1")" \
      --install-dir "$D" --project "$bad") >"$cap/$n.out" 2>"$cap/$n.err"
    rc=$?
    out=$(tr -d '\r' <"$cap/$n.out")
    err=$(tr -d '\r' <"$cap/$n.err")
    check "odd folder, --project '$bad': exit 2 (got $rc): $err" rc_is 2
    check "--project value reaches install.sh literally" grep -qF -- "($bad)" <<<"$err"
    check "nothing from the argument was run" not grep -qx INJECTED <<<"$out$err"
    rm -rf "$odd"
  else
    echo "  (powershell.exe not reachable: static scan only)"
  fi
  finish install_ps1_dry_run_no_admin
}

t_dry() {
  need_docker || { finish install_sh_dry_run; return; }
  new_case dry
  set_install_args
  run install --dry-run "${install_args[@]}"
  check "exit 0 (got $rc): $err" rc_is 0
  check "mkdir line" has_out "^DRY-RUN: mkdir $D"
  check "copy compose line" has_out "^DRY-RUN: copy .* $D/compose.yaml$"
  check "copy site.toml line" has_out "^DRY-RUN: copy .* $D/site.toml$"
  check "check_site line" has_out "^DRY-RUN: check_site.py $D/site.toml$"
  local s
  for s in "${gen_names[@]}"; do
    check "secret line $s" has_out "^DRY-RUN: write secrets/$s \(mode 600\)$"
  done
  check "every action line starts DRY-RUN:" bash -c "! grep -vE '^(DRY-RUN: |install.sh: |  |next: )' '$cap/$n.out'"
  check "install dir not created" absent "$D"
  check "no Docker resource for $P" no_resources
  check "work dir holds only test inputs" \
    bash -c "[[ -z \$(find '$work' -mindepth 1 -maxdepth 1 ! -name cap ! -name '*.compose.yaml' ! -name '*.site.toml') ]]"
  finish install_sh_dry_run
}

t_port() {
  need_docker || { finish preflight_port_conflict; return; }
  new_case port
  local lp ready="$work/listener.ready"
  lp=$(free_port)
  python3 -I -B -c 'import socket, sys, time
s = socket.socket(); s.bind(("127.0.0.1", int(sys.argv[1]))); s.listen()
open(sys.argv[2], "w").close(); time.sleep(600)' "$lp" "$ready" &
  listener_pid=$!
  for _ in $(seq 50); do [[ -e $ready ]] && break; sleep 0.1; done
  sed -i "s|^port = $HP$|port = $lp|" "$S"
  set_install_args
  run install "${install_args[@]}"
  check "exit non-zero (got $rc)" rc_not 0
  check "names port $lp and http.port" bash -c "grep -E -- '$lp' <<<\"\$1\" | grep -q 'http.port'" _ "$out$err"
  check "install dir not created" absent "$D"
  check "no Docker resource for $P" no_resources
  run install --dry-run "${install_args[@]}"
  check "dry-run also fails preflight (got $rc)" rc_not 0
  sed -i "s|^port = $lp$|port = $HP|; s|toolaah-postgres:$DP|toolaah-postgres:$lp|" "$S"
  run install "${install_args[@]}"
  check "db.url port taken: exit non-zero (got $rc)" rc_not 0
  check "names port $lp and db.url" bash -c "grep -E -- '$lp' <<<\"\$1\" | grep -q 'db.url'" _ "$out$err"
  check "install dir still not created" absent "$D"
  kill "$listener_pid" 2>/dev/null
  wait "$listener_pid" 2>/dev/null
  listener_pid=""
  finish preflight_port_conflict
}

t_roundtrip() {
  need_docker || { finish backup_rollback_roundtrip; return; }
  new_case rb
  set_install_args
  run install "${install_args[@]}"
  check "install exit 0 (got $rc): $err" rc_is 0
  check "install does not start the project" no_resources
  local orig="$work/rb.orig.toml" b1 b2
  cp "$D/site.toml" "$orig" 2>/dev/null
  run rollback "${O[@]}"
  check "rollback with no backup: exit non-zero (got $rc)" rc_not 0
  check "rollback with no backup: site.toml unchanged" cmp -s "$D/site.toml" "$orig"
  check "rollback with no backup: nothing started" no_resources
  run start --dry-run "${O[@]}"
  check "start --dry-run exit 0 (got $rc): $err" rc_is 0
  check "start --dry-run prints the up line" has_out "^DRY-RUN: docker compose -p $P -f $D/compose.yaml --profile primary up -d$"
  check "start --dry-run starts nothing" no_resources
  run start "${O[@]}"
  check "start exit 0 (got $rc): $err" rc_is 0
  check "running after start" running
  run status "${O[@]}"
  check "status exit 0 when running (got $rc)" rc_is 0
  check "status names the install dir" has_out "$D"
  check "status lists a missing external secret by name" has_out 'openai_key'
  run backup "${O[@]}"
  check "backup exit 0 (got $rc): $err" rc_is 0
  b1=$(grep -oE "$D/backups/[0-9]{8}T[0-9]{6}Z(-[0-9]+)?" <<<"$out" | head -n 1)
  check "backup prints its path ($b1)" test -n "$b1"
  check "backup holds site.toml and compose.yaml" bash -c "cmp -s '$b1/site.toml' '$orig' && test -f '$b1/compose.yaml'"
  check "backup holds no secrets" bash -c "[[ \$(ls -A '$b1') == \$'compose.yaml\nsite.toml' ]]"
  run backup "${O[@]}"
  b2=$(grep -oE "$D/backups/[0-9]{8}T[0-9]{6}Z(-[0-9]+)?" <<<"$out" | head -n 1)
  check "second backup is a new dir ($b2)" bash -c "[[ -n '$b2' && '$b2' != '$b1' && -d '$b1' && -d '$b2' ]]"
  echo '# changed after the backup' >>"$D/site.toml"
  run stop --dry-run "${O[@]}"
  check "stop --dry-run leaves it running" running
  run stop "${O[@]}"
  check "stop exit 0 (got $rc)" rc_is 0
  check "not running after stop" not running
  run status "${O[@]}"
  check "status non-zero when stopped (got $rc)" rc_not 0
  run rollback --dry-run "${O[@]}"
  check "rollback --dry-run exit 0 (got $rc)" rc_is 0
  check "rollback --dry-run leaves site.toml changed" bash -c "! cmp -s '$D/site.toml' '$orig'"
  run rollback "${O[@]}"
  check "rollback exit 0 (got $rc): $err" rc_is 0
  check "site.toml restored" cmp -s "$D/site.toml" "$orig"
  check "running again after rollback" running
  check "volume kept" volume_exists
  run uninstall --purge-data "${O[@]}"
  finish backup_rollback_roundtrip
}

t_uninstall() {
  need_docker || { finish uninstall_keeps_data_volume; return; }
  new_case un
  set_install_args
  run install "${install_args[@]}"
  check "install exit 0 (got $rc): $err" rc_is 0
  run start "${O[@]}"
  check "start exit 0 (got $rc)" rc_is 0
  docker compose -p "$P" -f "$D/compose.yaml" exec -T toolaah-postgres \
    sh -c 'echo keep-me > /var/lib/postgresql/data/marker' >/dev/null 2>&1
  check "marker written" marker_is keep-me
  run backup "${O[@]}"
  local bad
  for bad in --purge --purge-dat --dry --purge-data=yes; do
    run uninstall "$bad" "${O[@]}"
    check "uninstall $bad: exit 2 (got $rc)" rc_is 2
    check "uninstall $bad: usage on stderr" has_err '^usage: '
    check "uninstall $bad: install dir intact" test -f "$D/compose.yaml"
    check "uninstall $bad: still running" running
  done
  run uninstall --purge-data --dry-run "${O[@]}"
  check "purge --dry-run exit 0 (got $rc)" rc_is 0
  check "purge --dry-run prints down -v" has_out '^DRY-RUN: docker compose .* down -v$'
  check "purge --dry-run removes nothing" bash -c "test -f '$D/compose.yaml' && test -d '$D/secrets'"
  check "purge --dry-run keeps the volume" volume_exists
  # Entry names holding a newline must be removed whole, never split into secrets or backups.
  local odd odds=($'x\nsecrets' $'x\nbackups' $'a\nb')
  for odd in "${odds[@]}"; do : >"$D/$odd"; done
  run uninstall --dry-run "${O[@]}"
  check "uninstall --dry-run exit 0 (got $rc)" rc_is 0
  for odd in "${odds[@]}"; do
    check "uninstall --dry-run keeps ${odd/$'\n'/\\n}" test -f "$D/$odd"
  done
  run uninstall "${O[@]}"
  check "uninstall exit 0 (got $rc): $err" rc_is 0
  for odd in "${odds[@]}"; do
    check "uninstall removed ${odd/$'\n'/\\n}" absent "$D/$odd"
  done
  check "volume kept" volume_exists
  check "marker kept" marker_is keep-me
  check "no container left" bash -c "[[ -z \$(docker ps -aq --filter 'label=com.docker.compose.project=$P') ]]"
  check "secrets/ kept" test -s "$D/secrets/pg_app_password"
  check "backups/ kept" test -d "$D/backups"
  check "only secrets/ and backups/ left" bash -c "[[ \$(ls -A '$D') == \$'backups\nsecrets' ]]"
  check "says what was kept" has_out 'kept'
  check "prints the purge command" has_out "uninstall --purge-data"
  run uninstall --purge-data "${O[@]}"
  check "purge exit 0 (got $rc): $err" rc_is 0
  check "volume removed" not volume_exists
  check "install dir removed" absent "$D"
  check "no Docker resource for $P" no_resources
  finish uninstall_keeps_data_volume
}

t_readme() {
  local steps
  steps=$(awk '/^## /{in_steps = ($0 == "## Steps")} in_steps && /^[0-9]+\. /' "$readme" 2>/dev/null | wc -l)
  check "README-INSTALL.md exists" test -f "$readme"
  check "5 to 8 numbered steps under ## Steps (got $steps)" test "$steps" -ge 5 -a "$steps" -le 8
  check "one ## Steps section" test "$(grep -c '^## Steps$' "$readme" 2>/dev/null)" = 1
  check "points to the restore drill" grep -q 'deploy/restore-drill/README.md' "$readme"
  check "says it is a draft" grep -qi 'draft' "$readme"
  finish readme_steps_5_to_8
}

t_template() {
  local o
  o=$(python3 -I -B "$check_site" "$template" 2>&1)
  check "check_site OK on the template ($o)" test "$o" = "OK $template"
  check "template sets [http] port = 8080" bash -c "grep -qx '\[http\]' '$template' && grep -qx 'port = 8080' '$template'"
  check "template keeps the # SITE: markers" test "$(grep -c '# SITE:' "$template" 2>/dev/null)" -ge 4
  need_docker || { finish site_template_passes_check; return; }
  new_case tpl
  set_install_args
  run install "${install_args[@]}"
  check "install exit 0 (got $rc): $err" rc_is 0
  o=$(python3 -I -B "$check_site" "$D/site.toml" 2>&1)
  check "check_site OK on the installed site.toml ($o)" test "$o" = "OK $D/site.toml"
  run uninstall --purge-data "${O[@]}"
  finish site_template_passes_check
}

t_secrets() {
  need_docker || { finish secrets_owner_only_never_printed; return; }
  new_case sec
  set_install_args
  local first=$((n + 1)) s f v
  run install "${install_args[@]}"
  check "install exit 0 (got $rc): $err" rc_is 0
  for s in "${ext_names[@]}"; do
    check "install names external secret $s" has_out "$s"
  done
  check "install names the next step (start)" has_out 'start'
  check "secrets dir mode 700" test "$(stat -c %a "$D/secrets" 2>/dev/null)" = 700
  check "exactly the five generated files" \
    bash -c "[[ \$(ls '$D/secrets' | sort) == \$(printf '%s\n' ${gen_names[*]} | sort) ]]"
  mkdir -p "$work/sec.keep"
  for s in "${gen_names[@]}"; do
    f="$D/secrets/$s"
    check "$s mode 600" test "$(stat -c %a "$f" 2>/dev/null)" = 600
    check "$s at least 32 bytes" test "$(stat -c %s "$f" 2>/dev/null || echo 0)" -ge 32
    check "$s URL-safe text" bash -c "[[ \$(cat '$f') =~ ^[A-Za-z0-9_-]+\$ ]]"
    cp "$f" "$work/sec.keep/$s" 2>/dev/null
  done
  run install "${install_args[@]}"
  check "install over an existing install refused (got $rc)" rc_not 0
  run status "${O[@]}"
  run uninstall "${O[@]}"
  check "uninstall exit 0 (got $rc)" rc_is 0
  run install "${install_args[@]}"
  check "reinstall over kept secrets exit 0 (got $rc): $err" rc_is 0
  for s in "${gen_names[@]}"; do
    check "$s byte-identical after reinstall" cmp -s "$D/secrets/$s" "$work/sec.keep/$s"
  done
  run backup "${O[@]}"
  run uninstall --purge-data "${O[@]}"
  for s in "${gen_names[@]}"; do
    [[ -s $work/sec.keep/$s ]] || continue
    v=$(cat "$work/sec.keep/$s")
    check "$s value in no captured output" bash -c "! grep -rqF -- \"\$1\" '$cap'" _ "$v"
  done
  check "outputs were captured" test "$n" -gt "$first"
  rm -rf "$work/sec.keep"
  finish secrets_owner_only_never_printed
}

t_refuse() {
  local d="$work/notours" home_before
  local c="$work/refuse.compose.yaml"
  sed -e "s|@PROJECT@|$base-refuse|" -e "s|@HTTP_PORT@|1|" -e "s|@DB_PORT@|2|" "$fixture" >"$c"
  run install --dry-run --install-dir "$d" --compose-file "$c" --project "$base-refuse"
  check "non-toolaah dir: exit 2 (got $rc)" rc_is 2
  check "non-toolaah dir: not created" absent "$d"
  run install --install-dir "$d" --compose-file "$c" --project "$base-refuse"
  check "non-toolaah dir (no dry-run): exit 2 (got $rc)" rc_is 2
  check "non-toolaah dir (no dry-run): not created" absent "$d"
  run status --install-dir "$d"
  check "status on non-toolaah dir: exit 2 (got $rc)" rc_is 2
  check "status: not created" absent "$d"
  home_before=$(ls -A "$HOME" | sha256sum)
  run install --install-dir "$HOME" --compose-file "$c" --project "$base-refuse"
  check "\$HOME: exit 2 (got $rc)" rc_is 2
  run uninstall --purge-data --install-dir "$HOME/" --project "$base-refuse"
  check "\$HOME/ purge: exit 2 (got $rc)" rc_is 2
  run uninstall --purge-data --install-dir / --project "$base-refuse"
  check "/ purge: exit 2 (got $rc)" rc_is 2
  check "\$HOME unchanged" test "$(ls -A "$HOME" | sha256sum)" = "$home_before"
  local p
  for p in other toolaah-Bad 'toolaah;rm' 'toolaah x' ''; do
    run install --dry-run --install-dir "$work/toolaah-pkgtest-refuse" --compose-file "$c" --project "$p"
    check "project '$p': exit 2 (got $rc)" rc_is 2
  done
  # The refusal shows the --project value with its control characters removed.
  local shown
  for p in $'toolaah\e[2J' $'toolaah\a' $'toolaah\rFAKE' $'toolaah\nINJECTED'; do
    shown=$(printf '%s' "$p" | LC_ALL=C tr -d '[:cntrl:]')
    run install --dry-run --install-dir "$work/toolaah-pkgtest-refuse" --compose-file "$c" --project "$p"
    check "project '$shown' (control chars): exit 2 (got $rc)" rc_is 2
    check "project '$shown': no control byte on stderr" not bash -c "tr -d '\n' <'$cap/$n.err' | LC_ALL=C grep -q '[[:cntrl:]]'"
    check "project '$shown': stderr has 2 lines" test "$(wc -l <"$cap/$n.err")" = 2
    check "project '$shown': FAIL line shows ($shown)" grep -qF -- "($shown)" <<<"$(head -n 1 "$cap/$n.err")"
  done
  check "bad project: nothing created" absent "$work/toolaah-pkgtest-refuse"
  run bogus --install-dir "$work/toolaah-pkgtest-refuse"
  check "unknown command: exit 2 (got $rc)" rc_is 2
  check "unknown command: usage on stderr" has_err '^usage: '
  run
  check "no command: exit 2 (got $rc)" rc_is 2
  run status --install-dir
  check "missing value: exit 2 (got $rc)" rc_is 2
  run status --install-dir "$work/toolaah-pkgtest-refuse" --extra
  check "unknown option: exit 2 (got $rc)" rc_is 2
  run start --purge-data --install-dir "$work/toolaah-pkgtest-refuse"
  check "--purge-data outside uninstall: exit 2 (got $rc)" rc_is 2
  run status --site-config "$c" --install-dir "$work/toolaah-pkgtest-refuse"
  check "--site-config outside install: exit 2 (got $rc)" rc_is 2
  check "usage errors: nothing created" absent "$work/toolaah-pkgtest-refuse"
  finish refuses_unsafe_install_dir
}

if [[ ! -f $inst ]]; then
  echo "missing $inst"
fi
((docker_ok)) || echo "Docker not reachable ($docker_why): Docker cases will FAIL"
t_ps1
t_dry
t_port
t_roundtrip
t_uninstall
t_readme
t_template
t_secrets
t_refuse
exit "$failed"
