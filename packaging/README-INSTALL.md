# Installing toolaah on Windows

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01.
> `ops/package/test.sh` and `ops/package/test.ps1` check it; keep 5 to 8 steps.

This guide installs toolaah on one Windows PC from the file `toolaah-<version>-win-x64.zip`.
toolaah runs as a normal Windows service. The installer changes nothing outside its own folder
(`%LOCALAPPDATA%\toolaah`) apart from adding that one service.

Before you start: the database that toolaah uses must already be running at the address in
`site.toml` (normally `127.0.0.1:5432`). This package does not install it.

On the production PC, install only on go-live day, after the G8 go, with Dipen present. Follow
`CHECKLIST.md` that day; it includes these steps.

## Steps

1. Download `toolaah-<version>-win-x64.zip` and unzip it into a new folder, for example
   `Downloads\toolaah`.
2. Open PowerShell in that folder and run a trial first:
   `powershell -ExecutionPolicy Bypass -File install.ps1 --dry-run`. It lists every action and
   changes nothing. If it prints a `FAIL` line, fix what it says and run it again.
3. Install. Open PowerShell with "Run as administrator" (the only time you need this) in the same
   folder and run `powershell -ExecutionPolicy Bypass -File install.ps1`. If this PC only has the
   older Windows PowerShell, the installer first puts PowerShell 7 into its own folder by itself.
4. Start toolaah: in `%LOCALAPPDATA%\toolaah`, run
   `powershell -ExecutionPolicy Bypass -File start.ps1`. Then run `status.ps1` the same way: it
   must say `RUNNING` and `200`.
5. Open `http://localhost:8080` in the browser on this PC.
6. To stop toolaah, run `stop.ps1`. Your data stays. `start.ps1` starts it again.
7. To remove toolaah, run `uninstall.ps1`. It keeps your data, backups and passwords. Only
   `uninstall.ps1 --purge-data`, typed in full, deletes those as well.
8. For help, read `CHECKLIST.md` (go-live day) and `ROLLBACK.md` (going back to the sheets), or
   call the person named in `CHECKLIST.md`.

## Reaching toolaah

toolaah answers on this PC only: `http://localhost:8080` (the same as `127.0.0.1:8080`), and
it reaches its database on `127.0.0.1:5432`. Reaching toolaah from other machines over the
tailnet is a separate decision and is not part of this install. Never open these ports to the
LAN.

## Backups

`backup.ps1` saves `site.toml` and the `data` folder into `backups`. `restore.ps1 --backup
<file>` puts them back while toolaah is stopped. Both work only inside the install folder.
