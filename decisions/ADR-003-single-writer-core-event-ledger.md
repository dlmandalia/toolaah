# ADR-003: Single-writer Rust core and an append-only event ledger
Status: accepted
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (answers via Hanuman 22:39 / 22:40 IST), recorded by Lakshmana
## Context
Today three bots and many people write one open sheet. Locks, backups and read-backs per write cost minutes (the sheet-lock, kitchen fast-path ADR-002). Dipen wants the whole book never open to hand edits, yet a fast UI plus WhatsApp.

## Decision
- **One writer: the Rust core service (S3).** WhatsApp (via the Node intake) and the UI both call the same core API. Neither writes Postgres. Bots can only propose.
- **Postgres transactions and row locks** replace the sheet-lock. Every writable row has an integer **`version`**. UI saves send `expected_version`; a stale version returns **HTTP 409** and writes nothing. A WA command re-reads the row inside the transaction.
- **Append-only `event` ledger**: actor (user or WA number), channel (`wa`/`ui`), action, object, before/after, source message or session, row version, `prompt_ver`/`schema_ver`/`rules_ver`, hash chain. No row is deleted. A correction is a **reversing event** plus a new version.
- **Serials** from a DB sequence per commodity, continuing from the sheet (silver next = max(L incl. VOID) + 1); gaps never filled; VOID keeps its serial.
- Lessons carried from the fast path: kill switch, allowlist, claim states (`RECEIVED → CLAIMED → PARSED → COMMITTED → REPLIED`, `SKIP`/`ASKED`/`FAILED`/`RELEASED`), read-back via `RETURNING`, never append, regression test per incident.
- **No user management in phase 1** (Dipen 27-11 00:43 IST): no logins or roles; every UI user and every WhatsApp-group member is a master user, and any group member may approve. Bots still only propose. The API keeps a `source` + actor (WA sender or `ui`) on every event so roles can be added in a later phase without schema change.
- Rust (axum + sqlx), one binary: small RAM, same build on Linux and Windows, type-safe money (paise) and weight (1e-4 kg), no floats.

## Consequences
- No second writer, ever: before cut-over only the sheet is master; after it only the DB. The sheet becomes a read-only mirror (S7).
- UI and WA conflicts are decided by versions, never by overwrite.
- Hash-chained events make tampering visible but need a nightly verify job.
- Rejected: DB access for bots or people; a UI that writes Postgres directly; last-write-wins.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` (§1, §2, UI conflicts, §5)
- `/workspace/kitchen/fast-path-bullion/decisions/ADR-002-shared-sheet-write-lock.md`
