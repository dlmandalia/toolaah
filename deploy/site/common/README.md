# deploy/site/common

Common site config and secret-file layout for toolaah (U1.102, M33). Rules:
`03-hld-deploy.md` §2 and `decisions/ADR-014-config-secrets-no-env.md`. No env
vars: config is one `site.toml` per node and secrets are host files.

## What is here

| file | what it is |
|---|---|
| `site.toml` | Common base `site.toml`, valid against `contracts/schemas/site.schema.json`. Shipped values: `role = "primary"`, `site = "pc"`, `db.sync_mode = "vps"`, the schema defaults for `db.pool`, `db.lock_timeout_ms`, `db.sync_standbys` and `limits`. |
| `secret-files.toml` | Manifest of the 10 secret files: name, host path, mount path, mode, roles that need it, service that uses it. |
| `check_site.py` | Checker for a `site.toml` and, optionally, a host `secrets/` dir. Python 3 stdlib (`tomllib`) + `jsonschema`. |
| `test.sh` | Tests for the above: `bash deploy/site/common/test.sh` from any directory. |
| `fixtures/` | One small `.toml` per rejection case (table below). |

## Making a site's own site.toml

`site.toml` has no include or merge. Each site (`deploy/site/pc/`, `deploy/site/vps/`)
keeps one complete file. `deploy/site/pc-single/` is the PC-only variant of `pc` with
`db.sync_mode = "single_node"` (no standby, CR-205); every other site stays `vps`:

1. Copy `deploy/site/common/site.toml` into the site folder.
2. Change only the lines marked `# SITE:`: `role` (`primary`, `standby` or `wa`),
   `site`, `tailnet.host` and the host in `db.url`. Never put a password in `db.url`.
3. Run the checker on the copy (below). The file is mounted read-only at
   `/etc/toolaah/site.toml` and passed to each binary with `--config`.

## Creating secrets/ on the host

Secrets never go in git, in an image or in an env var. On each host, in the site
folder:

```bash
mkdir -p secrets && chmod 700 secrets
# one file per secret-files.toml entry whose roles include this node's role:
#   primary: all 10; standby: pg_superuser_password, pg_repl_password; wa: core_bridge_token
printf '%s' '<value>' > secrets/pg_app_password   # type the value; never commit it
chmod 600 secrets/*
```

- Each file holds only the secret (no `KEY=value`), is non-empty and has mode `600`.
- `secrets/` is already ignored by the root `.gitignore` at any depth, so
  `git check-ignore secrets/pg_app_password` prints the path. Never force-add it.
- Compose mounts each file at `/run/secrets/<name>`; `site.toml` names that path
  in its `*_file` keys. Keep the folder on the Linux filesystem (WSL ext4), not
  `/mnt/c`, where file modes are not kept.

## Running the checker

```bash
python3 -I -B deploy/site/common/check_site.py <site.toml>                 # config only
python3 -I -B deploy/site/common/check_site.py <site.toml> <secrets-dir>   # + secret files
```

The role comes from the file's `role` key. The checker reads no env vars, writes
nothing and never prints a secret value or file content. Checks run in order and
stop at the first failure, which prints one `FAIL <code> <reason>` line to stderr.
Success prints `OK <site.toml>` and exits 0.

| exit | meaning | fixture / case |
|---|---|---|
| 0 | OK | `site.toml`, `fixtures/wa_full.toml` |
| 2 | usage error (wrong argument count) | no arguments; three arguments |
| 3 | input missing or unreadable (site.toml, schema, manifest, secrets dir) | missing site.toml path; missing secrets dir |
| 4 | TOML does not parse | `fixtures/bad_toml.toml` |
| 5 | env-style config: a key equal to or starting with `env` (any case, any depth), or a value with `${` or `$NAME` | `fixtures/env_table_key.toml`, `fixtures/env_file_key.toml`, `fixtures/dollar_brace_value.toml` |
| 6 | inline secret: a key containing `password`, `token`, `secret` or `key` not ending in `_file`, or a `*url` value with `user:pass@` | `fixtures/inline_db_password.toml`, `fixtures/password_in_url.toml`, `fixtures/wa_inline_token.toml` |
| 7 | schema violation (`site.schema.json`: unknown key, missing key, wrong value) | `fixtures/unknown_top_key.toml`, `fixtures/missing_sync_mode.toml`, `fixtures/wa_unknown_key.toml` |
| 8 | bad secret path: a `*_file` value not `/run/secrets/<name>`, or `<name>` not in `secret-files.toml` | `fixtures/password_file_outside_run_secrets.toml`, `fixtures/unknown_secret_name.toml`, `fixtures/wa_token_file_outside_run_secrets.toml` |
| 9 | a secret file the role needs is missing from `<secrets-dir>` | secrets dir without one file |
| 10 | a required secret file is empty (zero bytes or whitespace only) | secrets dir with an empty file |
| 11 | a required secret file's mode is not exactly `600` | secrets dir with a mode-644 file |

Checks 9 to 11 run only when `<secrets-dir>` is given; the required set is the
manifest entries whose `roles` include the file's `role`.

## [wa] (WhatsApp bridge)

The optional `[wa]` table (CR-209) configures the bridge's production entry
(`toolaah-wa-bridge` `dist/prod.js`). It has exactly five keys: `core_url`,
`token_file`, `gowa_url` and `queue_dir` (required, non-empty, no credentials in
the two URLs) and `outbound_enabled` (a boolean, default `false`). `token_file` is
`/run/secrets/core_bridge_token`. WhatsApp sends stay off (shadow mode) unless
`outbound_enabled = true`. Core validates the table and ignores it. No checked-in
site file has `[wa]` yet. Fixtures: `fixtures/wa_full.toml` (exit 0),
`fixtures/wa_inline_token.toml` (6), `fixtures/wa_unknown_key.toml` (7) and
`fixtures/wa_token_file_outside_run_secrets.toml` (8).

## pg_mon_password

The schema requires `db.mon_password_file` (role `toolaah_mon`), but the secret
list in `03-hld-deploy.md` §2 has no file for it. This folder adds
`pg_mon_password` (primary only, used by `toolaah-core` as `toolaah_mon`). A later
doc change must add a matching name to the `03-hld-deploy.md` §2 list.

## Not covered here

- `deploy/compose.yaml`, Compose `secrets:` wiring and the CI lint for
  `environment:` / `env_file:` keys: U2.14.
- `deploy/site/pc/` (U2.14) and `deploy/site/vps/` (U2.15), including
  `postgresql.conf`, `pg_hba.conf` and pg-init.
- Loading `SiteConfig` and reading secret files in Rust: U1.5, U2.03.
- Image-layer and `docker inspect` env scans, and the other deploy checks: G7.
