# Self-install scripts (U4.01a)

`install.sh` installs, starts, stops, checks, backs up, rolls back and uninstalls one toolaah
compose project on Linux or WSL2. It is the only implementation. `install.ps1`, `start.ps1`,
`stop.ps1`, `status.ps1`, `backup.ps1`, `rollback.ps1` and `uninstall.ps1` are Windows
PowerShell 5.1 wrappers in the `ops/promote.ps1` style: each maps its own folder (`C:\...` or
`\\wsl.localhost\<distro>\...`) to the WSL path and runs
`wsl -d Ubuntu -e bash <that path>/install.sh <its command> @args`, passing the exit code
through. `-e` (`--exec`) runs bash directly, so the folder name and every argument reach
`install.sh` as typed; `wsl ... --` would re-parse them in the Linux shell. `install.ps1` first checks that `wsl.exe` and the `Ubuntu` distro exist and otherwise
prints the step (`wsl --install -d Ubuntu`, as administrator) and exits 3.

The digest-pinned compose file and the zip that ships these scripts are U4.01; the real install
is U4.02. The operator guide is `packaging/README-INSTALL.md` (draft), the go-live checklist
`packaging/GO-LIVE-CHECKLIST.md` (draft).

## Usage

```
install.sh <command> [options]
<command>.ps1 [options]                      (Windows; the command comes from the file name)
```

| command | what it does |
|---|---|
| `install` | preflight, then creates the install dir, copies the compose file to `compose.yaml` and the site config to `site.toml`, runs `check_site.py` on it, generates the machine secrets and lists the external secret files still to place. Does not start anything. |
| `start` | `docker compose -p <project> -f <dir>/compose.yaml --profile <site.toml role> up -d` |
| `stop` | `docker compose -p <project> -f <dir>/compose.yaml --profile '*' stop` (all profiles; without `--profile` compose skips every service that has one) |
| `status` | read-only: install dir, project, `check_site.py` result, names of missing secret files, `docker compose -p <project> ps -a`. Exit 0 only when the project has at least one container and all are running. |
| `backup` | copies `site.toml` and `compose.yaml` to a new `backups/<UTC YYYYmmddTHHMMSSZ>/` (`-1`, `-2`, ... when taken). No secrets, no volumes. |
| `rollback` | restores both files from the newest backup, then runs the `start` command. Never touches volumes. |
| `uninstall` | `docker compose -p <project> -f <dir>/compose.yaml --profile '*' down` (no `-v`, no `--rmi`; without the file, by project label) and removes everything in the install dir except `secrets/` and `backups/`. Prints what was kept and the purge command. |

| option | meaning |
|---|---|
| `--install-dir DIR` | install dir, default `$HOME/toolaah` |
| `--compose-file FILE` | `install` only, required |
| `--project NAME` | compose project, default `toolaah` |
| `--site-config FILE` | `install` only, default `templates/site.toml` |
| `--dry-run` | every command: prints each action as `DRY-RUN: ...` and changes nothing (read-only probes still run) |
| `--purge-data` | `uninstall` only: `down -v`, which removes the volumes labelled `com.docker.compose.project=<project>`, then removes the whole install dir |

Options match only when typed in full (`--purge`, `--purge-dat` and `--dry` are rejected) and
take their value as the next argument (`--opt=value` is rejected).

## Exit codes

| code | when |
|---|---|
| 0 | done (`status`: every container running) |
| 1 | a step failed: docker command, `check_site.py` on the installed file, secret mode check, or `status` not all running |
| 2 | usage error or unsafe target; nothing changed |
| 3 | `install` preflight failed (or `install.ps1` found no WSL/Ubuntu); nothing changed |
| 4 | not installed (`site.toml` or `compose.yaml` missing), or no backup to roll back to; nothing changed |

Failures print `install.sh: FAIL <reason>` and, where there is one, `fix: <step>` on stderr.

## Preflight (`install`)

In order, stopping at the first failure: `python3` 3.11+ and `jsonschema`; `docker` on PATH and
`docker info` (missing, permission denied and daemon down each print their own fix);
`docker compose`; no project `<project>` in `docker compose ls --all`; the install dir holds no
`site.toml`; the compose file and site config exist and `check_site.py` passes on the site
config; the ports `http.port` (8080 when absent) and the `db.url` port (5432 when absent) bind
on `127.0.0.1` and `0.0.0.0`. A taken port is named with its site.toml key.

## Install dir layout

```
<install dir>/            mode 700
  site.toml               copy of --site-config
  compose.yaml            copy of --compose-file
  secrets/                mode 700; generated files mode 600, external ones placed by hand
  backups/<timestamp>/    site.toml + compose.yaml
```

The generated secrets are `pg_app_password`, `pg_mon_password`, `pg_repl_password`,
`pg_superuser_password` and `core_bridge_token`, for the entries of
`deploy/site/common/secret-files.toml` whose `roles` include the site.toml `role`. Each holds 32
bytes of CSPRNG output as URL-safe text. An existing file is never overwritten, so a reinstall
after `uninstall` reuses the kept secrets and matches the kept data volume. The install dir must
be on the Linux filesystem: on `/mnt/<drive>` the mode check fails and prints that fix.

## Safety rules

- No elevation: no script asks for administrator or root rights or installs software. Where
  admin rights or a missing package are needed, the exact command is printed for the user and
  the script exits non-zero.
- Writes only inside the install dir; Docker only through `docker compose -p <project>`.
- Refused with exit 2 before any action, dry-run included: an install dir whose basename does
  not start with `toolaah`, an install dir that resolves to `/` or `$HOME`, and a `--project`
  not matching `^toolaah[a-z0-9_-]*$`.
- No secret value is printed, logged or passed as a process argument.
- Option values and site.toml are never evaluated or sourced; TOML is read with
  `python3 -I -B` and stdlib `tomllib`.
- Only `uninstall --purge-data` removes a volume. There is no database dump or restore here:
  for data restore see `deploy/restore-drill/README.md` (U3.21).
- Reads no env var except `HOME` for the default install dir.

The scripts assume the repo layout: `check_site.py` and `secret-files.toml` are found at
`../../deploy/site/common/` from this folder.

## Tests

```
bash ops/package/tests/test.sh
```

Needs Docker Engine with the compose plugin and the local `postgres:16` image. Each case uses a
throwaway project `toolaah-pkgtest-<random>-<case>` from `ops/package/tests/fixtures/compose.yaml.in`
and install dirs under one `mktemp -d /tmp/toolaah-pkgtest-*`; the run fails if anything is left.

From Windows PowerShell:

```
wsl -d Ubuntu -- bash -lc "cd ~/toolaah-wt/<id>; bash ops/package/tests/test.sh"
```
