# Shared helpers for the C3 bench fakes. test.sh copies the fakes into
# <case dir>/bin; state lives next to that dir, so the fakes read no env:
#   <case dir>/scenario   key=value (the last line for a key wins)
#   <case dir>/calls.log  one line per call: <fake name> <argv...>
#   <case dir>/state/     the simulated stack (versions, outage, holds, claims)
fake_root=$(cd "$(dirname "$0")/.." && pwd)
st=$fake_root/state
mkdir -p "$st"

fake_log() {
  { printf '%s' "$(basename "$0")"; printf ' %s' "$@"; printf '\n'; } >>"$fake_root/calls.log"
}

# fake_get <key> <default>: the scenario value for <key>.
fake_get() {
  local line
  line=$(grep -E "^$1=" "$fake_root/scenario" 2>/dev/null | tail -n 1)
  if [[ -n $line ]]; then printf '%s\n' "${line#*=}"; else printf '%s\n' "$2"; fi
}

# fake_next <key> <default>: comma list value for this call (the last repeats).
# Sequential callers only (one counter file per key).
fake_next() {
  local key=$1 list n
  list=$(fake_get "$key" "$2")
  n=$(cat "$st/n_$key" 2>/dev/null || echo 0)
  echo $((n + 1)) >"$st/n_$key"
  IFS=, read -r -a vals <<<"$list"
  if ((n < ${#vals[@]})); then
    printf '%s\n' "${vals[n]}"
  else
    printf '%s\n' "${vals[${#vals[@]} - 1]}"
  fi
}

outage_on() { [[ $(cat "$st/outage" 2>/dev/null) == 1 ]]; }
# Catching up = restored, and no pg_stat_replication sample has shown streaming yet.
catching_up() { [[ -f $st/catchup && ! -f $st/streamed ]]; }
now_ms() { local t=${EPOCHREALTIME/./}; echo $((t / 1000)); }
