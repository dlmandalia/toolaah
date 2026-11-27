# ADR-012: Contracts-first module split for ~100 parallel builder sessions
Status: proposed (G3; reviewers Indrajit + Dipen)
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma (HLD), for Dipen's goal via Lakshmana 01:29

## Context
Dipen wants about 100 Claude Code builder sessions (ADR-009) to build toolaah in 2 days. Sessions share no chat; they meet only through the repo. Parallel work fails on shared files (merge conflicts), moving interfaces, and waiting on unbuilt dependencies. check_tasks.py already forbids two tasks in one `[Pn]` group writing the same file.

## Decision
- **One contracts package, frozen first (wave 0):** `contracts/` holds OpenAPI (one path file per resource), SQL migrations, JSON Schemas (events, WA, AI jobs, templates, settings, site config), `toolaah-ports` (Rust traits + DTOs + mockall mocks), `toolaah-types` (money in paise, qty at 1e-4 base unit), error codes and golden fixtures. Tag `contracts-v1`; CODEOWNERS (Lakshmana + Dipen).
- **Generated stubs only:** Rust and TypeScript clients/types are generated from OpenAPI; CI regenerates and fails on diff.
- **Scaffold in wave 0:** every crate, its `lib.rs` mod list and one stub file per work unit exist before wave 1; root `Cargo.toml`/`Cargo.lock` carry all deps. After W0 no unit touches a shared file.
- **38 modules (M01-M38) + M00** (M38 `toolaah-notes` added in G3-delta v0.27; 0 W1 units), each owning one directory (`crates/toolaah-<m>/`, `toolaah-ai-adapter/`, `toolaah-wa-bridge/`, `toolaah-ui/src/<screen>/`, `deploy/`, `ops/`, `prompts/`). Compile-time deps: `toolaah-ports` + `toolaah-types` only. Runtime wiring only in `crates/toolaah-core-bin/` (M37). W1 crates are not edited during W1 for the delta; U2.37 adds `mod`/stubs after W1 closes (T4; was U2.00, remapped).
- **Work unit** = one session, 300-800 LOC with tests, <= 4 h, own `Files:` list. W1 = 110 units at once, all against mocks and fixtures.
- **Waves:** W0 contracts (10 units, 4 h) -> W1 all modules (110, unchanged by the delta) -> W2 wiring in DAG order (**44** active: 23 + U2.25-36 + U2.37 integrator + U2.38 (M16 DO `-Rn`, FR-99) + U2.39-45; U2.24 B2 kept; U2.23 held) -> W3 e2e, cross-OS, defects (**U3.01-21** + U3.22-24 + U3.25-26). Issue count **201** (was 175, then 191, then 192 before v0.32). Detail: `03-hld-waves.md`, `03-hld-delta-v027.md`, `03-hld-delta-v032.md`.
- **Contract change in W1:** `CR-nnn` issue, batched twice a day, additive only (`contracts-v1.x`), stubs regenerated. No breaking change before W3.
- **No cross-module edits.** A defect in another module goes to `defects.md` for its owner.
- **Merge order:** W0 single integration PR; W1 any order (disjoint files, auto-merge on ADR-009 checks); W2 follows the DAG, each PR swaps one mock for the real impl in core-bin.

## Consequences
- 100-way parallelism is real only if W0 is right: W0 gets the top model tier and a G3-style review by Indrajit before freeze.
- Mocks hide integration bugs until W2; W2 and W3 (34 h) carry that risk. Contract fixtures and hidden tests per FR reduce it.
- Duplicate helper code inside modules is accepted over shared util crates.
- Dependency additions are slower (CR + licence check).
- Rejected: layered build (foundations first, then domain) — max ~25 parallel; a shared `utils` crate; hand-written clients; editing another module "just this once".
