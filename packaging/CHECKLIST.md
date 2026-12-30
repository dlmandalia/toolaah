# toolaah go-live checklist (PC-only)

> DRAFT for the docs owner (Valmiki) to put into final wording. One page for go-live day on the
> production PC, after G7 and the G8 go. Commands are in `docs/pc-deploy/RUNBOOK.md`.

Tick each box on the day and note who did it and when. Stop at the first box that fails and
call (see "Who to call").

- There is no shadow or parallel-trial period: we are going live from day one (Dipen 05-12).
- WhatsApp sends stay OFF (`outbound_enabled = false`, `outbound_gate` CLOSED) until someone
  explicitly turns them on. This checklist never turns them on.
- Do not run anything with sudo or "Run as administrator" except the steps that say so.

## Before

- [ ] **G7 PASS** and the **G8 go** (Dipen, with the date) are recorded in `gates.md`.
- [ ] If G-PC still failed at G7, the quiet-host G-PC re-run is done and noted.
- [ ] Images built and pinned: `sudo bash ops/pc-deploy/build-images.sh`.
- [ ] Site initialised: `sudo bash ops/pc-deploy/init-site.sh`.
- [ ] Database migrated and settings seeded: `sudo bash ops/pc-deploy/migrate.sh`.
- [ ] AI sign-ins, by Dipen only: `codex login` and the Claude Code CLI, both into
      `ai-cli-home`. No key or token is printed or copied anywhere.
- [ ] The **read-only sheet export** is taken (`IMPORT.md`). The live sheet is only read;
      row 107 and the FAIL rows are not touched.
- [ ] Backup and restore test done (`ops/pc-backup/README.md`); backup name written here.

## During

- [ ] `sudo bash ops/pc-deploy/start.sh` and `sudo bash ops/pc-deploy/status.sh` say running,
      with `readyz: 200`.
- [ ] Import and reconcile, following `IMPORT.md`.
- [ ] Cut over: the bot sheet writes are switched off and toolaah is the only writer (FR-66).
      The bots are kept for switch-back (`ROLLBACK.md`).

## After

- [ ] No leftover test data: nothing named `toolaah-pkgtest-`, `toolaah-swback-test` or
      `toolaah-pclife-test` on the PC.
- [ ] Other software undisturbed: the sheet bots and Dipen's other services work as before.
- [ ] A first backup is taken and its name written here.

## Who to call

**[PLACEHOLDER for Valmiki: name, phone and hours of the person to call on go-live day, and a
backup contact.]**
