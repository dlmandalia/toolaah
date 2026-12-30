# CR-206c evidence: PC-only site init (secrets and single_node site.toml)

Two runs of the same container-free self-test. All secret values are generated per run in a
`mktemp -d` folder and removed at the end; none is shown, and the script never runs against
`/etc/toolaah`.

- Linux: a stock `python:3.12-slim` container (Debian GNU/Linux 13 trixie, Python 3.12.16, GNU
  coreutils, `jsonschema` installed with pip) with the repo mounted read-only at `/repo`.
- Windows: the WSL2 host (Ubuntu 24.04.4 on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`,
  bash 5.2.21, Python 3.12.3, `jsonschema` 4.10.3). WSL2 counts as the Windows host, per the
  CR-205 and CR-206 precedent.

| Log | Command | What it proves |
|---|---|---|
| `test.log` | `docker run --rm -v "$PWD:/repo:ro" python:3.12-slim bash -c 'pip install -q jsonschema && cd /repo && bash ops/pc-deploy/test-init-site.sh'` | Linux: exit 0 and a `PASS` line for every case below, with no `FAIL` line. |
| `test-wsl2.log` | `bash ops/pc-deploy/test-init-site.sh` | The same on the WSL2 Windows host. |

## Cases in both logs

- `fresh_run`: exit 0; `secrets/` is mode 700 and holds exactly five regular files, each mode 600,
  43 bytes and matching `^[A-Za-z0-9_-]{43}$`; the summary is `init-site: done, 5 created, 0 kept`.
- `site_valid`: `site.toml` is mode 644 and `check_site.py` says `OK`; parsed with `tomllib` it has
  `db.sync_mode == "single_node"`, no `db.sync_standbys`, `wa.outbound_enabled is False`,
  `wa.token_file == "/run/secrets/core_bridge_token"`, and equals `deploy/site/pc-single/site.toml`
  plus the `[wa]` table.
- `rerun_noop`: a second run exits 0, every file has the same sha256 and mode, and the output says
  `kept` for all five secrets and for `site.toml`.
- `missing_recreated`: after one secret is deleted, only that file is created (mode 600, 43 bytes,
  a new value); the other four and `site.toml` are unchanged.
- `distinct_runs`: two fresh folders give ten different values.
- `existing_bad_mode_refused`: a pre-existing mode-644 secret makes the script exit non-zero naming
  the file; its mode and content are unchanged.
- `existing_site_kept`: a pre-existing different but valid `site.toml` is left byte-for-byte the
  same.
- `invalid_site_refused`: a pre-existing `site.toml` with `sync_mode = "bogus"` makes the script
  exit non-zero and shows the checker's `FAIL` reason.
- `bad_option`: `--bogus` and `--dir` with no value each exit 2 with a `usage:` line on stderr.
- `migrate_compatible`: the folder holds every file `migrate.sh --secrets-dir` reads, and no value
  has `:`, `\`, `'`, whitespace or a newline.
- `no_secret_in_output`: no generated value appears in any captured stdout or stderr of the runs
  above, or in `site.toml`.
