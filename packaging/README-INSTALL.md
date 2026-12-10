# Installing toolaah

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01a (CR-077).
> The steps and commands are checked by `ops/package/tests/test.sh`; keep 5 to 8 steps.

This guide installs toolaah on one Windows PC (through WSL2) or one Linux machine. It does not
need administrator rights, except where a step says so. The installer never installs Docker or
any other software for you: when something is missing, it stops and prints the exact command
to run.

## Steps

1. Check that you have what toolaah needs. On Windows: WSL2 with the Ubuntu distro, and Docker
   Engine installed inside Ubuntu. On Linux: Docker Engine with the compose plugin. Both need
   Python 3.11 or later with the `jsonschema` module. If anything is missing, the installer
   stops in step 2 and tells you the one command to run, then you run step 2 again.
2. Install. Open PowerShell in the `packaging\scripts` folder and run
   `powershell -ExecutionPolicy Bypass -File install.ps1 --compose-file <compose.yaml>`
   (on Linux: `bash install.sh install --compose-file <compose.yaml>`). Add `--dry-run` first
   if you want to see every action without changing anything. This makes the install folder
   (`~/toolaah` inside Linux/WSL), copies in the settings file and creates the passwords.
3. Place the outside credentials. The installer lists the files it could not create for you
   (for example `openai_key` and `smtp_password`). Copy each one into the `secrets` folder of
   the install folder. Only your user may read them.
4. Start toolaah with `start.ps1` (on Linux: `bash install.sh start`).
5. Check that it is healthy with `status.ps1` (on Linux: `bash install.sh status`). It shows
   the settings check, any missing credential files and every service. All services must say
   `running`.
6. Take a backup of the settings with `backup.ps1` (on Linux: `bash install.sh backup`). If a
   later settings change goes wrong, `rollback.ps1` puts back the newest backup and restarts.

## Reaching toolaah

toolaah publishes the UI/API (port 8080) and Postgres (port 5432) on `127.0.0.1` only. On the
PC, open `http://localhost:8080` (or `127.0.0.1`). From any other machine, use the tailnet
operator path: a host-side forward from the tailnet to `127.0.0.1` (for example Tailscale
serve). Never bind these ports to the LAN.
The forward script and its steps are in `ops/standby/README.md` (Tailnet forward on the PC).

## If something goes wrong

- `stop.ps1` stops toolaah. Your data stays.
- `uninstall.ps1` removes toolaah but keeps your data, the passwords and the backups. Only
  `uninstall.ps1 --purge-data`, typed in full, deletes the data as well.
- Settings backups do not include the database. To restore data, follow the restore drill:
  `deploy/restore-drill/README.md` (U3.21).

The full command and option reference is `packaging/scripts/README.md`.
