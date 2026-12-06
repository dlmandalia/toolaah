# toolaah go-live checklist

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01a (CR-077).
> Commands are the `packaging/scripts` ones; on Linux run `bash install.sh <command>` instead of
> `<command>.ps1`.

Tick each item on the day and note who did it and when.

| # | Item | How to check | Done by / time |
|---|---|---|---|
| 1 | **Install** finished | `install.ps1 --compose-file <compose.yaml>` ended with `next: ... start`, and every external credential it listed is in `secrets/` | |
| 2 | **First start** done | `start.ps1` exits without an error | |
| 3 | **Health check** passes | `status.ps1` shows `check_site.py: OK ...`, no `missing secret file` line, every service `running`, and ends with `status: running` | |
| 4 | **Backup taken** | `backup.ps1` printed `backup: <install dir>/backups/<time>`; write the path here | |
| 5 | **Rollback tested** | change one comment line in `site.toml`, run `rollback.ps1`, then `status.ps1`: the line is gone and every service is `running` again | |
| 6 | **Data restore** understood | the person on call has read `deploy/restore-drill/README.md` (U3.21); settings backups do not hold the database | |
| 7 | **Who to call** is written down | see below | |

## Who to call

**[PLACEHOLDER for Valmiki: name, phone and hours of the person to call on go-live day, and a
backup contact.]**

## Never on go-live day

- Do not run `uninstall.ps1 --purge-data`: it deletes the database volume.
- Do not install Docker Desktop or run the scripts as administrator; they do not need it.
