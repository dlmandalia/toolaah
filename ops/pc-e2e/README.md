# ops/pc-e2e: PC-only clean-state end-to-end proof (CR-210)

One driver, `run.sh`, boots the production PC-only stack (`deploy/compose.pc-only.yaml`:
`toolaah-postgres`, `toolaah-core`, `toolaah-wa-bridge`) from nothing as Compose project
`toolaah-pce2e`. It runs seven steps against that stack and records each one as `pass`, `fail` or
`not_run` in `evidence/CR-210/summary.json`. Issue #975; NFR-8, NFR-15.

| File | What it is |
|---|---|
| `run.sh` | the driver |
| `summary.py` | writes `summary.json` from the records `run.sh` collects |
| `test.sh` | self-test of the driver's preflight, flag check and summary shape; needs no Docker stack |

## Command

```bash
bash ops/pc-e2e/run.sh                     # Linux, from the repo root, on a clean tree
wsl bash ops/pc-e2e/run.sh                 # Windows, from the checkout folder (WSL2)
bash ops/pc-e2e/test.sh                    # self-test
```

`run.sh [--repo DIR] [--evidence-dir DIR]`. `--repo` is the checkout under test (default: the one
holding `run.sh`). `--evidence-dir` defaults to `<repo>/evidence/CR-210`. There is no project,
port or Compose-file option. Any other argument prints a `usage:` line and exits 2 before anything
starts. Run as the user who owns the checkout. It needs Docker with the Compose plugin and the
containerd image store (for `build-images.sh`), plus `curl`, `git`, `python3` 3.11+, `cargo`
and `npm`. No `psql` is needed on the host.

## What each step proves

| Step | What it runs | What it proves |
|---|---|---|
| `preflight` | checks the ten scripts, `deploy/compose.pc-only.yaml`, `toolaah-gowa-stub/`, the tools, that `toolaah-pce2e` has 0 containers and 0 volumes, that subnet `172.31.101.0/24` is free and that `127.0.0.1:18080` is free | the run starts from a clean state with every dependency present; on a failure it names each missing item and starts nothing |
| `boot` | `init-site.sh --dir`, then `build-images.sh`, then `start.sh --pin --project --state-dir`, with `migrate.sh` and `seed-settings.sh` (on a copy of `seed.example.json`) run while `start.sh` waits for ready | a fresh volume boots. Core's exit code is recorded and is not 4. `/readyz` is 200. `site.toml` has `db.sync_mode = "single_node"`. Every latest `ai.chain.*` setting is `[]`. No setting or `site.toml` key turns on v061 netting, v042 booking posts or v048 `query_escalate`. The core log has 0 `(unset)` and 0 `prod needs a real impl` lines |
| `ui` | `GET /`, each `/assets/*.js` and `*.css` it names, `/v1/dashboard?limit=200`, `/v1/status`, `/v1/pending`, `/v1/events` | the real UI (not the skeleton) and its assets are served by core, and the reads behind the Overview screen return 200 JSON |
| `import` | `ops/sheet/dry-run.sh`, then `ops/sheet/import.sh` twice, on the CR-208 fixtures, through a temp `site = "test"` config as `toolaah_app` | the dry run commits nothing and changes no count. Apply 1 commits, reconciles and loads 3 parties, 3 contacts, 2 vaults and 3 trades, each trade readable at `/v1/trades/{id}`. Apply 2 creates 0 rows and changes no count |
| `wa_shadow` | `toolaah-gowa-stub` as `toolaah-gowa:3000`, `POST /test/reset`, then the booking `10 peti Example A` from the fixture contact `919800000001@s.whatsapp.net` in the LKS Bullion group | in the default shadow mode the booking is saved as a trade for party `EXA`, and `GET /test/sends` is `[]` |
| `wa_outbound` | `outbound_enabled = true` in the temp `site.toml`, a restart of the bridge only, a reset, then a second booking, `5 peti Example A`, with a new message id | the second trade is saved, and the stub records exactly one 👀 reaction and one reply for it, and nothing else. Latest `outbound_gate` is `CLOSED`, and no party-gated outbox row is `CLAIMED` or `DONE`. `booking_post` and `query_escalate` counts and states are recorded |
| `backup_restore` | `ops/pc-backup/backup.sh` on the running stack; a fresh `postgres:16` in the project; `migrate.sh` (for the roles) and `ops/pc-backup/restore.sh --target-db toolaah_restore` on it | every `public` table's `count(*)` and `ledger_head` (`last_seq`, `last_hash` hex) are equal in source and restore |
| `restart` | `stop.sh` (never `-v`), then `start.sh`, then `/readyz` | every table count, the ledger head and md5s of the imported and WhatsApp rows are identical before and after |
| `teardown` | removes every container, network and volume with the `toolaah-pce2e` label, then the work dir | 0 containers and 0 volumes of `toolaah-pce2e` are left |

The driver stops at the first failed step, names it and the reason on stderr and in
`summary.json`, and records the later steps as `not_run`. Teardown, the secret grep and the
`summary.json` write run from the `EXIT` trap, so they also happen after a failure, `INT` or
`TERM`. No step is skipped, retried until it passes, mocked or loosened.

## How the merged scripts are called

- The scripts are called exactly as merged, with their own flags (see
  `docs/pc-deploy/RUNBOOK.md`, `docs/pc-deploy/init-site.md`, `docs/pc-deploy/migrate.md`,
  `ops/pc-backup/README.md` and `evidence/CR-208/README.md`). None is copied, changed or replaced,
  and no `docker compose` call stands in for one.
- They run from a throwaway `git clone --shared` of the commit under test, inside a `mktemp -d`
  work dir. There are two reasons. `build-images.sh` rewrites `ops/pc-deploy/pin/images.lock` and
  the `image:` lines of `deploy/compose.pc-only.yaml`. And the Compose file reads `site.toml` and
  `secrets/` from `./site/pc-single` next to itself, so in the clone that folder is a symlink to
  the `init-site.sh --dir` output in the work dir. The checkout itself is only written to under
  the evidence dir.
- `init-site.sh` does not make `sheets_sa.json` or `smtp_password`, but the Compose file mounts
  them. The driver writes synthetic ones (mode 600; `sheets_sa.json` is `{}`), as
  `docs/pc-deploy/init-site.md` tells the operator to do by hand. `features.sheet` is disabled by
  the seed.
- `migrate.sh`, `seed-settings.sh`, `backup.sh` and `restore.sh` run in a throwaway container
  made from the running `toolaah-postgres` image, on the project network, as the calling user,
  with `--host <db container> --port 5432`. This is the runner of `db_run` in
  `ops/pc-deploy/upgrade.sh`. The driver's own read-only checks use `psql` as `postgres` over the
  container's local socket.
- The importer runs from the checkout (`cargo run`). Its config uses `site = "test"`, so the
  operator's production confirm flag is never needed or passed. It reaches the database through
  a TCP forward in a project container (node, from the bridge image) on a free loopback port,
  because the Compose file publishes no database port.
- The bookings follow the merged core, not the `ops/smoke/wa-live.sh` default. Core sends every
  direct-message text to the pending-delivery report (`wire/wa.rs`), so a booking from
  `919800000001@s.whatsapp.net` in its own chat is answered with the report help and saves
  nothing. Bookings are taken only in the LKS Bullion group, which is `fr60_bullion_jid` of
  `seed.example.json` (the synthetic all-zero JID), and the party comes from the text through
  `party_alias` (`wire/apply_deal.rs`). `b 10 kg 7500` is not a code-path booking there either. So
  the sender is still the fixture contact of `EXA`, the chat is that group, and the texts are
  `10 peti Example A` and `5 peti Example A` (alias `Example A` of the fixture). The second has
  another quantity, so core's duplicate guard does not take it for the first.
- For a saved code-path booking, core acknowledges with a 👍 reaction (FR-110), not a text. In
  `wa_outbound`, "one reply" therefore means one acknowledgement for the message: a text with
  `reply_message_id` set to it, or a reaction to it other than 👀. The step log shows the full
  `/test/sends` body, so the kind that arrived is on record.
- Until `seed-settings.sh` has run, core exits 4 naming its `(unset)` slots, and its restart
  policy starts it again. The `boot` step records the restart count and the `(unset)` lines of
  all runs. It asserts 0 `(unset)` and 0 `prod needs a real impl` lines in the log of the run that
  is up (`docker logs --since <State.StartedAt>`), and that this run's exit code is not 4.
- The issue's boot order is init-site, build, start, migrate, seed. `start.sh` waits for
  `/readyz`, and core needs the migrated and seeded database for that. So `start.sh` runs in the
  background, `migrate.sh` and `seed-settings.sh` run once `toolaah-postgres` accepts connections,
  and `start.sh` must then exit 0 within its `--ready-timeout` of 300 s.

## Isolation rules

- Every container, network and volume the run creates is in project `toolaah-pce2e` or carries
  its label (`com.docker.compose.project=toolaah-pce2e`): the stack, the DB runners, the importer
  forward, the stub and the restore target. Teardown removes only what carries that label.
- The site folder, all secrets, the state folder and the backups are in a fresh `mktemp -d`,
  removed at the end.
- Host ports are on `127.0.0.1` only. The importer forward and the stub get free ports chosen at
  run time. `18080` is the core port `deploy/compose.pc-only.yaml` publishes (it is not a
  `start.sh` option), so preflight checks that it is free. Ports 5432, 8080 and 55432 are refused.
- It never uses the test Compose file, `deploy/compose.yaml` or the test build of core. It never
  names, stops or inspects `toolaah-test`, `toolaah-rsc-pg`, `rakazo*`, `bullion*` or `wa-vm`.
  A deny-list guard in `run.sh` checks every name and port first. `run.log` lists the other
  stacks' container names (`docker ps --format '{{.Names}}'`) before and after, and
  `summary.json` records whether the two lists match.
- WhatsApp goes only to `toolaah-gowa-stub`, built with plain `docker build`. There is no real
  GOWA, no real WhatsApp and no live sheet. The data is synthetic only: the CR-208 `Example …`
  fixtures, `9198000000xx` numbers and the all-zero JIDs of `seed.example.json`.

## Exit codes

| Exit | Meaning |
|---|---|
| 0 | every step passed and the secret grep found nothing |
| 1 | a step failed (named on stderr and in `summary.json`), or the secret grep found a secret |
| 2 | usage: an unknown argument (there is no project, port or Compose-file override), or the deny-list guard refused a name or port |
| 3 | preflight failed: a dependency is missing or the state is not clean; nothing was started |
| 130 / 143 | interrupted by `INT` / `TERM`; teardown and `summary.json` still ran |

## Evidence

Everything goes to `evidence/CR-210/` (or `--evidence-dir`). Each run replaces the previous
run's files.

| Path | Content |
|---|---|
| `run.log` | full stdout and stderr of the run |
| `steps/NN-<step>.log` | one log per step that ran, with every command, its exit code and the checked values |
| `containers/*.log` | the core, bridge, postgres, stub, forward and restore-target container logs, taken before teardown |
| `import/{dry-run,apply-1,apply-2}.{md,json}` | the six importer reports |
| `summary.json` | the result (shape below) |

`summary.json` has `unit`, `project`, `commit` (`sha`, `clean`), `date` and `os`. `steps` holds
`preflight`, `boot`, `ui`, `import`, `wa_shadow`, `wa_outbound`, `backup_restore`, `restart` and
`teardown` in that order, each with `result`, the step's `log`, and a `reason` on failure. Then
`core_exit` (an exit code, `running`, or a Docker state such as `created`), `boot`, `ui`,
`import` (row counts around each importer run), `wa` (stub sends, gate, outbox), `backup_restore`
(both sides' counts and ledger heads), `restart` (both snapshots), `teardown` (leftover counts),
`other_containers` and `secret_grep`. Read the step results with:

```bash
python3 -I -c "import json;print({k:v['result'] for k,v in json.load(open('evidence/CR-210/summary.json'))['steps'].items()})"
```

The secret grep: before the work dir is removed, every generated secret file is used as a
fixed-string pattern file (`grep -rlF -f <file>`, so no value is ever on a command line) against
every file in the evidence dir. `summary.json` records how many secrets were checked and how many
files matched. A match makes the exit code 1.

## Dependencies

#984 (`ops/pc-backup/`), #992 (`build-images.sh`, `ops/pc-deploy/pin/`,
`deploy/compose.pc-only.yaml`), #993 (`init-site.sh`), #994 (`start.sh`, `stop.sh`), CR-207 (the
UI served by core), CR-208 (`ops/sheet/`, the importer and its fixtures), CR-209 (the production
`toolaah-wa-bridge`), CR-211 and CR-212 (production core boot without exit 4).
