# Going back to the sheets (rollback)

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for U4.01; used by U4.02
> after G8. Commands are run in the install folder (`%LOCALAPPDATA%\toolaah`) as
> `powershell -ExecutionPolicy Bypass -File <script> <options>`.

Use this when toolaah has to stop being the system of record and the sheets take over again.
The bots that wrote the sheets before go-live are kept for shadow running and rollback
(FR-66), and are only retired once toolaah has run cleanly.

## Rules

- The live sheet is read-only for the factory. Only the original bot sheet writers write it.
- Do not touch row 107 or any FAIL row, in either direction.
- Keep toolaah's data: never use `--purge-data` during a rollback.

## Steps

1. Take a last backup: `backup.ps1`. Write down the file it prints.
2. Stop toolaah: `stop.ps1`. `status.ps1` must say `STOPPED`.
3. Switch the bot sheet writers back on, as they ran before go-live. From now on they are the
   only writers of the live sheet.
4. Check that one new booking reaches the sheet through the bots.
5. Remove the toolaah service: `uninstall.ps1`. This stops and deletes the Windows service,
   removes the program files and leaves no autostart entry. The `data`, `backups` and `secrets`
   folders stay, so a later re-install can use them.
6. Check: `Get-Service toolaah` says it cannot find the service, and the install folder holds
   only `data`, `backups` and `secrets`.
7. Write the time and the reason for the rollback in `gates.md`.

## Coming back to toolaah later

Re-install with `install.ps1` into the same folder: it keeps the kept passwords and data. Then
follow `CHECKLIST.md` from the service registration step.
