# Toolaah

**Toolaah** is a native, low-latency bullion trading and operations platform built in **Rust**, **PostgreSQL 16**, **TypeScript/Node.js**, and **React**.

It replaces error-prone spreadsheets with a single-writer transactional core and an append-only event ledger covering the full bullion lifecycle: **bookings (buy & sell, gold & silver)**, **bar-level stock & FIFO / least-excess allocation**, **automatic re-allocation**, **Delivery Orders (DO) & Proforma Invoices (PF)**, **PDF/Excel document rendering & ingestion**, **Credit/Debit Notes (CN/DN) for quantity cuts**, **WhatsApp group workflows**, and a **live operational dashboard**.

> **Note for anyone cloning this repo:** Toolaah itself is a **standalone software system** (Rust + PostgreSQL + Node/React). You do **not** need any AI agents or software factory setup to build, install, or run Toolaah. The AI Software Factory files included in this repository (`factory/`, `.claude/`) are optional engineering automation used to build and test Toolaah—see [How It Was Built (AI Software Factory & Role Names)](#how-it-was-built-ai-software-factory--role-names) if you want to understand the role names in the docs or set up a similar factory yourself.

---

## Table of Contents

- [What Toolaah Does](#what-toolaah-does)
- [Core Principles & Invariants](#core-principles--invariants)
- [System Architecture](#system-architecture)
- [How to Install & Run Toolaah](#how-to-install--run-toolaah)
- [How It Was Built (AI Software Factory & Role Names)](#how-it-was-built-ai-software-factory--role-names)
- [Verified Performance & Evidence](#verified-performance--evidence)
- [Complete Repository Map](#complete-repository-map)
- [Rust Workspace & Crates Reference](#rust-workspace--crates-reference)
- [Services & Frontend Reference](#services--frontend-reference)
- [Documentation, Specs & ADR Index](#documentation-specs--adr-index)
- [Contracts & Database Schema](#contracts--database-schema)
- [Testing, Formal Verification & Evidence](#testing-formal-verification--evidence)
- [For AI Agents Reading This Repository](#for-ai-agents-reading-this-repository)

---

## What Toolaah Does

- **Unified Buy & Sell Trade Ledger:** Tracks gold (per 10 g) and silver (per kg) trades in a single trade entity with whole-INR rounding, GST/TDS tax profiles, MCX/spot pricing, and versioned edits.
- **Deterministic Bar-Level Allocation:** Maps physical bars/boxes to open bookings using FIFO by date and least carried excess per legal company, preventing duplicate bar serials and double-allocation.
- **Automatic Re-Allocation & Versioned Documents:** Edits to trades or stock trigger deterministic re-allocation and produce versioned Delivery Orders (DO), Proforma Invoices (PF), and allotment sheets (Typst PDF and XLSX) with SHA-256 asset tracking—never silently overwriting issued documents.
- **Quantity Cuts & Credit/Debit Notes:** Supports post-booking quantity reductions squared off on MCX with structured CN/DN settlement records.
- **WhatsApp-Native Operations:** Parses booking and delivery messages, PDFs, and images from WhatsApp groups via a deterministic Rust parser first, reacts/replies with confirmations and clarifying questions, and delivers daily digests and EOD reconciliation.
- **Live Self-Serve Web UI:** Spreadsheet-style React UI served directly by the Rust core, backed by `/v1/*` JSON APIs and Server-Sent Events (SSE) for live updates.

---

## Core Principles & Invariants

1. **API-First, Single Writer ([ADR-003](decisions/ADR-003-single-writer-core-event-ledger.md)):** `toolaah-core` owns the only database role with write privileges. The Web UI and WhatsApp bridge write exclusively through `/v1/*` HTTP endpoints. No human, bot, or spreadsheet writes directly to Postgres.
2. **Append-Only Event Ledger + Outbox ([ADR-003](decisions/ADR-003-single-writer-core-event-ledger.md), [ADR-017](decisions/ADR-017-ledger-order-and-concurrency.md)):** Every state mutation commits domain rows, a hash-chained ledger event, and outbox rows in a single atomic transaction with a strict total lock order.
3. **RPO = 0 Synchronous Replication ([ADR-006](decisions/ADR-006-rpo0-sync-replicas.md), [ADR-018](decisions/ADR-018-sync-flush-and-unclean-primary-restart.md)):** Commits use `synchronous_commit = on` against a synchronous PostgreSQL standby. If quorum is lost, writes fail closed with `503 QUORUM_LOST`—never degrading silently to asynchronous writes.
4. **Code First, AI Optional & Default-Off ([ADR-001](decisions/ADR-001-own-harness-swappable-model.md), [ADR-015](decisions/ADR-015-ai-adapter-chain.md)):** Deterministic Rust parsers and validators handle the hot path. The optional AI adapter only returns structured JSON for core to validate, and defaults to **off** (`ai.chain.* = []`).
5. **Contracts First ([ADR-012](decisions/ADR-012-contracts-first-module-split.md)):** OpenAPI specs, JSON Schemas, SQL migrations, and Rust port traits in `contracts/` are the single source of truth that all modules build against.
6. **File-Based Config & Secrets ([ADR-014](decisions/ADR-014-config-secrets-no-env.md)):** Configuration lives in TOML site files (`deploy/site/`, `tests/site/`, `packaging/windows/site.toml`) and secrets are mounted via secret files rather than ad-hoc environment variables.

---

## System Architecture

```mermaid
flowchart LR
  WA["WhatsApp Groups"] --> GOWA["GOWA / toolaah-gowa-stub"]
  GOWA --> Bridge["toolaah-wa-bridge (Node/TS)"]
  Bridge -- "POST /v1/wa/inbound" --> Core["toolaah-core (Rust / Axum / Tokio)"]
  Bridge -- "GET /v1/wa/outbox (long-poll)" --> Core
  UI["toolaah-ui (React static, served by Core)"] -- "/v1/* JSON + SSE" --> Core
  Core -- "SQL txns + ledger + outbox" --> PG["PostgreSQL 16 Primary"]
  PG -- "Sync WAL (synchronous_commit=on)" --> Standby["PostgreSQL 16 Sync Standby"]
  Core -. "POST /v1/extract (optional, default-off)" .-> AI["toolaah-ai-adapter (Rust)"]
  AI -. "local inference (optional)" .-> Qwen["toolaah-qwen (llama-server)"]
```

### Runtime Components

| Component | Language / Stack | Location | Responsibility |
|---|---|---|---|
| **`toolaah-core`** | Rust 2024, Axum, Tokio, SQLx, Typst | `crates/toolaah-core-bin` (+ 30 library crates in `crates/`) | Single-writer HTTP API (`:8080`), domain logic, allocation solver, PDF/XLSX ingest & render, outbox/re-allot workers, SSE dashboard, static UI hosting |
| **`toolaah-postgres`** | PostgreSQL 16 | `deploy/compose.yaml`, `deploy/pg/`, `contracts/sql/` | Primary database (`127.0.0.1:5432`) storing domain tables, append-only event ledger, outbox, and document blobs, replicated to a sync standby |
| **`toolaah-ui`** | React 19, TypeScript, Vite | `toolaah-ui/` | Browser dashboard and spreadsheet-like editing screens; talks exclusively to `/v1/*` |
| **`toolaah-wa-bridge`** | Node.js 22+, TypeScript | `toolaah-wa-bridge/` | Edge WhatsApp bridge: allowlist, kill switch, `msg_id` deduplication, durable queue, holding replies, reactions/sends |
| **`toolaah-ai-adapter`** | Rust, Axum | `toolaah-ai-adapter/` | Optional provider-chain extraction service (`POST /v1/extract`), timeouts, permits, and deterministic `mock` provider; **disabled by default** |
| **`toolaah-gowa-stub`** | Node.js | `toolaah-gowa-stub/` | Deterministic GOWA webhook/API stub used for end-to-end replay and performance testing |

---

## How to Install & Run Toolaah

Toolaah does **not** ship a prebuilt one-click `.exe` or `.msi` wizard in Git—instead, this repository provides **three complete, reproducible ways** to install and run it depending on your environment:

1. **Windows Single-Machine Service Package** (native Windows service built into `toolaah-<version>-win-x64.zip` with PowerShell `install.ps1` / `start.ps1` / `stop.ps1` / `uninstall.ps1`).
2. **Docker Compose Production Stack** (Linux/WSL/server deployment with PostgreSQL 16 primary, sync standby, pgBackRest backups, and healthchecks).
3. **Local Development & Test Stack** (build from source with Cargo + Node, or boot the self-contained `compose.test.yml` stack).

### Prerequisites

- **Rust:** Toolchain `1.100.0` (Edition 2024) with `clippy`, `rustfmt`, and `llvm-tools-preview` — pinned automatically by [`rust-toolchain.toml`](rust-toolchain.toml).
- **Node.js:** v22+ and `npm` (for `toolaah-ui`, `toolaah-wa-bridge`, and `toolaah-gowa-stub`).
- **PostgreSQL 16** (either local or via **Docker & Docker Compose**).

### Option A: Native Windows Service Install (`packaging/` + `ops/package/`)

This repo includes a native Rust Windows Service wrapper ([`packaging/service-host`](packaging/service-host)), PowerShell lifecycle scripts ([`packaging/windows/`](packaging/windows/)), and a deterministic zip packager ([`ops/package/build-package.ps1`](ops/package/build-package.ps1) / [`ops/package/build-package.sh`](ops/package/build-package.sh)) governed by [`packaging/manifest.txt`](packaging/manifest.txt).

**1. Build the Windows binaries and zip bundle (`toolaah-<version>-win-x64.zip`):**

```powershell
# Build core and Windows service host binaries
cargo build --release -p toolaah-core-bin --target x86_64-pc-windows-msvc
cargo build --release --manifest-path packaging/service-host/Cargo.toml --target x86_64-pc-windows-msvc

# Copy toolaah-core-bin.exe and toolaah-service.exe into a bin folder, then package
pwsh -File ops/package/build-package.ps1 --bin-dir <BIN_DIR> --out-dir <OUT_DIR>
```

**2. Install and run on the target Windows PC** (requires PostgreSQL 16 already running at the address in [`packaging/windows/site.toml`](packaging/windows/site.toml), default `127.0.0.1:5432`):

```powershell
# Unzip toolaah-<version>-win-x64.zip, then dry-run first (changes nothing)
powershell -ExecutionPolicy Bypass -File install.ps1 --dry-run

# Run once as Administrator to install into %LOCALAPPDATA%\toolaah and register the Windows service
powershell -ExecutionPolicy Bypass -File install.ps1

# Start and verify (answers on http://localhost:8080)
powershell -ExecutionPolicy Bypass -File start.ps1
powershell -ExecutionPolicy Bypass -File status.ps1
```

- **Lifecycle & operator scripts in `packaging/windows/`:** [`install.ps1`](packaging/windows/install.ps1), [`start.ps1`](packaging/windows/start.ps1), [`stop.ps1`](packaging/windows/stop.ps1), [`status.ps1`](packaging/windows/status.ps1), [`uninstall.ps1`](packaging/windows/uninstall.ps1) (keeps data unless `--purge-data` is passed), [`backup.ps1`](packaging/windows/backup.ps1), [`restore.ps1`](packaging/windows/restore.ps1), [`new-secrets.ps1`](packaging/windows/new-secrets.ps1), and [`site.toml`](packaging/windows/site.toml).
- **Full install & cutover docs:** [`packaging/README-INSTALL.md`](packaging/README-INSTALL.md), [`packaging/CHECKLIST.md`](packaging/CHECKLIST.md), [`packaging/IMPORT.md`](packaging/IMPORT.md), and [`packaging/ROLLBACK.md`](packaging/ROLLBACK.md).
- **Package self-tests:** `bash ops/package/test.sh` (Linux) and `powershell -ExecutionPolicy Bypass -File ops/package/test.ps1` (Windows).

### Option B: Docker Compose Production Deployment (`deploy/` + `ops/`)

For containerized deployment with PostgreSQL 16, synchronous standby replication, and automated backups:

- **Compose stack:** [`deploy/compose.yaml`](deploy/compose.yaml) defines `toolaah-postgres` (`127.0.0.1:5432`), `toolaah-core` (`127.0.0.1:8080`), `toolaah-backup`, `toolaah-wa-bridge`, plus optional `toolaah-ai-adapter` and `toolaah-qwen`.
- **Site configs & Postgres tuning:** [`deploy/site/`](deploy/site/) (`deploy/site/common/`, `deploy/site/pc/`, `deploy/site/vps/`), [`deploy/pg/`](deploy/pg/), and [`deploy/pg-init/`](deploy/pg-init/).
- **Image pin & healthcheck verification:** [`deploy/images/`](deploy/images/) and [`deploy/healthchecks/`](deploy/healthchecks/).
- **Backups, standby & failover:** [`deploy/backup/`](deploy/backup/), [`deploy/restore-drill/`](deploy/restore-drill/), [`ops/standby/`](ops/standby/), [`ops/backup-run/`](ops/backup-run/), [`ops/pc-backup/`](ops/pc-backup/) (PC-only local DB backup and restore), [`ops/promote.sh`](ops/promote.sh) / [`ops/promote.ps1`](ops/promote.ps1), and [`ops/restart-check.sh`](ops/restart-check.sh) / [`ops/restart-check.ps1`](ops/restart-check.ps1).
- **Deployment architecture guide:** [`03-hld-deploy.md`](03-hld-deploy.md).

### Option C: Local Development & Test Stack (Clone, Build, Test)

```bash
# 1. Clone the repository
git clone https://github.com/dlmandalia/toolaah.git
cd toolaah

# 2. Build & test the Rust workspace
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets

# 3. Run the full cross-suite test runner
bash tools/test-all.sh                                       # Linux / macOS / WSL
powershell -ExecutionPolicy Bypass -File tools/test-all.ps1  # Windows PowerShell

# 4. Build & test the Web UI and Node services
(cd toolaah-ui && npm ci && npm test && npm run build)
(cd toolaah-wa-bridge && npm ci && npm test && npm run build)
(cd toolaah-gowa-stub && npm test)

# 5. Boot the self-contained Docker test stack (PG primary + sync standby + core + bridge + stub)
bash tests/stack-secrets.sh
docker compose -f compose.test.yml up --build
```

---

## How It Was Built (AI Software Factory & Role Names)

### You Do NOT Need the AI Factory to Use Toolaah

First, to be clear: **Toolaah runs as ordinary compiled Rust + PostgreSQL + TypeScript software.** You do not need Claude, any AI agents, or any factory orchestrator to clone, compile, install, or run Toolaah in production.

### Why Ramayana Names Appear in the Documentation

While reading `01-brd.md`, `03-hld.md`, `04-lld/`, `decisions/`, or `gates.md`, you will see names such as **Hanuman**, **Lakshmana**, **Indrajit**, **Agastya**, **Vishwakarma**, or **Nila**. These are **engineering role personas** from the multi-agent **Software Kitchen** pipeline used to design, build, and audit Toolaah. Here is the plain-English mapping:

| Name in Docs | Plain Engineering Role | Primary Artifacts / Gate |
|---|---|---|
| **Hanuman** | Chief of Staff / Human-Escalation Coordinator | Routes scope/cost/go-live decisions to the project owner |
| **Lakshmana** | Technical Lead / Kitchen Expediter | Technical rulings, ADRs (`decisions/`), gate progression (`gates.md`, `trace.csv`) |
| **Narada** | Business Analyst | Business Requirements Document (`01-brd.md`, G1) |
| **Bharata** | Product Manager | Product Requirements in EARS syntax (`02-prd*.md`, G2) |
| **Vishwakarma** | Systems Architect | High-Level Design (`03-hld*.md`, G3) |
| **Nila** | Low-Level Architect | Low-Level Design, contracts & latency/memory budgets (`04-lld/`, G4) |
| **Garuda** | Prototyper | Interactive HTML/CSS prototype (`design/prototype`, G5) |
| **Maya** | UX / UI Designer | Visual design & UI fidelity criteria (G6) |
| **Shatrughna** | Implementation Engineer | Code implementation via the automated build factory |
| **Sushena** | QA Engineer | Test plans (`07-test-plan*.md`) & verification |
| **Indrajit** | Performance & Systems Architecture Reviewer | Independent latency/concurrency/architecture sign-off (G3, G4, G7) |
| **Agastya** | Independent Auditor | Independent code, bypass-probe, and raw-evidence audit (G7) |
| **Valmiki** | Documentation & Release Engineer | Operator install/cutover docs (`packaging/`) & release (G8) |
| **Vibhishana** | Licence & Compliance Reviewer | Third-party dependency licence checks |
| **Nala** | Skills & Rules Curator | Engineering skills & workflow rules (`.claude/skills/`, `SKILLS.md`) |
| **Jambavan** | Technical Researcher | External technical research & benchmarks |

### How to Set Up a Similar AI Software Factory Yourself

If you (or an AI coding agent cloning this repository) want to replicate the same **spec -> holdout-test -> build -> fresh-context review -> merge** dark factory ([ADR-009](decisions/ADR-009-claude-factory.md)) for Toolaah or your own project, **almost the entire factory harness is already in this repository**:

- **Specialized Agent Prompts (10 agents):** [`.claude/agents/`](.claude/agents/) — [`intake.md`](.claude/agents/intake.md), [`spec-writer.md`](.claude/agents/spec-writer.md), [`holdout-writer.md`](.claude/agents/holdout-writer.md), [`builder.md`](.claude/agents/builder.md), [`reviewer-code.md`](.claude/agents/reviewer-code.md), [`reviewer-security.md`](.claude/agents/reviewer-security.md), [`reviewer-ui.md`](.claude/agents/reviewer-ui.md), [`reviewer-ux.md`](.claude/agents/reviewer-ux.md), [`approver.md`](.claude/agents/approver.md), and [`merger.md`](.claude/agents/merger.md).
- **Engineering Skills & Rules:** [`.claude/skills/`](.claude/skills/) (including [`.claude/skills/factory/SKILL.md`](.claude/skills/factory/SKILL.md), TDD, systematic debugging, fresh-context review, cross-OS evidence, model-checking, and UI fidelity), [`.claude/commands/ui-fidelity.md`](.claude/commands/ui-fidelity.md), [`CLAUDE.md`](CLAUDE.md), and [`SKILLS.md`](SKILLS.md).
- **Factory CLI & Gate Scripts:** [`factory/bin/`](factory/bin/) (`job`, `gate`, `hidden-gate`, `route`, `run-nfr-timed`, `cargo-under-perf`, `with-perf-lock`), [`factory/checks.sh`](factory/checks.sh), [`factory/config.json`](factory/config.json), [`factory/dashboard.html`](factory/dashboard.html), [`factory/hidden-gate.md`](factory/hidden-gate.md), and [`factory/nfr-timed.md`](factory/nfr-timed.md).
- **Wave Manifests, Ownership Guard & Prompts:** [`waves/`](waves/) (`W0`–`W3`), [`build-start/check_owned_paths.py`](build-start/check_owned_paths.py), [`build-start/NOTES.md`](build-start/NOTES.md), and [`prompts/`](prompts/).

**Steps to run a similar factory on your own machine:**

1. **Install a CLI coding agent:** Install Claude Code CLI (which natively reads `CLAUDE.md`, `.claude/agents/`, and `.claude/skills/`), or adapt the markdown prompts in `.claude/agents/` and `.claude/skills/` to your preferred coding-agent runner.
2. **Configure local concurrency & paths:** Review [`factory/config.json`](factory/config.json) and [`CLAUDE.md`](CLAUDE.md). Adjust `concurrency` for your CPU/RAM budget and choose a worktree directory outside the repo so parallel builders never collide.
3. **Enforce strict file ownership:** Define disjoint owned paths per task/wave (as in [`waves/`](waves/) and [`04-lld/02-shared-files.md`](04-lld/02-shared-files.md)) and validate every PR with [`build-start/check_owned_paths.py`](build-start/check_owned_paths.py).
4. **(Optional) Add a private holdout-test repo:** To prevent builders from overfitting to tests, keep hidden acceptance tests in a separate private repo read only by CI/holdout runners (see [`factory/hidden-gate.md`](factory/hidden-gate.md) and [ADR-009](decisions/ADR-009-claude-factory.md)).
5. **Run the staged loop per issue:** `intake` -> `spec-writer` -> `holdout-writer` -> `builder` (strict TDD in an isolated git worktree) -> **fresh-context** `reviewer-*` (a brand-new session that only reports defects and never edits) -> [`factory/checks.sh`](factory/checks.sh) -> `approver` -> `merger`, logging raw proof under [`evidence/`](evidence/) and defects under [`defects/`](defects/).

---

## Verified Performance & Evidence

All numbers below come directly from committed evidence artifacts in `evidence/`:

| Suite | Scope | Verified Result | Evidence Artifact |
|---|---|---|---|
| **U3.02a** (Code & File Latency) | 200 code-path + 200 file-path runs | Code p50 **495 ms**, p95 **508 ms** (0 incomplete); File p50 **484 ms**, p95 **498 ms** (0 incomplete) | [`evidence/U3.02a/summary.json`](evidence/U3.02a/summary.json) |
| **U3.02c** (Core Save, Dashboard & Re-Allot) | 200 runs each against live Postgres + sync standby | Save p95 **12.48 ms**; Dashboard p95 **4.72 ms**; Re-allot p95 **24.70 ms** (solve hop p95 **0.215 ms**) | [`evidence/U3.02c/summary.json`](evidence/U3.02c/summary.json), [`evidence/U3.02c/README.md`](evidence/U3.02c/README.md) |
| **U3.02b** (AI Adapter W2 Overhead & W3 Timeout/Hang) | 200 W2 calls + 200 slow + 200 hang runs (mock provider; real-clock AI deferred under W4 until enabled) | Adapter overhead p50 **1.46 ms**, p99 **3.86 ms**; 0 violations, 0 process/thread leaks; slow/hang capped at **5,453 ms** | [`evidence/U3.02b/w2w3-summary.json`](evidence/U3.02b/w2w3-summary.json), [`evidence/U3.02b/README.md`](evidence/U3.02b/README.md) |
| **CR-192 / U3.01** (WhatsApp Golden Replay) | 3 consecutive live replay runs (44 golden cases each) | **44/44 passed** across all 3 runs (`run-1`, `run-2`, `run-3`), 0 `QUORUM_LOST`, 0 `503/504` | [`evidence/CR-192/README.md`](evidence/CR-192/README.md) |

---

## Complete Repository Map

| Path | Description |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `clippy.toml` | Rust workspace manifest (36 workspace members, Edition 2024, pinned `1.100.0`) |
| `01-brd.md` | Business Requirements Document (G1) |
| `02-prd*.md` | Product Requirements Documents in EARS format (G2) |
| `03-hld*.md` | High-Level Design and domain/channel/deploy/test/NFR companions (G3) |
| `04-lld/` | Low-Level Design specs, transaction/API/DB contracts, and module latency/memory budgets (G4) |
| `07-test-plan.md`, `07a-test-plan-annex.md` | Master test plan, gates, and verification annex |
| `gates.md`, `trace.csv` | Pipeline gate status ledger and full requirement-to-code/test traceability matrix |
| `decisions/` | 24 Architecture Decision Records (`ADR-001` through `ADR-023`) |
| `contracts/` | Frozen contracts: OpenAPI (`core-v1.yaml`), JSON Schemas, 45 SQL migrations, events, fixtures, and Rust port/type/clock crates |
| `crates/` | 31 Rust crates implementing the Toolaah core domain, API, storage, allocation, rendering, and WhatsApp flows |
| `toolaah-ai-adapter/` | Optional Rust AI extraction service (`POST /v1/extract`, default-off) |
| `toolaah-ui/` | React 19 + TypeScript + Vite web application |
| `toolaah-wa-bridge/` | Node.js/TypeScript WhatsApp edge bridge |
| `toolaah-gowa-stub/` | Node.js GOWA stub for deterministic E2E replay tests |
| `tests/` | End-to-end Rust test suite (`tests/e2e`), golden WhatsApp corpus (`tests/golden`), AI fixtures (`tests/ai-fixtures`), and test site configs (`tests/site`) |
| `compose.test.yml`, `deploy/` | Test and production Docker Compose stacks, Postgres configs, healthchecks, backup & restore drills |
| `packaging/`, `ops/package/` | Windows service host, PowerShell installer/lifecycle scripts, zip package builder, and go-live/rollback guides |
| `ops/` | Operational tooling: benchmarks (`ops/bench`), formal model checks (`ops/model-check*`), smoke tests (`ops/smoke`), standby/promote/backup scripts |
| `tools/` | Cross-OS test runners (`test-all.sh`, `test-all.ps1`), codegen, hot-path coverage, skip-lint, and UI pixel-fidelity runner (`tools/ui-fidelity`) |
| `.claude/`, `factory/`, `waves/`, `prompts/`, `build-start/` | Optional AI Software Factory agent prompts, skills, runner scripts, wave manifests (`W0`–`W3`), and ownership checker |
| `design/prototype/` | Source-of-truth HTML/CSS UI prototype screens enforced by the UI fidelity gate |
| `evidence/`, `defects/`, `release/` | Committed test/benchmark evidence bundles, defect logs (`D-*.md`), and release candidate digests |
| `docs/`, `inputs/` | Prompt templates (`docs/ai-prompts.md`) and domain reference inputs (`inputs/`) |
| `CLAUDE.md`, `SKILLS.md` | Factory engineering workflow rules and installed project skills |

---

## Rust Workspace & Crates Reference

All 36 Cargo workspace members declared in [`Cargo.toml`](Cargo.toml):

### 1. Shared Contracts (`contracts/`)

| Crate | Path | Role |
|---|---|---|
| `toolaah-types` | [`contracts/types`](contracts/types) | M00 shared value types: money, quantities, unit factors, IDs, and versions |
| `toolaah-ports` | [`contracts/ports`](contracts/ports) | M00 module port traits (M01–M36), DTOs, and `mockall` mocks (`mock` feature) |
| `toolaah-clock` | [`contracts/clock`](contracts/clock) | M00 injectable `Clock` port with `SystemClock` and `FakeClock` (ADR-019) |

### 2. Core Infrastructure & Data Layer (`crates/`)

| Crate | Path | Role |
|---|---|---|
| `toolaah-db` | [`crates/toolaah-db`](crates/toolaah-db) | M01 Postgres pool, `Db::tx()`, and synchronous replication quorum probe |
| `toolaah-ledger` | [`crates/toolaah-ledger`](crates/toolaah-ledger) | M02 append-only hash-chained event ledger (`append`, `reverse`, `verify_chain`) |
| `toolaah-idem` | [`crates/toolaah-idem`](crates/toolaah-idem) | M03 idempotency claims, lease take-over, and expired-claim sweep |
| `toolaah-settings` | [`crates/toolaah-settings`](crates/toolaah-settings) | M04 `SiteConfig::load` and versioned runtime `Settings` |
| `toolaah-outbox` | [`crates/toolaah-outbox`](crates/toolaah-outbox) | M21 transactional `Outbox::enqueue`, async workers, and scheduler |
| `toolaah-metrics` | [`crates/toolaah-metrics`](crates/toolaah-metrics) | M35 latency histograms, RSS tracking, and AI cost metrics |

### 3. Domain & Pure Calculation Crates (`crates/`)

| Crate | Path | Role |
|---|---|---|
| `toolaah-party` | [`crates/toolaah-party`](crates/toolaah-party) | M05 `PartyService` and fuzzy/nickname `AliasMatcher` |
| `toolaah-commodity` | [`crates/toolaah-commodity`](crates/toolaah-commodity) | M06 `Units::convert` and commodity master rows |
| `toolaah-pricing` | [`crates/toolaah-pricing`](crates/toolaah-pricing) | M07 pure pricing engine (`price(trade)`, `round_inr`) |
| `toolaah-tax` | [`crates/toolaah-tax`](crates/toolaah-tax) | M08 pure GST/TDS tax calculation (`tax(side, taxable, profile)`) |
| `toolaah-trade` | [`crates/toolaah-trade`](crates/toolaah-trade) | M09 `TradeService`: create, edit, fix, cancel, total/more, side-fix |
| `toolaah-stock` | [`crates/toolaah-stock`](crates/toolaah-stock) | M10 `StockService`: bar receipt, weight tolerance, duplicate-bar detection |
| `toolaah-alloc-engine` | [`crates/toolaah-alloc-engine`](crates/toolaah-alloc-engine) | M11 pure allocation solver: FIFO, least excess, pins, bitset DP (ADR-012) |
| `toolaah-alloc` | [`crates/toolaah-alloc`](crates/toolaah-alloc) | M12 `AllocService`: commit, automatic re-allot, Path B allotment |
| `toolaah-excess` | [`crates/toolaah-excess`](crates/toolaah-excess) | M13 `ExcessLedger` carried per legal company |
| `toolaah-delivery` | [`crates/toolaah-delivery`](crates/toolaah-delivery) | M18 `DeliveryService`: handover, extra-weight and short-weight settlement |
| `toolaah-recon` | [`crates/toolaah-recon`](crates/toolaah-recon) | M19 `Recon::eod` and nightly consistency checks |
| `toolaah-notes` | [`crates/toolaah-notes`](crates/toolaah-notes) | M38 Credit Note / Debit Note (CN/DN) and quantity-cut settlement (ADR-020) |

### 4. Documents, Vaults, Channels & Read/API Layer (`crates/`)

| Crate | Path | Role |
|---|---|---|
| `toolaah-docs` | [`crates/toolaah-docs`](crates/toolaah-docs) | M14 `DocStore`: document versions, SHA-256 assets, FY `Series::next` |
| `toolaah-render` | [`crates/toolaah-render`](crates/toolaah-render) | M15 pure Typst PDF and XLSX document renderer |
| `toolaah-do` | [`crates/toolaah-do`](crates/toolaah-do) | M16 `DoService`: DO validation checks, pack assembly, approvals |
| `toolaah-vault` | [`crates/toolaah-vault`](crates/toolaah-vault) | M17 `VaultDelivery` and `TemplateStore` (ADR-016) |
| `toolaah-asks` | [`crates/toolaah-asks`](crates/toolaah-asks) | M20 `Asks::open/answer` (`Q-nnn` clarifying questions) |
| `toolaah-notify` | [`crates/toolaah-notify`](crates/toolaah-notify) | M22 client/supplier confirmations, group notes, and file sends |
| `toolaah-wa-parse` | [`crates/toolaah-wa-parse`](crates/toolaah-wa-parse) | M23 pure deterministic WhatsApp message parser (`parse(text, ctx)`) |
| `toolaah-wa-flow` | [`crates/toolaah-wa-flow`](crates/toolaah-wa-flow) | M24 `/wa/inbound` end-to-end orchestration and claim state machine |
| `toolaah-api` | [`crates/toolaah-api`](crates/toolaah-api) | M25 Axum HTTP routes, middleware, and edge validation layers |
| `toolaah-read` | [`crates/toolaah-read`](crates/toolaah-read) | M26 read views, live dashboard projections, status, and SSE fan-out |
| `toolaah-sheet` | [`crates/toolaah-sheet`](crates/toolaah-sheet) | M27 read-only sheet mirror, initial import, shadow diff, and rollback |
| `toolaah-ingest` | [`crates/toolaah-ingest`](crates/toolaah-ingest) | M28 pure PDF and XLSX ingestion |

### 5. Binaries, AI Adapter & E2E Harness

| Crate | Path | Role |
|---|---|---|
| `toolaah-core-bin` | [`crates/toolaah-core-bin`](crates/toolaah-core-bin) | M37 main `toolaah-core` executable wiring all domain modules, DB, workers, and UI |
| `toolaah-ai-adapter` | [`toolaah-ai-adapter`](toolaah-ai-adapter) | M29 optional AI extraction service (`POST /v1/extract`, provider chain, `mock` mode) |
| `tests/e2e` | [`tests/e2e`](tests/e2e) | End-to-end live-stack integration, WhatsApp replay, and benchmark test crate |

---

## Services & Frontend Reference

| Service | Path | Stack | Key Commands |
|---|---|---|---|
| **Web UI** | [`toolaah-ui/`](toolaah-ui/) | React 19, TypeScript 5.9, Vite 7, Vitest | `npm test`, `npm run build`, `npm run gen:api` (regenerates typed client from `contracts/openapi/core-v1.yaml`) |
| **WhatsApp Bridge** | [`toolaah-wa-bridge/`](toolaah-wa-bridge/) | Node.js 22+, TypeScript 5.9 | `npm test`, `npm run lint`, `npm run build`, `npm run build:prod` |
| **GOWA Test Stub** | [`toolaah-gowa-stub/`](toolaah-gowa-stub/) | Node.js ESM | `npm test`, `npm start` |

Each service also contains its own local `README.md` (`toolaah-ui/README.md`, `toolaah-wa-bridge/README.md`, `toolaah-gowa-stub/README.md`).

---

## Documentation, Specs & ADR Index

### Requirements & Design Documents

- **BRD (G1):** [`01-brd.md`](01-brd.md)
- **PRD (G2):** [`02-prd.md`](02-prd.md) · [`02-prd-channels.md`](02-prd-channels.md) · [`02-prd-confirm.md`](02-prd-confirm.md)
- **HLD (G3):** [`03-hld.md`](03-hld.md) · [`03-hld-modules.md`](03-hld-modules.md) · [`03-hld-deploy.md`](03-hld-deploy.md) · [`03-hld-channels.md`](03-hld-channels.md) · [`03-hld-wa-path.md`](03-hld-wa-path.md) · [`03-hld-nfr.md`](03-hld-nfr.md) · [`03-hld-test.md`](03-hld-test.md) · [`03-hld-waves.md`](03-hld-waves.md) · [`03-hld-delta-v027.md`](03-hld-delta-v027.md) · [`03-hld-delta-v032.md`](03-hld-delta-v032.md)
- **LLD (G4):** Start at [`04-lld/README.md`](04-lld/README.md) — covers API/DB/ledger contracts, claim state machine (`04-lld/00-claim-state.md`), error codes (`04-lld/00-error-codes.md`), latency/memory budgets (`04-lld/01-budgets-*.md`), shared-file ownership (`04-lld/02-shared-files.md`), and wave deltas (`04-lld/05-delta-*` through `04-lld/12-delta-*`).
- **Test Plans & Gates:** [`07-test-plan.md`](07-test-plan.md) · [`07a-test-plan-annex.md`](07a-test-plan-annex.md) · [`gates.md`](gates.md) · [`trace.csv`](trace.csv)
- **AI Prompts & UI Prototype:** [`docs/ai-prompts.md`](docs/ai-prompts.md) · [`design/prototype`](design/prototype)

### Architecture Decision Records (`decisions/`)

| ADR | Topic |
|---|---|
| [ADR-001](decisions/ADR-001-own-harness-swappable-model.md) | Own deterministic harness with swappable AI model |
| [ADR-002](decisions/ADR-002-postgres-own-server.md) | Self-hosted PostgreSQL on own server |
| [ADR-003](decisions/ADR-003-single-writer-core-event-ledger.md) | Single-writer Rust core and append-only event ledger |
| [ADR-004](decisions/ADR-004-booking-one-row-allocation-per-bar.md) | One row per booking; one allocation row per physical bar |
| [ADR-005](decisions/ADR-005-edits-after-do-auto-reallot-versioned-docs.md) | Post-DO edits trigger auto re-allot and versioned docs (`vN+1`) |
| [ADR-006](decisions/ADR-006-rpo0-sync-replicas.md) | RPO = 0 synchronous PostgreSQL replication |
| [ADR-007](decisions/ADR-007-commodity-units-settings.md) | Commodity units and versioned settings |
| [ADR-008](decisions/ADR-008-docker-compose-deploy.md) | Docker Compose deployment topology |
| [ADR-009](decisions/ADR-009-claude-factory.md) | Automated factory build, fresh-context review, and hidden holdout tests |
| [ADR-010](decisions/ADR-010-one-trade-entity.md) | Unified buy/sell trade entity |
| [ADR-011](decisions/ADR-011-prd-annex.md) | PRD annex structure |
| [ADR-012](decisions/ADR-012-contracts-first-module-split.md) | Contracts-first module split |
| [ADR-012 (M11)](decisions/ADR-012-m11-bitset-dp.md) | M11 allocation engine bitset dynamic programming solver |
| [ADR-013](decisions/ADR-013-language-split-rust.md) | Language split (Rust core + TS/Node edge/UI) |
| [ADR-014](decisions/ADR-014-config-secrets-no-env.md) | File-based config and secrets (no ad-hoc env vars) |
| [ADR-015](decisions/ADR-015-ai-adapter-chain.md) | AI adapter provider chain and timeouts |
| [ADR-016](decisions/ADR-016-vaults-templates-docs-in-db.md) | Vaults, templates, and rendered documents stored in Postgres |
| [ADR-017](decisions/ADR-017-ledger-order-and-concurrency.md) | Ledger ordering, lock order, and concurrency control |
| [ADR-018](decisions/ADR-018-sync-flush-and-unclean-primary-restart.md) | Sync flush guarantees and unclean primary restart handling |
| [ADR-019](decisions/ADR-019-test-seams-clock-mock-ai-freeze.md) | Deterministic test seams: injectable clock, mock AI, hot-path freeze |
| [ADR-020](decisions/ADR-020-cn-dn-notes-numbering-and-events.md) | CN/DN notes numbering and ledger events |
| [ADR-021](decisions/ADR-021-outbound-send-gate.md) | Outbound send gate and safety controls |
| [ADR-022](decisions/ADR-022-w0-wiring-gap-cr-002.md) | Wave 0 contract crate wiring (CR-002) |
| [ADR-023](decisions/ADR-023-local-proof-not-paid-actions.md) | Local deterministic proof over paid CI actions |

---

## Contracts & Database Schema

Everything in [`contracts/`](contracts/) is the canonical interface layer:

- **OpenAPI Spec:** [`contracts/openapi/core-v1.yaml`](contracts/openapi/core-v1.yaml) (and path fragments under [`contracts/openapi/paths`](contracts/openapi/paths)).
- **JSON Schemas:** [`contracts/schemas/`](contracts/schemas/) — `allot_extract.schema.json`, `doc_extract.schema.json`, `event.schema.json`, `settings.schema.json`, `site.schema.json`, `wa_ack.schema.json`, `wa_inbound.schema.json`, `wa_intent.schema.json`, `wa_outbox.schema.json`.
- **SQL Migrations:** [`contracts/sql/`](contracts/sql/) contains **45 ordered PostgreSQL migrations** from `0001_unit_commodity.sql` through `0226_note_invoice_ref.sql`, defining domain tables, append-only ledger triggers, idempotency/claim tables, outbox, and role grants.
- **Event & Fixture Definitions:** [`contracts/events/`](contracts/events/) and [`contracts/fixtures/`](contracts/fixtures/).

---

## Testing, Formal Verification & Evidence

- **Unified Test Runner:** [`tools/test-all.sh`](tools/test-all.sh) (Linux) and [`tools/test-all.ps1`](tools/test-all.ps1) (Windows), configured by [`tools/test-all.toml`](tools/test-all.toml).
- **End-to-End & Replay Tests:** [`tests/e2e/`](tests/e2e/) runs live-stack tests against [`compose.test.yml`](compose.test.yml) using the golden WhatsApp message corpus in [`tests/golden/`](tests/golden/) and fixtures in [`tests/ai-fixtures/`](tests/ai-fixtures/).
- **Benchmarks & Smoke Tests:** [`ops/bench/`](ops/bench/) and [`ops/smoke/`](ops/smoke/).
- **Formal Model Checking:** Standalone state-machine model checkers live in [`ops/model-check/`](ops/model-check/) (and domain-specific checkers `ops/model-check-booking`, `ops/model-check-invoice`, `ops/model-check-notes`, `ops/model-check-outbound`, `ops/model-check-query`).
- **UI Pixel-Fidelity Gate:** [`tools/ui-fidelity/`](tools/ui-fidelity/) verifies rendered `toolaah-ui` screens against [`design/prototype`](design/prototype).
- **Evidence & Defect Logs:** Raw verification logs and JSON summaries live in [`evidence/`](evidence/); historical defect analyses live in [`defects/`](defects/).

---

## For AI Agents Reading This Repository

If you are an AI coding agent cloning or modifying this repository, read these files first in order:

1. **Workspace & Rules:** [`Cargo.toml`](Cargo.toml), [`rust-toolchain.toml`](rust-toolchain.toml), [`CLAUDE.md`](CLAUDE.md), and [`04-lld/02-shared-files.md`](04-lld/02-shared-files.md) (file ownership and shared-file rules).
2. **Canonical Contracts (Source of Truth):**
   - HTTP API: [`contracts/openapi/core-v1.yaml`](contracts/openapi/core-v1.yaml)
   - Database schema: [`contracts/sql/`](contracts/sql/)
   - Rust traits & value types: [`contracts/ports`](contracts/ports), [`contracts/types`](contracts/types), [`contracts/clock`](contracts/clock)
   - JSON Schemas: [`contracts/schemas/`](contracts/schemas/)
3. **Architecture & Budgets:** [`03-hld.md`](03-hld.md), [`03-hld-modules.md`](03-hld-modules.md), [`04-lld/README.md`](04-lld/README.md), and the relevant ADR in [`decisions/`](decisions/).
4. **Optional Factory Harness:** If you are setting up or operating the automated build/review pipeline, read [`.claude/skills/factory/SKILL.md`](.claude/skills/factory/SKILL.md), [`.claude/agents/`](.claude/agents/), and [`factory/config.json`](factory/config.json).
5. **Key Engineering Invariants to Preserve:**
   - **No `unsafe` or panics in hot paths:** Check crate-level lints (e.g., `#![forbid(unsafe_code)]`, `clippy.toml`).
   - **Single writer & atomic ledger:** Never bypass `toolaah-core` or mutate domain tables without a corresponding event-ledger row in the same transaction.
   - **Never weaken replication or error semantics:** `synchronous_commit = on` and `QUORUM_LOST` (`503`) are hard safety invariants.
   - **AI stays default-off:** Keep `ai.chain.* = []` in default configs unless explicitly enabling and verifying real-clock AI benchmarks (W4).
   - **UI fidelity:** Any change to `toolaah-ui/` must match [`design/prototype`](design/prototype) and pass `tools/ui-fidelity`.
   - **Verify before claiming done:** Run `cargo test --workspace`, `cargo clippy --workspace --all-targets`, and the relevant suite in `tools/test-all.sh` or `tests/e2e/`.
