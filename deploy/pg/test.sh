#!/usr/bin/env bash
# CR-101 and CR-111 tests for deploy/pg/bind-check.sh: the real compose file, postgresql.conf and
# pg_hba.conf pass; each bad fixture fails with its reason; CRLF copies pass; usage errors exit 2.
# CR-111 effective-config cases: a listen_addresses or bind set through ${...} interpolation (the
# environment or a .env file), an override file or a YAML alias fails; the compose file's text
# alone hides each of them.
#
# Usage: bash deploy/pg/test.sh
# Needs the docker compose CLI; no Docker daemon, no network. Sets PG_ARGS only for the
# interpolation cases.
# Writes only to its own mktemp -d folders, which it removes on exit.
# Prints one PASS/FAIL line per test; exits non-zero if any test fails.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BC="$HERE/bind-check.sh"
FX="$HERE/test-fixtures"
COMPOSE="$ROOT/deploy/compose.yaml"
CONF="$HERE/postgresql.conf"
HBA="$HERE/pg_hba.conf"

TMPS=()
cleanup() { [[ ${#TMPS[@]} -gt 0 ]] && rm -rf "${TMPS[@]}"; }
trap cleanup EXIT
newtmp() { NEWTMP="$(mktemp -d)"; TMPS+=("$NEWTMP"); } # sets NEWTMP

failed=0
report() { # <name> <reasons...>
  local name=$1; shift
  if [[ $# -eq 0 ]]; then
    echo "PASS $name"
  else
    echo "FAIL $name: $*"
    failed=1
  fi
}

# Runs bind-check.sh with the given args from a fresh empty folder.
# Sets BC_CODE, BC_ERR and BC_DIR (the folder, for the zero-writes check).
run_bc() {
  newtmp; BC_DIR=$NEWTMP
  BC_ERR="$( (cd "$BC_DIR" && bash "$BC" "$@") 2>&1 >/dev/null)"
  BC_CODE=$?
}

# <name> <want code> <stderr substring or ""> <args...>
expect() {
  local name=$1 want=$2 reason=$3 errs=()
  shift 3
  run_bc "$@"
  [[ $BC_CODE -eq $want ]] || errs+=("exit $BC_CODE, want $want ($BC_ERR);")
  if [[ -z $reason ]]; then
    [[ -z $BC_ERR ]] || errs+=("unexpected stderr: $BC_ERR;")
  else
    [[ $BC_ERR == *"$reason"* ]] || errs+=("stderr does not name '$reason': $BC_ERR;")
  fi
  [[ -z "$(ls -A "$BC_DIR")" ]] || errs+=("wrote into its cwd;")
  report "$name" "${errs[@]}"
}

expect real_files_pass 0 "" "$COMPOSE" "$CONF" "$HBA"

newtmp
for f in "$COMPOSE" "$CONF" "$HBA"; do sed 's/$/\r/' "$f" >"$NEWTMP/${f##*/}"; done
expect crlf_copy_passes 0 "" "$NEWTMP/compose.yaml" "$NEWTMP/postgresql.conf" "$NEWTMP/pg_hba.conf"

# Each bad compose fixture with the real conf files.
expect compose_unbound_port 1 "compose-unbound-port.yaml:8: port 5432:5432 is not published on 127.0.0.1" \
  "$FX/compose-unbound-port.yaml" "$CONF" "$HBA"
expect compose_any_port 1 "compose-any-port.yaml:16: port 0.0.0.0:8080:8080 is not published on 127.0.0.1" \
  "$FX/compose-any-port.yaml" "$CONF" "$HBA"
expect compose_long_no_host_ip 1 "compose-long-no-host-ip.yaml:16: long-syntax port without host_ip: 127.0.0.1" \
  "$FX/compose-long-no-host-ip.yaml" "$CONF" "$HBA"
expect compose_no_subnet 1 "compose-no-subnet.yaml:-: no pinned subnet" \
  "$FX/compose-no-subnet.yaml" "$CONF" "$HBA"
expect compose_command_flow 1 "compose-command-flow.yaml:7: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-command-flow.yaml" "$CONF" "$HBA"
expect compose_command_block 1 "compose-command-block.yaml:17: command overrides listen_addresses in service toolaah-backup" \
  "$FX/compose-command-block.yaml" "$CONF" "$HBA"
expect compose_command_string 1 "compose-command-string.yaml:7: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-command-string.yaml" "$CONF" "$HBA"

# Effective config: each route hides the setting from the compose file's text.
export PG_ARGS='listen_addresses=*'
expect compose_env_interpolation 1 "compose-env-interpolation.yaml:effective: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-env-interpolation.yaml" "$CONF" "$HBA"
export PG_ARGS='--config'
expect compose_env_interpolation_harmless 0 "" "$FX/compose-env-interpolation.yaml" "$CONF" "$HBA"
unset PG_ARGS
expect compose_env_file 1 "compose-env-file/compose.yaml:effective: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-env-file/compose.yaml" "$CONF" "$HBA"
expect compose_override_command 1 "compose-override/compose.yaml:effective: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-override/compose.yaml" "$CONF" "$HBA"
expect compose_override_ports 1 "compose-override-ports/compose.yaml:effective: long-syntax port without host_ip: 127.0.0.1" \
  "$FX/compose-override-ports/compose.yaml" "$CONF" "$HBA"
expect compose_anchor_alias 1 "compose-anchor.yaml:effective: command overrides listen_addresses in service toolaah-postgres" \
  "$FX/compose-anchor.yaml" "$CONF" "$HBA"

# Each bad postgresql.conf fixture with the real compose file and pg_hba.conf.
expect listen_star 1 "postgresql-listen-star.conf:2: listen_addresses has *" \
  "$COMPOSE" "$FX/postgresql-listen-star.conf" "$HBA"
expect listen_any 1 "postgresql-listen-any.conf:2: listen_addresses has 0.0.0.0" \
  "$COMPOSE" "$FX/postgresql-listen-any.conf" "$HBA"
expect conf_include 1 "postgresql-include.conf:5: include directive is not allowed" \
  "$COMPOSE" "$FX/postgresql-include.conf" "$HBA"
expect conf_include_if_exists 1 "postgresql-include-if-exists.conf:4: include_if_exists directive is not allowed" \
  "$COMPOSE" "$FX/postgresql-include-if-exists.conf" "$HBA"
expect conf_include_dir 1 "postgresql-include-dir.conf:4: include_dir directive is not allowed" \
  "$COMPOSE" "$FX/postgresql-include-dir.conf" "$HBA"

# Each bad pg_hba.conf fixture with the real compose file and postgresql.conf.
expect hba_trust 1 "pg_hba-trust.conf:6: trust is not allowed" \
  "$COMPOSE" "$CONF" "$FX/pg_hba-trust.conf"
expect hba_rfc1918 1 "pg_hba-rfc1918.conf:6: address 10.0.0.0/8 is not the pinned subnet or 127.0.0.1/32" \
  "$COMPOSE" "$CONF" "$FX/pg_hba-rfc1918.conf"
expect hba_tailnet 1 "pg_hba-tailnet.conf:6: address 100.64.0.0/10 is not the pinned subnet or 127.0.0.1/32" \
  "$COMPOSE" "$CONF" "$FX/pg_hba-tailnet.conf"
expect hba_samenet 1 "pg_hba-samenet.conf:6: address samenet is not the pinned subnet or 127.0.0.1/32" \
  "$COMPOSE" "$CONF" "$FX/pg_hba-samenet.conf"
expect hba_md5 1 "pg_hba-md5.conf:6: host method md5 is not scram-sha-256" \
  "$COMPOSE" "$CONF" "$FX/pg_hba-md5.conf"

# Usage and unreadable input exit 2.
newtmp; missing="$NEWTMP/does-not-exist"
expect usage_no_args 2 usage
expect usage_two_args 2 usage "$COMPOSE" "$CONF"
expect usage_four_args 2 usage "$COMPOSE" "$CONF" "$HBA" "$HBA"
expect unreadable_file 2 "cannot read $missing" "$COMPOSE" "$CONF" "$missing"
expect directory_argument 2 "cannot read $NEWTMP" "$COMPOSE" "$NEWTMP" "$HBA"

# Without docker compose the check stops; it never falls back to the compose file's text.
newtmp; nodocker=$NEWTMP
for t in bash sed awk dirname ls mktemp; do ln -s "$(command -v "$t")" "$nodocker/$t"; done
PATH=$nodocker expect no_docker_compose 2 "docker compose is required" "$COMPOSE" "$CONF" "$HBA"
# A compose file docker compose rejects fails, even when its text passes.
newtmp; { cat "$COMPOSE"; echo 'not-a-compose-key: 1'; } >"$NEWTMP/compose.yaml"
expect compose_unrenderable 1 "$NEWTMP/compose.yaml:-: docker compose config cannot render it:" "$NEWTMP/compose.yaml" "$CONF" "$HBA"

exit "$failed"
