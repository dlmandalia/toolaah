# CR-101 defects (follow-ups outside this change)

CR-101 owns `deploy/compose.yaml`, `deploy/pg/**`, the install/README lines about the bind and
`evidence/CR-101/**`. These items are known and were left open on purpose.

| id | defect | effect | owner / next step |
|---|---|---|---|
| D1 | `evidence/U2.14/check.sh` still asserts the old rules: `listen_addresses = '*'`, ports with no bind address, and the RFC1918 and `100.64.0.0/10` hba ranges. It now disagrees with `deploy/compose.yaml` and `deploy/pg/*.conf`. Neither `factory/checks.sh` nor CI runs it. | Running it by hand reports failures on the new, correct files. | Follow-up: update it to the CR-101 rules (or call `deploy/pg/bind-check.sh`). Not edited here (out of scope). |
| D2 | No live `compose up` proves the `127.0.0.1` publish, the pinned `172.31.101.0/24` subnet with Postgres at `172.31.101.10`, or the source address the Docker port proxy uses for host-published traffic (assumed to be the compose gateway, inside the subnet). The `toolaah-*` image digests are placeholders (`evidence/U2.14/defects.md` D1). `docker compose -f deploy/compose.yaml --profile '*' config -q` exits 0 (`linux.log`). | The bind and the hba sources are checked statically only. | After U2.14 D1: `compose up`, then confirm `ss -ltn` shows `127.0.0.1:5432` and `127.0.0.1:8080` only, `psql -h 127.0.0.1` from the host connects, and a LAN address is refused. |
| D3 | The host-side tailnet forward for 8080 and 5432 (for example Tailscale serve to `127.0.0.1`) is documented (`deploy/pg/README.md`, `packaging/README-INSTALL.md`, `ops/standby/README.md`) but not set up. The VPS standby connects with `host=toolaah-pc port=5432`. | Until the forward exists, remote UI access and the standby's replication do not connect. With synchronous replication, writes wait for the standby (503) until then. | Ops: set up the PC forward from the tailnet to `127.0.0.1:8080` and `127.0.0.1:5432` before the standby goes live. |
