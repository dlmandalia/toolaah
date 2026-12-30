# CR-205 evidence: PC-only `db.sync_mode = "single_node"`

Runs on the WSL2 host (Ubuntu 24.04 on Windows; WSL2 counts as the Windows host), with the
`compose.test.yml --profile db` pair up (primary on 127.0.0.1:55432 with a live sync standby
`vps`). The DB password comes from the git-ignored `tests/.secrets/` and is not shown.

| Log | Command | What it proves |
|---|---|---|
| `tests.log` | `cargo test -p toolaah-db --test db`; `cargo test -p toolaah-core-bin --test config --test app_config --test workers --test single_node`; `cargo test -p toolaah-settings --test site_config` | (a) and (b) below, plus the config cases. 0 `SKIP` lines: every DB test ran. |
| `pg-init.log` | `bash deploy/pg-init/test.sh` | `PASS CR-205-single_node`: a primary gets `-D <data> -c synchronous_standby_names=`, a standby gets no `-c`, and neither argv has `synchronous_commit`, `fsync` or `full_page_writes`. Exit 15 names `want vps, async or single_node`. The existing `vps`, `async`, 13, 14 and 15 cases still pass. |
| `check_site.log` | `python3 -I -B deploy/site/common/check_site.py ...` | `deploy/site/pc-single/site.toml` is `OK` (exit 0), `missing_sync_mode.toml` still exits 7, the site has only `/run/secrets/` paths and no `env` / `${`, and the schema enum has `single_node` with `sync_mode` still required. |

## (a) `single_node` boots, is ready and writes with zero standbys

- `single_node::cr_205_single_node_boot_is_ready`: a `FakeConnector` boot (no standby rows) with
  `sync_mode = SingleNode`, `standbys_needed = 0`. The registered `ack_gate` fills the ack slot by
  itself and `GET /v1/readyz` is 200.
- `single_node::pg::cr_205_pg_write_single_node_and_vps_without_standby` (first half): a real
  `PgDb` probing `not_a_standby` (no standby in sync). `PATCH /v1/settings/payable-wording`, which
  runs in `Db::tx()` through the M04 `SettingsStore`, is 2xx and writes one `setting` row.
- `db::cr_205_single_node_skips_quorum`: `standbys_needed = 0` with `not_a_standby` commits a row
  and `quorum_probe()` is `Ok`.
- `workers::cr_205_single_node_gate`: `SingleNode.needed() == Some(0)`; a gate with no rows is
  fresh and `wait(lsn)` is `Ok`.

## (b) `vps` with no standby still fails closed (503 / 3001, no fallback)

- `single_node::cr_205_vps_without_standby_is_not_ready`: same boot with `Vps`, `standbys_needed = 1`;
  the ack slot stays empty and `/v1/readyz` is 503 `"code_num":3001`.
- `single_node::pg::...` (second half): the same write with `vps` is 503 `"code_num":3001` and
  writes no row.
- `db::cr_205_single_node_skips_quorum` (second half): `standbys_needed = 1` is `QUORUM_LOST`
  before BEGIN with no row written; `db::at_nfr_8_a` and `db::db_errors_typed_zero_writes` pass
  unchanged.
- `workers::cr_205_single_node_gate`: a `Vps` gate with no rows is not fresh and `wait` is 3001.

## Config cases

- `config::core_bin_config_secrets_smoke` mode loop: `"single_node"` parses to `SyncMode::SingleNode`; `async`,
  `vps`, `any1`, `any2` still parse.
- `app_config::single_node_needs_no_standby`: `single_node` gives `standbys_needed == 0` and
  `sync_mode == SingleNode`; `vps` gives 1. `async_needs_no_standby` and
  `any1_and_any2_are_reserved` (`db.sync_mode: reserved`, exit 2) pass unchanged.
- `site_config::valid::site_config_accepts_each_role_and_sync_mode` includes `single_node`.

`POST /v1/parties` is not the write used for (a)/(b): `PgPartyService` writes on the writes pool
without `Db::tx()` (CR-117), so it never runs the quorum pre-check in either mode.
