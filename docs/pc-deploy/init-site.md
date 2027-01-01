# PC-only site folder: secrets and site.toml (CR-206c)

`ops/pc-deploy/init-site.sh` creates the site folder for the PC-only install: the random secret
files the database and the WhatsApp bridge need, and a `single_node` `site.toml` with WhatsApp sends
off. It runs on the host with bash, GNU coreutils and `python3` (with `jsonschema`), and needs no
Docker.

## Command

```bash
sudo bash ops/pc-deploy/init-site.sh            # site folder deploy/site/pc-single of the checkout
bash ops/pc-deploy/init-site.sh --dir DIR       # any other folder, for example a test folder
```

The default `DIR` is `<repo>/deploy/site/pc-single`, the folder `deploy/compose.pc-only.yaml`
reads (`./site/pc-single/site.toml` and `./site/pc-single/secrets/<name>`; CR-214, #1000). Its
`secrets/` is git-ignored. Its `site.toml` is committed and already has the `[wa]` table, so it is
kept.

It prints one line per file, `secret created: secrets/<name>` or `secret kept: secrets/<name>`,
then `site.toml created: <path>` or `site.toml kept: <path>`, the checker's `OK <path>` and
`init-site: done, <n> created, <m> kept` (counting secrets).

## What it creates

| Path | Mode | Content |
|---|---|---|
| `DIR` | default of `mkdir -p` | the site folder, created if missing |
| `DIR/secrets/` | 700 | the five secret files below |
| `DIR/secrets/<name>` | 600 | one random value, 43 characters, no trailing newline |
| `DIR/site.toml` | 644 | the PC `single_node` site file with `[wa]`; it holds no secret |

The five secrets are `pg_superuser_password`, `pg_app_password`, `pg_mon_password`,
`pg_repl_password` and `core_bridge_token`. Each value is made as `New-ToolaahSecret` in
`packaging/windows/common.ps1` does it: 32 bytes from `/dev/urandom`, base64 with `=` removed, `+`
changed to `-` and `/` changed to `_`. That gives 43 characters from `A-Za-z0-9-_`, which need no
escaping in a pgpass file or a psql literal.

Each file is written to a mode-600 temp file inside `DIR/secrets` and linked into place without
overwriting, so it is never readable by others, and a failed or interrupted run leaves no temp file
and no partial secret. Values never appear on stdout, stderr, the command line, the environment or in
`site.toml`.

## Re-running

Safe to re-run. A secret file or `site.toml` that already exists is never rewritten, truncated,
renamed or chmodded; only missing ones are created. There is no `--force` and no rotation: to
replace a secret, delete its file by hand and re-run, knowing that the database roles keep their
old passwords (`migrate.sh` does not rotate them either).

After creating, the script checks that all five secrets are regular, non-empty, mode-600 files. If
an existing file fails, or `DIR/secrets` already exists with any group or other permission, the
script stops naming it and does not fix it: fix the file or folder by hand and re-run.

The script checks modes, not owners. `DIR` must not be writable by other users: anyone who can write
there could plant a `secrets/` folder or secret files the script would keep. Keep the checkout,
and so the default `deploy/site/pc-single`, writable only by the operator.

The secret files stay mode 600 and owned by whoever ran the script. The non-root `toolaah-core`
and `toolaah-wa-bridge` get their copies from the one-shot `toolaah-secrets-init` (see
[RUNBOOK.md](RUNBOOK.md#healthchecks-and-secrets-init)); never chmod or chown the host files for
them.

## site.toml

A new `site.toml` (for a `--dir` without one) is a copy of `deploy/site/pc-single/site.toml`
(CR-205), which has this table (CR-214; the script adds it only when the template has none, so
there is never a second one):

```toml
[wa]
core_url = "http://toolaah-core:8080"
token_file = "/run/secrets/core_bridge_token"
gowa_url = "http://toolaah-gowa:3000"
queue_dir = "/var/lib/toolaah/waqueue"
outbound_enabled = false
```

So it has `role = "primary"`, `site = "pc"`, `db.sync_mode = "single_node"`, no
`db.sync_standbys`, and the WhatsApp bridge in shadow mode (`outbound_enabled = false`, no sends).
Every secret appears only as a `/run/secrets/<name>` path. An existing `site.toml` is kept as it is.
Either way the script then runs `python3 -I -B deploy/site/common/check_site.py DIR/site.toml` and
stops if it fails, showing the checker's `FAIL` line.

## Next steps

- `DIR/secrets` is the `--secrets-dir` of `ops/pc-deploy/db-run.sh`, `upgrade.sh` and
  `rollback.sh` (default `deploy/site/pc-single/secrets`). On the running PC-only stack, migrate
  through `db-run.sh` (see [migrate.md](migrate.md)):

  ```bash
  sudo bash ops/pc-deploy/db-run.sh pc-deploy/migrate.sh
  ```

- The other primary secrets are not created by this script. Add `sheets_sa.json` and
  `smtp_password` (both needed by `toolaah-secrets-init` before core starts), and on a full site
  `openai_key`, `codex_auth.json` and `claude_credentials.json`, to `DIR/secrets` by hand, each
  mode 600, then check the set:

  ```bash
  python3 -I -B deploy/site/common/check_site.py deploy/site/pc-single/site.toml deploy/site/pc-single/secrets
  ```

## Exit codes

| Exit | Meaning |
|---|---|
| 0 | done (a re-run on a complete folder creates nothing) |
| 1 | another error: `python3` or a coreutils tool missing, a file could not be written |
| 2 | usage: unknown option, or `--dir` with no value |
| 3 | refused: `DIR/secrets` is not a directory or is open to group or others, or a secret file is not a regular, non-empty, mode-600 file; nothing is changed |
| 4 | `site.toml` failed `check_site.py` |

## Self-test

```bash
bash ops/pc-deploy/test-init-site.sh
```

It runs the script only with `--dir` under a `mktemp -d` folder (or with the default `--dir` in a
copy of the script laid out like the repo in that folder), needs no Docker, prints `PASS` or
`FAIL` per case and removes the folder at the end. The last runs are in `evidence/CR-206c/`.
