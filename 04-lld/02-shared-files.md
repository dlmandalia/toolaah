# LLD W2+W3: shared files, owners, extension rules (G4) v0.1, 27-11-26
Nila. Sources: 03-hld-waves §3-4, 03-hld-modules §1, 03-hld-test §1-2, factory-pack (CODEOWNERS), builder.md, ADR-012/014/019, Lakshmana job 27 Nov 07:18. Unit ids: `02-layout-w2w3.md`. Goal: 50-100 agents, zero same-file edits.

## 1 Shared-file register
|file / dir|single owner|how others extend (no conflict)|
|---|---|---|
|root `Cargo.toml`, `Cargo.lock`|M00 (Lakshmana+Dipen CODEOWNERS)|W2/W3 add no crate and no dep (dev-deps `criterion`, `dhat`, `async-trait` are in the W0 lock via U0.9, m5/m4). U0.9 listed `tests/e2e` as a workspace member (Lakshmana ruling 27 Nov). A new binary goes in `crates/<c>/src/bin/<name>.rs` (auto-discovered). A new dep = CR-nnn, batched by M00 (03-hld-waves §3.4). `ops/model-check/` is its own workspace, listed in root `exclude` (U0.9; ASSUME A16).|
|crate `Cargo.toml` (per crate)|that crate's module|Only the unit listed in 02-layout may add `[[bench]]`/`[[bin]]` sections. No `[dependencies]` change without CR.|
|`crates/<m>/src/pg/**`|U2.00a-j (one per module)|`postgres` feature + sqlx dep by U2.00p; `lib.rs` is a registry, nobody edits it|
|crate `lib.rs` / `main.rs` mod lists, every `mod.rs` stub|U0.9 scaffold (W0), then CODEOWNED|W2 adds files only under its own paths. core-bin `wire/`, `workers/` registries are generated (row below), so no unit edits a `mod.rs`.|
|`contracts/openapi/**`, `schemas/**`, `ports/`, `types/`, `clock/`, `fixtures/`, `hot-paths.toml`, `site.schema.json`|M00|CR-nnn, additive only (`contracts-v1.x`). Hot-path contracts: no CR batch; Indrajit + Lakshmana sign-off (03-hld-test §1).|
|`contracts/sql/NNNN_*.sql`|M00|Never edit a merged file. New migration = new file in the owner's number block (§3). Additive only (new table/index/view/column with default).|
|`contracts/errors.toml` + 00-error-codes.md|M00|No new code in W2. W3: CR with the next free number in the class (1007, 2009, 3007; 9xxx reserved). Today 21 codes.|
|generated: `crates/toolaah-api/src/gen/`, `toolaah-ui/src/api/gen/`, `toolaah-wa-bridge/src/gen/`|M00 codegen (U0.10)|Never hand-edit. Regenerated only by the M00 integration PR after a CR; CI diff check.|
|`crates/toolaah-api/src/router.rs`|M25 (W1)|Lists all 13 core resource routers from W0 (`paths/*.yaml` minus `extract`) (`routes/<res>.rs` -> `pub fn router() -> Router<AppState>`). W2 does not edit it; wiring is in core-bin `wire/*.rs`.|
|core-bin `build.rs`, `wire/mod.rs`, `workers/mod.rs` (generated registry, m8)|U0.9 (CODEOWNED)|`build.rs` scans `src/wire/*.rs` and `src/workers/*.rs`, orders by `//! ORDER: nn` then file name, writes `OUT_DIR`; the `mod.rs` stubs are `include!`. A unit adds its own file only; zero shared edits. Same pattern as U0.9 `routes/mod.rs`.|
|core-bin `main.rs` (thin), `app.rs`, `state.rs`, `tests/common/mod.rs`|U2.01|`state.rs` has one `Option<Arc<dyn Port>>` field + one setter per port, all by U2.01. U2.04-09 write only `wire/<res>.rs` + `tests/wire_<res>.rs`; U2.02 writes `workers/*.rs`.|
|`deploy/compose.yaml`|U2.14|Profiles `primary`, `local-ai`, `standby`, `wa` all written by U2.14. U2.15 owns only `deploy/site/vps/` + `ops/standby/`. **U2.23 held by Lakshmana.** `synchronous_standby_names` is rendered from `db.sync_mode` (shipped `vps`, A26 FINAL), never edited per topology. **G-VPS** is a pre-build gate on U2.14/U2.15. W3 fixes = defect unit with this file in `Files:`.|
|`compose.test.yml`, `tests/site/*.toml`|U0.9 (W0 needs them; Lakshmana 27 Nov), then CODEOWNED|W2/W3: change only via the merger or a defect unit with `takes_over`. `toolaah-gowa-stub/` stays M36 (U1.109).|
|`ops/bench/common/**` / `ops/bench/c<n>/**`|U2.18 / U3.11-15|U2.18 narrowed to `common/`; each C unit owns its own `c<n>/` (U3.12a-d: `c2/a..d/`), no `takes_over`; `common/` read-only in W3.|
|`deploy/backup/**`, `deploy/restore-drill/**`|U1.105 / U1.106 (W1, closed)|U2.24 and U3.21 read them only; a fix = defect unit with `takes_over`.|
|`.github/workflows/*`|CODEOWNERS|U2.20 adds a new file `ci-win-selfhosted.yml`; no edit to `ci.yml` (U0.9).|
|`tests/e2e/`, `tests/golden/`, `tests/ai-fixtures/`|holdout-writer|U2.21-22, U3.01-03 only. Exception: `tests/e2e/Cargo.toml` + `tests/e2e/lib.rs` (`include!` of a build.rs-generated mod list, m8 pattern) created by U0.9; holdout units add only subdirs, never edit lib.rs. Builders never write these trees (Lakshmana ruling 27 Nov).|
|`package-lock.json` (ui, bridge, any Node dir)|M00|New npm dep = CR. W2 UI/bridge units use only locked deps.|
|`tasks.md`, `spec/`, `.claude/`, `CLAUDE.md`, `tools/`, `fidelity.config.json`|Lakshmana|Read-only to builders.|
|`evidence/<task>/`|that task|One dir per unit id; never write another unit's dir.|
|`defects/D-<nnn>.md`, `defects/D-<nnn>-fix.md`|sweep unit / fix unit|One file pair per defect; no shared `defects.md` (Lakshmana ruling 27 Nov). Sweep writes `D-nnn.md` only; fix writes `D-nnn-fix.md` only.|
|`prompts/**`, golden prompt sets|M30|W2/W3 change = defect unit owned by M30, prompt_ver bump.|

## 2 Pre-declared stubs (ASSUME A17: created by U0.9)
- `crates/toolaah-core-bin/`: `build.rs src/{lib,main,app,state,config,secrets}.rs src/wire/{mod,trades,stock_alloc,docs,admin,wa,read}.rs src/workers/{mod,outbox,sweeper,reallot,sse_hub,scheduler,ack_gate,holding}.rs`; `src/workers/ingest.rs` is new (U2.02, auto-registered).
- `toolaah-ui/src/api/{client,conflict,sse}.ts`; `toolaah-wa-bridge/src/live/index.ts`.
- With generated registries (m8) no further core-bin slot is needed. UI/bridge slot files come from U2.10 / U2.12 (own paths).

## 3 Number blocks (disjoint, allocated once)
|kind|block|owner|
|---|---|---|
|SQL migration|0001-0006 U0.4; 0010-0015 U0.5 (W0, merged)|M00|
|SQL migration|0100-0109 M26 read views/indexes (5-yr bench fixes); 0110-0119 M33/M34 ops (`0110_role_mon.sql` U2.14: `toolaah_mon` + `pg_monitor`, `statement_timeout=0` for `toolaah_app`/`toolaah_mon`); 0120-0199 W3 defects, next free number handed out by Lakshmana when the defect is accepted (recorded in `defects/D-<nnn>.md`)|M00 merges|
|defect id|U3.04 D-1xx, U3.05 D-2xx, U3.06 D-3xx, U3.07 D-4xx; U3.08 D-50x, U3.09 D-51x, U3.10 D-52x, U3.11 D-53x, U3.12a D-540-541, b 542-543, c 544-546, d 547-549, U3.13 D-55x, U3.14 D-56x, U3.15 D-57x, U3.21 D-58x, U3.02a D-590-593, b 594-596, c 597-599|that unit|
|error code|next free 1007 / 2009 / 3007, assigned only at a CR batch|M00|
|prompt_ver|M30 only|M30|
|Compose host ports|prod: per 03-hld-deploy; test: 55432, 18080-18083 (03-hld-test §2)|M33 / M36|

## 4 Hand-overs (`takes_over`; the earlier owner is closed first)
- U1.104 -> **U3.10**: `ops/promote.sh`, `ops/promote.ps1` (`ops/promote/**` stays closed).
- U1.105/U1.106 -> read-only for U2.24 / U3.21. U2.18 -> none (narrowed). U0.9 -> W2: stubs of §2 become owned by the unit named in 02-layout.

## 5 Merge protocol (W2)
1. Order per 03-hld-waves §4.3: foundations -> domain 1/2/3 -> edge -> U2.01 -> U2.02/03 -> U2.04-09 (any order; disjoint files) -> deploy/ops U2.14-20 (U2.14/U2.15 after **G-VPS**, then U2.24) -> U2.21-22. U2.23 held by Lakshmana.
2. Each U2.04-09 PR swaps mocks for real impls of its resource in its own `wire/<res>.rs` only (03-hld-waves §4.3). A port whose impl is not merged stays a mock; core-bin still builds.
3. Gate per PR: `cargo check --workspace`, `cargo nextest run -p toolaah-core-bin`, Linux + Windows CI, check_tasks.py file ownership.
4. Conflict found anyway = stop, label `factory:needs-human`; Lakshmana reassigns the path. Never resolve by editing the other unit's file.
