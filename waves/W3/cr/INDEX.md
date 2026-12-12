# W3 change requests (record)

U3.00 W3 integrator, 2026-12-12. This is a record only. It applies nothing:
no CR batch, no contract, manifest or code change. Each CR below was built
and merged by its own job; this file lists them.

Inclusion rule (the W2 rule, `waves/W2/cr/INDEX.md`): a CR counts as W3 when
it carries the `wave:3` label, changed a W3 unit's files, or merged during W3
(after the W2 integrator merge, PR #752 `427c4c87`, 2026-12-11 00:44 +0530),
whatever its merge date. A CR already in the `waves/W2/cr/INDEX.md` table is
listed here only when it carries `wave:3` or changed W3 files, and the row says
"also in W2". Sources, read at `origin/main` =
`ff8a1d705e6f18922b489e8f9715e0714d566bd3` (`ff8a1d70`):

```
ls -d factory/jobs/*-cr-* factory/jobs/*follow-up*   # main checkout; job.json fields issue, pr, stage (lead only)
gh issue list --label wave:3 --state all --json number,title,state,labels
gh pr list --state merged --limit 500 --json number,title,headRefName,mergedAt,mergeCommit   # titles/branches with CR- or follow-up
gh pr view <n> --json state,mergeCommit,headRefName,mergedAt,closingIssuesReferences
gh pr diff <n> --name-only     # files changed, matched to the owned_paths of the W3 units' meta blocks
git log --first-parent --merges --format='%h %s' 427c4c87^..origin/main   # merges during W3
```

"W3 unit or file changed" lists every W3 unit whose `owned_paths` (from its
```` ```meta ```` block; U4.01 included because its issue carries `wave:3`)
matches a file the PR changed. A `wave:3`-labelled CR that matches no W3 path
says so. Merge commit = GitHub's `mergeCommit`; "off first-parent; carried by
`<sha>`" has the meaning given in `waves/W3/queue.md`.

| CR id | issue | PR (or merge-train) | merge commit | W3 unit or file changed | what changed |
|---|---|---|---|---|---|
| CR-056 | #572 (`wave:3`) | #597 | `641d4040` | (label `wave:3`; no W3 unit path) | M26 toolaah-read: optional sqlx + `postgres` feature, ReportStore/ReportTx adapter for pending delivery (U3.31 / #405 blocker); W2 INDEX names it under "Not W2" |
| CR-072 | #618 (`wave:3`) | #629 | `7bab3603` | (label `wave:3`; no W3 unit path) | `toolaah_app` SELECT grants for `v_trade_position`, `party_contact`, `party_send_switch` (U3.31 / #405 blocker); W2 INDEX names it under "Not W2" |
| CR-073 | #619 (`wave:3`) | #662 | `6e39dfe5` | (label `wave:3`; no W3 unit path) | pending-delivery report route, actor resolver and WA report handler in core-bin (U2.54 defects b,c,d; U3.31); also in W2 |
| CR-077 | #650 (`wave:3`) | #656 (merge-train `factory/merge-train-20261207-011006`) | `cbcab7d0` | U4.01 (`packaging/**`, `ops/package/**`; 14 of 18 files) | U4.01a self-install scripts, backup/rollback and go-live docs; W2 INDEX names it under "Not W2" |
| CR-078 | #653 | #661 | `2dd30195` | U3.28 (`crates/toolaah-outbox/tests/raw_sql_constraints/**`), U3.30 (`crates/toolaah-outbox/tests/raw_sql_query_escalate/**`) | PostgreSQL integration tests opt-in for default CI; dedicated Ubuntu postgres:16 job (ruling-2218); also in W2 |
| CR-080 | #658 (`wave:3`) | #671 | `648d3cb7` | U4.01 (`packaging/scripts/install.sh`, `ops/package/tests/test.sh`) | CR-077 follow-up: `install.sh` newline-safe uninstall and control-character-free `--project` refusal; W2 INDEX names it under "Not W2" |
| CR-082 | #667 | #675 | `fac604f2` | U3.30 (`crates/toolaah-docs/tests/raw_sql_invoice/**`, 5 files) | DO-to-invoice link: one DO, one invoice, `invoice_bar` store, `do_id` stamp at pack (migration 0221); also in W2 |
| CR-089 | #681 | #701 | `4ed1bf29` (off first-parent; carried by `ac7b1ebc`) | U3.32 (`crates/toolaah-read/tests/delivery_net_g7/read.rs`) | pending-delivery report vs G7 tests (a16, g61_5) and the core-bin route 500; also in W2 |
| CR-090 | #682 | #705 | `709f8075` | U3.32 (`crates/toolaah-read/tests/delivery_net_g7/credit.rs`) | DB guard that rejects a settle stamp larger than the real short (G-61-12; U3.32 defect D2); also in W2 |
| CR-091 | #684 | #706 | `5712ef4b` (off first-parent; carried by `107b9200`) | U3.30 (`crates/toolaah-docs/tests/raw_sql_invoice/**`, 3 files) | `toolaah_app` grants on `do_number`, `note_number` and `settlement`; also in W2 |
| CR-098 | #690 (`wave:2`) | #753 | `63199774` | (merged during W3; no W3 unit path) | CI job runs every postgres-feature crate in require mode, plus the `skip_means_fail` lint; W2 INDEX lists it as not merged (it merged after that record) |
| CR-101 | #693 | #712 | `3660ad29` | U4.01 (`packaging/README-INSTALL.md`) | bind compose ports to 127.0.0.1, pin the compose subnet, scram-only `pg_hba`; also in W2 |
| CR-104 | #696 | #743 | `90b132b6` | U3.30 (`crates/toolaah-docs/tests/raw_sql_invoice/**`, 3 files) | block invoice replacement until the issued DO is reissued (ADR-031 §2); also in W2 |
| CR-111 | #735 (`wave:3`) | #747 | `d7611f65` | (label `wave:3`; no W3 unit path) | `bind-check.sh` rejects conf includes and command-line `listen_addresses`; also in W2 |
| CR-112 | #736 (`wave:3`) | #749 | `ffd390e3` | (label `wave:3`; no W3 unit path) | bring `evidence/U2.14/check.sh` in line with the CR-101 bind rules; also in W2 |
| CR-113 | #737 (`wave:3`) | #748 | `8b177183` | U4.01 (`packaging/README-INSTALL.md`) | tailnet forward script and runbook for the VPS standby (8080/5432); also in W2 |
| CR-114 | #738 (`wave:3`) | #745 | `68d3077c` | (label `wave:3`; no W3 unit path) | WA Idem over `msg_claim` (Postgres ClaimStore for `/wa/*`); also in W2 |
| CR-115 | #739 (`wave:3`) | #746 | `4d84795c` | (label `wave:3`; no W3 unit path) | Postgres `trade_reader` / `trade_events` seams; `/trades*` off the 3004 pin list; also in W2 |
| CR-116 | #740 (`wave:3`) | #751 | `88bcb7bf` | (label `wave:3`; no W3 unit path) | PostgreSQL InvoiceApi, `/v1/invoices` mount and HTTP invoice seed in the boot e2e; also in W2 |
| CR-117 | #741 (`wave:3`) | #744 (merge-train `factory/merge-train-20261210-124221`) | `e01c26f7` | (label `wave:3`; no W3 unit path) | `PgDb::writes()` accessor; PartyService and DocStore on the writes pool; also in W2 |
| CR-118 | #775 (`wave:3`) | #780 | `ff8a1d70` | (label `wave:3`; no W3 unit path: `crates/toolaah-core-bin/src/app.rs`, `crates/toolaah-core-bin/tests/app_config.rs`, `evidence/CR-118/**`) | core-bin `load_config` calls `config::load` and `secrets::load`; D-601 fixed for start-up steps 1-2 only (`evidence/CR-118/defects.md`) |

Rows are in CR-number order. CR-098 is the only PR other than U3/U4 units
on the first-parent line between `427c4c87` and `8366a31b` (the last
unit merge, U3.12d); CR-118 (PR #780, `ff8a1d70`) is the only merge after it.

Not merged (`wave:3`, open at `ff8a1d70`):
- CR-119 (#776, D-602: mount the M25 notes router, set the M38 slots), job
  `358-cr-119-d-602` `stage: build`, `pr: null`.
- CR-120 (#777, D-603: `POST /v1/test/clock` on core and bridge): no job.
- CR-121 (#778, D-604: HTTP read surface for silver peti count and allotted
  bars), job `359-cr-121-d-604` `stage: build`, `pr: null`.
- CR-122 (#779, D-602b: real M38 Postgres slots): no job.
- Follow-up CR-077 (#659, `wave:3`, no CR id), job `318-follow-up-cr-077`
  `stage: rejected` (intake REJECT 2026-12-07: "Every tracked file that
  describes the wrappers already says `-e`; there is nothing left for a pull
  request to change"); the issue stays open.

D-600 to D-604 are U3.22's findings (`evidence/U3.22/defects.md`); CR-118 to
CR-122 are their fix CRs. CR-118 merged (row above) and fixes D-601 for
start-up steps 1-2 only (`evidence/CR-118/defects.md` line 1).

Not W3 (left out): every other CR in `waves/W2/cr/INDEX.md`. Its files match
no W3 unit's `owned_paths` (checked with `gh pr diff --name-only` for all 102
merged CR / follow-up PRs), it carries no `wave:3` label, and it merged before
`427c4c87`.
