# toolaah-bench-fake
# Shared helpers for the C5 bench fakes. test.sh copies the fakes into
# <case dir>/bin; state lives next to that dir, so the fakes read no env:
#   <case dir>/scenario    key=v1,v2,... (one value per call, the last repeats)
#   <case dir>/calls.log   one line per call: <fake name> <argv...>
#   <case dir>/state/      per-key call counters, the fake DB (db: "<id> <round>"
#                          lines) and its id sequence
# Plain bash builtins where possible: the fakes run hundreds of times per case.
fake_root=${0%/*}/..
[[ -d $fake_root/state ]] || mkdir -p "$fake_root/state"

# One write per line: background fakes log at the same time.
fake_log() {
  local line
  printf -v line ' %s' "$@"
  printf '%s\n' "${0##*/}$line" >>"$fake_root/calls.log"
}

# fake_next <key> <default>: print this call's scenario value for <key>.
fake_next() {
  local key=$1 list=$2 line n=0 vals
  while IFS= read -r line; do
    [[ $line == "$key="* ]] && list=${line#*=}
  done <"$fake_root/scenario"
  if [[ $list != *,* ]]; then
    printf '%s\n' "$list"
    return
  fi
  exec 8>>"$fake_root/state/lock"
  flock 8
  [[ -f $fake_root/state/$key ]] && read -r n <"$fake_root/state/$key"
  echo $((n + 1)) >"$fake_root/state/$key"
  flock -u 8
  IFS=, read -r -a vals <<<"$list"
  if ((n < ${#vals[@]})); then
    printf '%s\n' "${vals[n]}"
  else
    printf '%s\n' "${vals[${#vals[@]} - 1]}"
  fi
}
