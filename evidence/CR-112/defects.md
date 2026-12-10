# CR-112 defects and notes

CR-112 owns `evidence/U2.14/check.sh`, `evidence/U2.14/check_restart.ps1` and `evidence/CR-112/**`.
It brings `evidence/U2.14/check.sh` in line with the CR-101 bind rules (#693, PR #712).

## What changed in `evidence/U2.14/check.sh`

Three stale assertions were updated in place, and one check was added. No other check was removed,
loosened or reordered. The usage, the arguments and the exit codes are unchanged.

1. **Published ports (AT-NFR-11-a, compose model block).** `published()` now returns
   `(host_ip, target, published)`. `toolaah-postgres` must publish exactly `127.0.0.1` 5432:5432, and
   `toolaah-core` must publish exactly `127.0.0.1` `http.port`:`http.port`. Every other service must
   publish nothing. A missing `host_ip` or any other address (such as `0.0.0.0`) fails. The label
   now reads `published ports on 127.0.0.1: ...`.
2. **Pinned network (AT-NFR-11-a, new check).** `networks.default.ipam.config` must be exactly one
   entry with subnet `172.31.101.0/24`. `toolaah-postgres` must have `networks.default.ipv4_address`
   `172.31.101.10`. Label: `default network subnet 172.31.101.0/24, toolaah-postgres at 172.31.101.10`.
3. **`listen_addresses` (AT-NFR-8-a).** The expected value changed from `*` to
   `127.0.0.1,172.31.101.10`. The other durability settings are unchanged.
4. **pg_hba.conf (AT-NFR-8-a).** The RFC1918 and tailnet allow-list (`10.0.0.0/8`, `172.16.0.0/12`,
   `192.168.0.0/16`, `100.64.0.0/10`) is replaced. Each `host`/`hostssl` address must now equal
   `172.31.101.0/24` or `127.0.0.1/32`, compared as networks. Wider ranges (`10.0.0.0/8`) and
   narrower ones (`172.31.101.0/25`) both fail. The `scram-sha-256` host method, the `local`
   peer/scram rule, the toolaah role lists, the replication/replicator rules and the
   forbidden-method regex (`trust`, `md5`, ...) are unchanged. The comment and the label now name
   `172.31.101.0/24 and 127.0.0.1/32`.

## Why `deploy/pg/bind-check.sh` is not called

The issue allowed calling it instead of repeating the rules. It is not called, for two reasons:

- The same Python blocks also enforce things `bind-check.sh` does not check: the toolaah role lists
  on pg_hba lines, the `replication`/`replicator` pairing, and the other `postgresql.conf` durability
  settings (`synchronous_commit`, `wal_sync_method`, ...). Those checks have to stay, so a call
  would only duplicate the bind rules next to them.
- The compose model check reads Docker's normalized config (`docker compose config --format json`),
  so it sees the ports and the network as Compose resolves them. `bind-check.sh` reads
  `compose.yaml` as text with awk.

## `check_restart.ps1`

Not changed. It only runs the restart-check cases and has no port, `listen_addresses` or pg_hba
assertions.

## CR-101 D1

`evidence/CR-101/defects.md` D1 ("`evidence/U2.14/check.sh` still asserts the old rules") is
**closed** by this change. It is recorded here; the CR-101 file is not edited. The old
`evidence/U2.14/linux.log`, `windows.log`, `red.log` and `defects.md` stay unchanged as history.

## Evidence

`linux.log` and `windows.log` each show:

- (a) `bash evidence/U2.14/check.sh` on the real files: no FAIL line, exit 0 (the
  `SKIP AT-NFR-8-a role` line is expected without a superuser URL).
- Mutated throwaway `git archive` copies (temp directory, removed afterwards), each exit 1 with a FAIL on
  the expected line: (b) postgres published on `0.0.0.0:5432:5432`; (b2) core published as
  `8080:8080` with no host IP; (c) `listen_addresses = '*'`; (d) an added
  `host all toolaah_app 10.0.0.0/8 scram-sha-256` line; (d2) the hba subnet narrowed to
  `172.31.101.0/25`; (e) the `ipv4_address: 172.31.101.10` line removed.

The Windows run is PowerShell 5.1 on the Windows host calling `wsl bash` (WSL2 counts as the Windows
host, as in CR-101). Docker Desktop is not installed: `docker` is not on the Windows PATH, and
the Docker Engine (29.1.3) runs inside the WSL2 Ubuntu 24.04 distro. So the Windows run reaches the
same engine through `wsl`, and its results match the Linux run.

## Open follow-ups

None. A live `compose up` that proves the binds stays with CR-101 D2.
