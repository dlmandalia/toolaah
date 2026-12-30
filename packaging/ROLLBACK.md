# Going back to the sheets (rollback)

> DRAFT for the docs owner (Valmiki) to put into final wording. Written for the PC-only stack
> (CR-206); the older Windows-service package (U4.01) is covered at the end. Commands are run
> in a Linux shell on the production PC, in the toolaah folder.

Use this when toolaah has to stop being the system of record and the sheets take over again.
The bots that wrote the sheets before go-live are kept for this (FR-66), and are only retired
once toolaah has run cleanly.

## Rules

- The live sheet is read-only for the factory. Only the original bot sheet writers write it.
- Nothing touches row 107 or any FAIL row, in either direction.
- Keep toolaah's data: nothing in this page deletes a database, a volume or a backup.
- `switch-back.sh` sends no WhatsApp message and does not touch the sheets or the bots.

## Going back to the sheets (PC-only)

1. Decide. Go back only when toolaah cannot be used for the day's work and cannot be fixed
   quickly. Dipen decides; nobody else starts a switch-back.
2. Tell the team to stop entering in toolaah, and wait until they confirm.
3. Run `sudo bash ops/pc-deploy/switch-back.sh`. It stops toolaah (`stop.sh`) and makes a
   checked copy of the database.
4. It ends with `switch-back: done; toolaah stopped; database volume ... archived as ...`. If
   it prints anything else, such as a refusal or `step ... failed`, stop here and call (step 9).
   Do not run other commands to "fix" it. A second run that says `already switched back`
   is fine: nothing changed.
5. Note where the data is: in the archive volume the line names (for example
   `toolaah_pgdata_switchback_20270105T093000Z`), with the original database volume kept as
   well. Nothing deleted.
6. Switch the bot sheet writers back on, as they ran before go-live (FR-66). From now on they
   are again the only writers of the live sheet.
7. Check that one new booking reaches the sheet through the bots.
8. Write the time, the reason and the archive volume name in `gates.md`.
9. Tell the people in "Who to call" in `CHECKLIST.md`, and the team, that the sheets are in
   use again.

## Coming back to toolaah later

The data is still in the original volume. When Dipen decides to come back, switch the bot
sheet writes off again (FR-66) and run `sudo bash ops/pc-deploy/start.sh`; `status.sh` must
say `readyz: 200`. Anything entered in the sheets in the meantime is brought in through
`IMPORT.md`. `rollback.sh` in `docs/pc-deploy/RUNBOOK.md` is not this: it only goes back to
the previous toolaah images.

## Windows-service package (U4.01)

Only for a PC that runs the older Windows-service package. Commands are run in the install
folder (`%LOCALAPPDATA%\toolaah`) as `powershell -ExecutionPolicy Bypass -File <script>`.

1. Take a last backup: `backup.ps1`. Write down the file it prints.
2. Stop toolaah: `stop.ps1`. `status.ps1` must say `STOPPED`.
3. Do steps 6 to 9 above.
4. Remove the service: `uninstall.ps1`. The `data`, `backups` and `secrets` folders stay, so
   a later re-install with `install.ps1` can use them. Never use `--purge-data` here.
