#!/usr/bin/env bash
# CR-113 host-side tailnet forward on the PC (follow-up of CR-101, evidence/CR-101/defects.md D3).
# CR-101 publishes core and Postgres on 127.0.0.1:8080 and 127.0.0.1:5432 only. This forwards the
# PC's tailnet address, ports 8080 and 5432, to 127.0.0.1 with `netsh interface portproxy` (v4tov4)
# and adds one Windows Firewall rule, toolaah-standby-forward, that allows those two ports only
# from the standby's tailnet address. Dipen runs it on the PC host; the factory and CI never do.
#
# Usage: bash ops/standby/tailnet-forward.sh --pc-ip <A> --standby-ip <B> [--dry-run] [--remove]
#   --pc-ip       the PC's own tailnet IPv4 address (listen address; never 0.0.0.0)
#   --standby-ip  the standby's tailnet IPv4 address (the only allowed remote address)
#   --dry-run     print the commands, one per line, and run nothing
#   --remove      delete the two portproxy entries and the firewall rule
# Both addresses must be one IPv4 address in 100.64.0.0/10. Run from WSL in a terminal started as
# Administrator: it calls Windows netsh.exe through WSL interop. Apply deletes first, so running it
# twice leaves one set of entries. It reads no environment variables and no secrets, and never
# calls tailscale. Steps: ops/standby/README.md (Tailnet forward on the PC).
# Exit 0 = ok; 1 = an add command failed; 2 = bad argument or netsh.exe not on PATH.
set -euo pipefail

# One { } group so bash parses the file once (re-reading it from /mnt/c after each command is slow).
{

readonly rule=toolaah-standby-forward
readonly ports=(8080 5432)
readonly usage="usage: bash tailnet-forward.sh --pc-ip <A> --standby-ip <B> [--dry-run] [--remove]"

die() {
  echo "error: $*" >&2
  exit 2
}

# tailnet_ip <flag> <value>: dies unless <value> is one dotted-quad IPv4 address in 100.64.0.0/10.
tailnet_ip() {
  local octet='(0|[1-9][0-9]{0,2})'
  [[ $2 =~ ^$octet\.$octet\.$octet\.$octet$ ]] || die "$1 must be one IPv4 address in 100.64.0.0/10, got ${2@Q}"
  local a=${BASH_REMATCH[1]} b=${BASH_REMATCH[2]} c=${BASH_REMATCH[3]} d=${BASH_REMATCH[4]}
  if ((a > 255 || b > 255 || c > 255 || d > 255 || a != 100 || b < 64 || b > 127)); then
    die "$1 must be one IPv4 address in 100.64.0.0/10, got ${2@Q}"
  fi
}

pc_ip=""
standby_ip=""
dry_run=0
remove=0
seen=" "
while [[ $# -gt 0 ]]; do
  [[ $seen != *" $1 "* ]] || die "$1 given more than once ($usage)"
  case $1 in
    --pc-ip | --standby-ip)
      [[ $# -ge 2 && -n $2 ]] || die "$1 needs a value ($usage)"
      seen+="$1 "
      case $1 in
        --pc-ip) pc_ip=$2 ;;
        --standby-ip) standby_ip=$2 ;;
      esac
      shift 2
      ;;
    --dry-run) seen+="$1 "; dry_run=1; shift ;;
    --remove) seen+="$1 "; remove=1; shift ;;
    *) die "unknown argument: ${1@Q} ($usage)" ;;
  esac
done
[[ -n $pc_ip ]] || die "--pc-ip is required ($usage)"
[[ -n $standby_ip ]] || die "--standby-ip is required ($usage)"
tailnet_ip --pc-ip "$pc_ip"
tailnet_ip --standby-ip "$standby_ip"
[[ $pc_ip != "$standby_ip" ]] || die "--pc-ip and --standby-ip must differ"

# The remove list; apply runs it first, then the adds.
deletes=()
for p in "${ports[@]}"; do
  deletes+=("netsh.exe interface portproxy delete v4tov4 listenaddress=$pc_ip listenport=$p")
done
deletes+=("netsh.exe advfirewall firewall delete rule name=$rule")
adds=()
for p in "${ports[@]}"; do
  adds+=("netsh.exe interface portproxy add v4tov4 listenaddress=$pc_ip listenport=$p connectaddress=127.0.0.1 connectport=$p")
done
adds+=("netsh.exe advfirewall firewall add rule name=$rule dir=in action=allow protocol=TCP localip=$pc_ip localport=8080,5432 remoteip=$standby_ip")
if [[ $remove -eq 1 ]]; then
  adds=()
fi

if [[ $dry_run -eq 1 ]]; then
  printf '%s\n' "${deletes[@]}" "${adds[@]}"
  exit 0
fi

command -v netsh.exe >/dev/null || die "tool not found on PATH: netsh.exe (run from WSL on the PC host)"

# The commands hold no spaces inside an argument, so each line splits into its argv.
for line in "${deletes[@]}"; do
  echo "$line"
  read -ra argv <<<"$line"
  "${argv[@]}" || echo "note: failed, ignored (already gone?): $line" >&2
done
for line in "${adds[@]}"; do
  echo "$line"
  read -ra argv <<<"$line"
  if ! "${argv[@]}"; then
    echo "error: command failed: $line" >&2
    exit 1
  fi
done
exit 0
}
