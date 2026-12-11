# toolaah go-live checklist

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01; U4.02 runs
> it on the production PC after G7 and the G8 go. Commands are the ones in the package folder
> or the install folder (`%LOCALAPPDATA%\toolaah`); run each as
> `powershell -ExecutionPolicy Bypass -File <script> <options>`.

Tick each item on the day and note who did it and when. Stop at the first item that fails.

| # | Item | How to check | Done by / time |
|---|---|---|---|
| 1 | **G7 PASS** recorded | the G7 audit (Agastya) and perf (Indrajit) results say PASS in `gates.md` | |
| 2 | **G8 go** given | Dipen's go, via Hanuman, is written in `gates.md` with the date | |
| 3 | **Quiet-host G-PC re-run** | if G-PC still failed at G7, re-run it on a quiet PC and note the result | |
| 4 | **G8 record** placed | in the unzipped package folder, create `G8-GO.txt` whose first line is `G8 GO <YYYY-MM-DD> <who gave the go>`. Without it, `install.ps1` refuses on the production PC | |
| 5 | **Trial run** clean | `install.ps1 --dry-run` ends with `dry run done, nothing was changed` and no `FAIL` line | |
| 6 | **Service registration**, the one admin step | with Dipen present, in PowerShell started with "Run as administrator" from Dipen's own Windows account (not another admin account), run `install.ps1`. It ends with `installed in ... as service toolaah (not started)`. No other step needs admin | |
| 7 | **AI sign-in: Codex** (Dipen only) | Dipen signs in once with `codex login`, using his ChatGPT subscription, into the `ai-cli-home` folder on the production PC. The factory and the installer never do this step | |
| 8 | **AI sign-in: Claude** (Dipen only) | Dipen signs in once to the Claude Code CLI with his subscription, into `ai-cli-home`. The factory and the installer never do this step | |
| 9 | **AI check** | both CLIs answer a trivial prompt (for example "reply OK"). No key or token is printed, copied into the package, `site.toml` or git. Only then do the AI paths count as ready | |
| 10 | **First start** | `start.ps1` says `RUNNING`; `status.ps1` says `RUNNING` and `200` | |
| 11 | **Backup and restore test** | `backup.ps1` prints `backup: <file>`; `stop.ps1`; `restore.ps1 --backup <file>`; `start.ps1`; `status.ps1` says `RUNNING` and `200`. Write the backup file name here. The database has its own backup and restore drill: `deploy/restore-drill/README.md` | |
| 12 | **Read-only import and reconcile** | follow `IMPORT.md`. The live sheet is only read; row 107 and the FAIL rows are not touched | |
| 13 | **No leftover test data** | no folder, file or service named `toolaah-pkgtest-*` on the PC (`Get-Service toolaah-pkgtest-*` shows nothing) | |
| 14 | **Other software undisturbed** | Dipen's other services, programs and sheets work as before the install | |
| 15 | **Cut over** | the bot sheet writes are switched off and toolaah is the only writer (FR-66). The bots stay for shadow and rollback (`ROLLBACK.md`) | |

## Who to call

**[PLACEHOLDER for Valmiki: name, phone and hours of the person to call on go-live day, and a
backup contact.]**

## Never on go-live day

- Do not run `uninstall.ps1 --purge-data`: it deletes the data, the backups and the passwords.
- Do not run any other script as administrator; only item 6 needs it.
- Do not write to the live sheet, and do not touch row 107 or the FAIL rows.
