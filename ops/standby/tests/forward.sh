#!/usr/bin/env bash
# CR-113 tests for ops/standby/tailnet-forward.sh.
#
# Usage: bash ops/standby/tests/forward.sh   (from the repo root or any directory)
# Needs bash and coreutils. No network, no Windows and no real netsh: every PATH directory that
# holds a netsh.exe (WSL interop puts C:\Windows\System32 on PATH) is dropped, and each case
# writes its own netsh.exe stub into a fresh dir under one mktemp work dir, removed on exit. The
# stub records its arguments and fails on `delete`, `add` or every call, as the case asks. This
# test keeps its stub out of tests/stubs/, which run.sh copies wholesale.
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
# shellcheck disable=SC2329 # the t_* cases are called through run_case
set -euo pipefail

# One { } group so bash parses the file once (re-reading it from /mnt/c after each command is slow).
{

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRIPT="$HERE/../tailnet-forward.sh"
PC=100.101.102.103
SB=100.90.1.2

# PATH without any directory that holds a real netsh.exe.
SAFE_PATH=""
IFS=: read -ra dirs <<<"$PATH"
for d in "${dirs[@]}"; do
  [[ -n $d && ! -e $d/netsh.exe ]] || continue
  SAFE_PATH+="${SAFE_PATH:+:}$d"
done
if PATH="$SAFE_PATH" command -v netsh.exe >/dev/null; then
  echo "error: a netsh.exe is still on the test PATH" >&2
  exit 2
fi

WORK="$(mktemp -d /tmp/cr113-test.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

FAILED=0
WHY=""
C=""
N=0
RC=0
OUT=""
ERR=""

WANT_APPLY="netsh.exe interface portproxy delete v4tov4 listenaddress=$PC listenport=8080
netsh.exe interface portproxy delete v4tov4 listenaddress=$PC listenport=5432
netsh.exe advfirewall firewall delete rule name=toolaah-standby-forward
netsh.exe interface portproxy add v4tov4 listenaddress=$PC listenport=8080 connectaddress=127.0.0.1 connectport=8080
netsh.exe interface portproxy add v4tov4 listenaddress=$PC listenport=5432 connectaddress=127.0.0.1 connectport=5432
netsh.exe advfirewall firewall add rule name=toolaah-standby-forward dir=in action=allow protocol=TCP localip=$PC localport=8080,5432 remoteip=$SB"
WANT_REMOVE="$(head -n 3 <<<"$WANT_APPLY")"
# The stub's recorded arguments: each command after the netsh.exe word.
CALLS_APPLY="${WANT_APPLY//netsh.exe /}"
CALLS_REMOVE="${WANT_REMOVE//netsh.exe /}"

# new_case <fail>: fresh case dir $C with a netsh.exe stub in $C/bin that appends its arguments
# to $C/calls and exits 1 when <fail> is delete or add and that word is an argument, or when
# <fail> is all. <fail> none never fails.
new_case() {
  N=$((N + 1))
  C="$WORK/case$N"
  mkdir -p "$C/bin"
  cat >"$C/bin/netsh.exe" <<EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >>"$C/calls"
case "$1" in
  all) exit 1 ;;
  none) exit 0 ;;
esac
for a in "\$@"; do
  [[ \$a != "$1" ]] || exit 1
done
exit 0
EOF
  chmod +x "$C/bin/netsh.exe"
}

# run_fwd <args...>: runs the script with the case stub first on PATH; sets RC, OUT, ERR.
run_fwd() {
  RC=0
  PATH="$C/bin:$SAFE_PATH" bash "$SCRIPT" "$@" >"$C/out" 2>"$C/err" || RC=$?
  OUT="$(cat "$C/out")"
  ERR="$(cat "$C/err")"
}

# calls: the stub calls so far, one per line ("" when there were none).
calls() {
  if [[ -f $C/calls ]]; then cat "$C/calls"; fi
}

# (a) apply dry-run prints the six commands byte for byte.
t_dry_apply() {
  new_case none
  run_fwd --pc-ip "$PC" --standby-ip "$SB" --dry-run
  [[ $RC -eq 0 ]] || { WHY="exit $RC, stderr '$ERR'"; return 1; }
  [[ $(cat "$C/out") == "$WANT_APPLY" ]] || { WHY="stdout differs: $(diff <(printf '%s\n' "$WANT_APPLY") "$C/out" | head -n 3 | tr '\n' ' ')"; return 1; }
  [[ $(tail -c 1 "$C/out" | od -An -c | tr -d ' ') == '\n' ]] || { WHY="stdout does not end in one newline"; return 1; }
  [[ -z $ERR ]] || { WHY="stderr not empty: $ERR"; return 1; }
}

# (b) remove dry-run prints the three remove commands byte for byte.
t_dry_remove() {
  new_case none
  run_fwd --pc-ip "$PC" --standby-ip "$SB" --remove --dry-run
  [[ $RC -eq 0 ]] || { WHY="exit $RC, stderr '$ERR'"; return 1; }
  [[ $(cat "$C/out") == "$WANT_REMOVE" ]] || { WHY="stdout differs: $(diff <(printf '%s\n' "$WANT_REMOVE") "$C/out" | head -n 3 | tr '\n' ' ')"; return 1; }
  [[ -z $ERR ]] || { WHY="stderr not empty: $ERR"; return 1; }
}

# (c) dry-run never calls netsh.exe: a stub that always fails leaves no marker.
t_dry_no_call() {
  local args
  for args in "--dry-run" "--remove --dry-run" "--dry-run --remove"; do
    new_case all
    # shellcheck disable=SC2086 # $args is a fixed list of flags
    run_fwd --pc-ip "$PC" --standby-ip "$SB" $args
    [[ $RC -eq 0 ]] || { WHY="[$args] exit $RC with a failing stub"; return 1; }
    [[ ! -e $C/calls ]] || { WHY="[$args] netsh.exe was called: $(calls | head -n 1)"; return 1; }
  done
}

# (d) every rejected input exits 2, prints nothing to stdout, one line to stderr, calls nothing.
t_reject() {
  local -a cases=(
    "--standby-ip $SB --dry-run"
    "--pc-ip $PC --dry-run"
    "--dry-run"
    ""
    "--pc-ip"
    "--pc-ip $PC --standby-ip"
    "--pc-ip $PC --standby-ip $SB --pc-ip $PC --dry-run"
    "--pc-ip $PC --standby-ip $SB --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip $SB --dry-run --dry-run"
    "--pc-ip $PC --standby-ip $SB --remove --remove"
    "--pc-ip $PC --standby-ip $SB --force"
    "--pc-ip $PC --standby-ip $SB --dry-run --force"
    "--pc-ip $PC --standby-ip $SB --dry-run extra"
    "extra --pc-ip $PC --standby-ip $SB --dry-run"
    "--pc-ip 0.0.0.0 --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip 0.0.0.0 --dry-run"
    "--pc-ip 192.168.1.10 --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip 192.168.1.10 --dry-run"
    "--pc-ip 10.0.0.5 --standby-ip $SB --dry-run"
    "--pc-ip 127.0.0.1 --standby-ip $SB --dry-run"
    "--pc-ip 100.64.0.0/10 --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip 100.90.1.2/32 --dry-run"
    "--pc-ip toolaah-pc --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip vps --dry-run"
    "--pc-ip 100.128.0.1 --standby-ip $SB --dry-run"
    "--pc-ip 100.63.255.255 --standby-ip $SB --dry-run"
    "--pc-ip 101.64.0.1 --standby-ip $SB --dry-run"
    "--pc-ip 100.64.0.256 --standby-ip $SB --dry-run"
    "--pc-ip 100.300.0.1 --standby-ip $SB --dry-run"
    "--pc-ip 100.64.1 --standby-ip $SB --dry-run"
    "--pc-ip 100.64.1.2.3 --standby-ip $SB --dry-run"
    "--pc-ip +100.64.1.2 --standby-ip $SB --dry-run"
    "--pc-ip -100.64.1.2 --standby-ip $SB --dry-run"
    "--pc-ip 100.64.1.2x --standby-ip $SB --dry-run"
    "--pc-ip 100.64.1.-2 --standby-ip $SB --dry-run"
    "--pc-ip $PC --standby-ip $PC --dry-run"
    "--pc-ip $PC --standby-ip $PC"
    "--pc-ip 0.0.0.0 --standby-ip $SB"
    "--pc-ip 0.0.0.0 --standby-ip $SB --remove"
    "--pc-ip $PC --remove"
  )
  local args
  for args in "${cases[@]}"; do
    new_case none
    # shellcheck disable=SC2086 # each case is a word list
    run_fwd $args
    if [[ $RC -ne 2 || -n $OUT ]]; then
      WHY="[$args] exit $RC, stdout '$(head -n 1 <<<"$OUT")'; want 2 and empty stdout"
      return 1
    fi
    [[ -n $ERR && $(wc -l <"$C/err") -eq 1 ]] || { WHY="[$args] stderr is not one line: '$ERR'"; return 1; }
    [[ ! -e $C/calls ]] || { WHY="[$args] netsh.exe was called"; return 1; }
  done
  # Empty values and values with spaces or newlines, passed as single arguments.
  local v
  for v in "" " $PC" "$PC " "100.64.0.1 100.64.0.2" $'100.64.0.1\n100.64.0.2' $'100.64.0.1\n'; do
    new_case none
    run_fwd --pc-ip "$v" --standby-ip "$SB" --dry-run
    if [[ $RC -ne 2 || -n $OUT ]]; then
      WHY="[--pc-ip ${v@Q}] exit $RC, stdout '$(head -n 1 <<<"$OUT")'; want 2 and empty stdout"
      return 1
    fi
    [[ $(wc -l <"$C/err") -eq 1 ]] || { WHY="[--pc-ip ${v@Q}] stderr is not one line: '$ERR'"; return 1; }
  done
}

# (e) apply and remove make exactly the calls their dry-runs list, in order, and echo each one.
t_apply_calls() {
  new_case none
  run_fwd --pc-ip "$PC" --standby-ip "$SB"
  [[ $RC -eq 0 ]] || { WHY="apply exit $RC, stderr '$ERR'"; return 1; }
  [[ $(calls) == "$CALLS_APPLY" ]] || { WHY="apply calls differ from the dry-run: $(calls | tr '\n' '|')"; return 1; }
  [[ $OUT == "$WANT_APPLY" ]] || { WHY="apply did not echo the six commands"; return 1; }
  new_case none
  run_fwd --pc-ip "$PC" --standby-ip "$SB" --remove
  [[ $RC -eq 0 ]] || { WHY="remove exit $RC, stderr '$ERR'"; return 1; }
  [[ $(calls) == "$CALLS_REMOVE" ]] || { WHY="remove calls differ from the dry-run: $(calls | tr '\n' '|')"; return 1; }
  [[ $OUT == "$WANT_REMOVE" ]] || { WHY="remove did not echo the three commands"; return 1; }
}

# (f) failing deletes are ignored: apply still adds and exits 0; remove exits 0 with notes.
t_delete_fails() {
  new_case delete
  run_fwd --pc-ip "$PC" --standby-ip "$SB"
  [[ $RC -eq 0 ]] || { WHY="apply exit $RC with failing deletes, stderr '$ERR'"; return 1; }
  [[ $(calls) == "$CALLS_APPLY" ]] || { WHY="apply calls: $(calls | tr '\n' '|')"; return 1; }
  new_case delete
  run_fwd --pc-ip "$PC" --standby-ip "$SB" --remove
  [[ $RC -eq 0 ]] || { WHY="remove exit $RC with failing deletes, stderr '$ERR'"; return 1; }
  [[ $(calls | wc -l) -eq 3 ]] || { WHY="remove made $(calls | wc -l) calls, want 3"; return 1; }
  [[ $(grep -c '^note:' "$C/err") -eq 3 ]] || { WHY="remove stderr has no note per failed command: '$ERR'"; return 1; }
}

# (g) the first failing add stops apply with exit 1, names it on stderr, and nothing runs after.
t_add_fails() {
  new_case add
  run_fwd --pc-ip "$PC" --standby-ip "$SB"
  [[ $RC -eq 1 ]] || { WHY="apply exit $RC with a failing add, want 1"; return 1; }
  [[ $(calls) == "$(head -n 4 <<<"$CALLS_APPLY")" ]] || { WHY="calls after the failing add: $(calls | tr '\n' '|')"; return 1; }
  grep -qF "$(sed -n 4p <<<"$WANT_APPLY")" <<<"$ERR" || { WHY="stderr does not name the failing command: '$ERR'"; return 1; }
}

# (h) apply and remove exit 2 when netsh.exe is not on PATH.
t_no_netsh() {
  local args
  for args in "" "--remove"; do
    new_case none
    rm "$C/bin/netsh.exe"
    # shellcheck disable=SC2086 # $args is empty or one flag
    run_fwd --pc-ip "$PC" --standby-ip "$SB" $args
    [[ $RC -eq 2 ]] || { WHY="[${args:-apply}] exit $RC with no netsh.exe, want 2"; return 1; }
    grep -q 'netsh.exe' <<<"$ERR" || { WHY="[${args:-apply}] stderr does not name netsh.exe: '$ERR'"; return 1; }
  done
}

run_case() {
  local name=$1 fn=$2
  WHY=""
  # Runs in this shell so WHY is kept; each step checks its own result.
  if "$fn"; then
    echo "PASS $name"
  else
    echo "FAIL $name: ${WHY:-unexpected error}"
    FAILED=1
  fi
}

run_case a_dry_run_apply_text t_dry_apply
run_case b_dry_run_remove_text t_dry_remove
run_case c_dry_run_calls_nothing t_dry_no_call
run_case d_rejected_inputs_exit_2 t_reject
run_case e_apply_calls_match_dry_run t_apply_calls
run_case f_failed_deletes_ignored t_delete_fails
run_case g_failed_add_stops t_add_fails
run_case h_no_netsh_exit_2 t_no_netsh

exit "$FAILED"
}
