# U2.15 defects (changes needed outside the owned paths)

U2.15 owns only `deploy/site/vps/**`, `ops/standby/**` and `evidence/U2.15/**`. These are needed
in files owned by other units and were not edited here.

## D1 compose `standby` profile mounts the PC files (U2.14, `deploy/compose.yaml`)

`toolaah-postgres` has `profiles: [primary, standby]` but always mounts `./site/pc/site.toml`,
`./pg/postgresql.conf` and `./pg/pg_hba.conf`, and its healthcheck passes `--role primary`. On the
VPS that starts a primary config. The standby needs its own service (or override) that mounts
`./site/vps/site.toml` at `/etc/toolaah/site.toml`, `./site/vps/postgresql.conf` at
`/etc/toolaah/pg/postgresql.conf`, `./site/vps/pg_hba.conf` at `/etc/toolaah/pg/pg_hba.conf`, and
uses `--role standby` in the healthcheck. Also, nothing passes
`-c config_file=/etc/toolaah/pg/postgresql.conf` to `postgres` (pg-init execs
`postgres -D <data-dir>` with no config path), so the mounted conf is not read on either role yet.

## D2 replication credential after the base backup (U1.101, `deploy/pg-init/toolaah-pg-init`)

pg-init runs `pg_basebackup ... -R` with `passfile=<tmp>/pgpass` and removes that temp dir right
after. `-R` writes `primary_conninfo` (with the removed passfile path) into
`postgresql.auto.conf`, which overrides `primary_conninfo` in `deploy/site/vps/postgresql.conf`.
After the base backup the walreceiver has no usable credential for `replicator`.
`deploy/site/vps/postgresql.conf` therefore carries no credential. Fix in pg-init: write a
persistent pgpass file (mode 600) from `/run/secrets/pg_repl_password`, or have a pgpass-format
secret under `/run/secrets/`, and reference it with `passfile=` in `primary_conninfo`.

## D3 `pg_mon_password` on the standby host (U1.102, `deploy/site/common/secret-files.toml`)

`ops/standby/check.sh` runs on the VPS and reads `db.mon_password_file`
(`/run/secrets/pg_mon_password`) to query `pg_stat_replication` on the primary as `toolaah_mon`.
The manifest lists `pg_mon_password` with `roles = ["primary"]` only, so `check_site.py` with a
secrets dir does not require it on a `standby` node. Add `standby` to its roles.
