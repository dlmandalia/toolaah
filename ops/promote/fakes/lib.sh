# Shared helpers for the promote fakes. test.sh copies the fakes into
# <case dir>/bin; state lives next to that dir, so the fakes read no env:
#   <case dir>/scenario   key=v1,v2,... (one value per call, the last repeats)
#   <case dir>/calls.log  one line per call: <fake name> <argv...>
#   <case dir>/state/     per-key call counters
fake_root=$(cd "$(dirname "$0")/.." && pwd)

fake_log() {
  { printf '%s' "$(basename "$0")"; printf ' %s' "$@"; printf '\n'; } >>"$fake_root/calls.log"
}

# fake_next <key> <default>: print this call's scenario value for <key>.
fake_next() {
  local key=$1 def=$2 line list n
  line=$(grep -E "^$key=" "$fake_root/scenario" 2>/dev/null | tail -n 1)
  list=${line#*=}
  [[ -n $line ]] || list=$def
  mkdir -p "$fake_root/state"
  n=$(cat "$fake_root/state/$key" 2>/dev/null || echo 0)
  echo $((n + 1)) >"$fake_root/state/$key"
  IFS=, read -r -a vals <<<"$list"
  if ((n < ${#vals[@]})); then
    printf '%s\n' "${vals[n]}"
  else
    printf '%s\n' "${vals[${#vals[@]} - 1]}"
  fi
}
