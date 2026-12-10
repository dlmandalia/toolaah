# deploy/pg (U2.14, M33, CR-101, CR-111)

PostgreSQL config for the `toolaah-postgres` service in `deploy/compose.yaml`, and
`bind-check.sh`, which checks that Postgres and the published ports stay off the LAN
(CR-101, Agastya S-01).

## Files

| file | what it is for |
|---|---|
| `postgresql.conf` | Mounted read-only at `/etc/toolaah/pg/postgresql.conf` for pg-init. Sets `listen_addresses = '127.0.0.1,172.31.101.10'`: loopback inside the container, plus the compose-network address that services use. No IPv6 listen. |
| `pg_hba.conf` | Mounted read-only at `/etc/toolaah/pg/pg_hba.conf`. `local all postgres peer`, and `scram-sha-256` for everything else. Host rules allow only the app roles and `replication replicator` from `172.31.101.0/24` and `127.0.0.1/32`. No `trust`. |
| `bind-check.sh` | Static check of `deploy/compose.yaml`, `postgresql.conf` and `pg_hba.conf` together. |
| `test.sh`, `test-fixtures/` | Tests for `bind-check.sh`: the real files, a CRLF copy, one bad fixture per rule, settings hidden by interpolation, an override file or an alias, and usage errors. |

## Pinned subnet and Postgres address

`deploy/compose.yaml` pins the default network to `172.31.101.0/24` and gives
`toolaah-postgres` the fixed address `172.31.101.10`. The same pair appears in
`compose.yaml` (subnet and `ipv4_address`), `postgresql.conf` (`listen_addresses`) and
`pg_hba.conf` (host rules). Change them together in all three files. `bind-check.sh` reads the
pair from `compose.yaml`, so it fails when the other two files disagree.

## Access rule

Postgres (5432) and core (8080) are published on `127.0.0.1` only. Remote access, including the
VPS standby's `host=toolaah-pc port=5432`, goes through the tailnet operator path: a host-side
forward from the tailnet to `127.0.0.1` (for example Tailscale serve), set up outside Compose.
Never a LAN bind.

## Check

    bash deploy/pg/bind-check.sh deploy/compose.yaml deploy/pg/postgresql.conf deploy/pg/pg_hba.conf

Bash, awk, sed and the `docker compose` CLI (no Docker daemon); no file written. The compose rules
run on the effective config: `docker compose config` with every profile, plus any
`compose.override.yaml`/`.yml` or `docker-compose.override.yaml`/`.yml` beside the compose file. So
a setting that comes from `${...}` interpolation (the environment or a `.env` file), an override
file or a YAML anchor/alias is checked as Compose would run it. The rules also run on the compose
file's text, for line numbers. Without `docker compose` the check exits 2; it never checks the text
alone. A trailing `\r` and `#` comments are ignored. Exit 0 clean; 1 with `<file>:<line>: <reason>`
lines on stderr (`-` for the line when something is missing, `effective` when only the effective
config shows it); 2 on usage, unreadable input or no `docker compose`. It fails when:

- `docker compose config` cannot render the compose file;
- a short-syntax port does not start with `127.0.0.1:`, or a long-syntax port entry has no
  `host_ip: 127.0.0.1`;
- no subnet is pinned, the subnet is not a private `/24`, or the `toolaah-postgres`
  `ipv4_address` is missing or outside it;
- `listen_addresses` is missing or holds anything but `127.0.0.1` and that address (`*`,
  `0.0.0.0`, `::` and `localhost` included);
- `postgresql.conf` has an `include`, `include_if_exists` or `include_dir` directive;
- any service `command:` in the compose file sets `listen_addresses` (or `listen-addresses`), in
  any form: a string, a flow or block list, or a block scalar;
- any `pg_hba.conf` rule uses `trust`;
- a `host`, `hostssl`, `hostnossl` or `hostgssenc` rule uses a method other than
  `scram-sha-256`, or an address other than the pinned subnet or `127.0.0.1/32`;
- a `local` rule uses a method other than `scram-sha-256`, or `peer` for a user other than
  `postgres`;
- a `pg_hba.conf` rule has any other type (for example `include`).

## Tests

    bash deploy/pg/test.sh

One `PASS`/`FAIL` line per test; exits non-zero on any failure. Needs `docker compose`, no daemon.
