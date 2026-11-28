# ADR-016: n vaults, versioned templates, and documents stored in the DB
Status: proposed (G3; reviewers Indrajit + Dipen). v0.2: Indrajit G3 #5 and FR-99 applied.
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma

## Context
FR-119/121/122: n vaults in Settings, each with its own versioned DO template and delivery method; templates per vault and issuer with letterhead, stamp, signature; edits make new versions. FR-26/99/123: documents vN+1, old kept, numbers never reused. FR-118: DO pack of 4 parts. FR-63: photos and PDFs go to the AI adapter. NFR-6: no loose files; media lives in the DB/object store with retention. NFR-8/18: RPO=0 and no partial state, which must also cover files. Only Brinks and one issuer (Religo) are known; vault names and methods are pending Dipen.

## Decision
- Tables: `vault`, `issuer`, `template` (kind DO | PACKING_LIST | AUTHORITY_LETTER | ALLOTMENT | PROFORMA; vault_id and/or issuer_id; version; body; asset sha256 list), `asset` (bytea + sha256). Append-only; edit = new version via core API.
- A DO resolves its vault's active DO template + issuer assets at issue and snapshots `template_ver`, rates, formula, tax config (FR-94).
- **Documents and inbound media (Indrajit #5, R2 #5):** rendered bytes and received photos/PDFs/Excel (<= 10 MB) are stored content-addressed by sha256 as **paced chunk txns of at most 64 KB** each (`asset_chunk(sha256, seq, bytea)`), then one tiny txn writes the **complete marker** (`asset` row: sha256, size, chunk count, state COMPLETE). Chunks take no `ledger_head`. Sync commit orders WAL by LSN, so every other commit waits behind a chunk's flush: 64 KB to the VPS sync standby is ~50 ms at 20 Mbps, and one chunk's cost is bounded whatever the uplink (we do **not** rely on a fast uplink). Pacing: next chunk starts after the previous commit returns plus a gap of max(100 ms, 2 x last commit time), so other commits interleave. The doc-version or event txn stores only the sha256 and needs state COMPLETE. A 200 KB doc = 4 chunks, ~0.6 s in the background; a 10 MB file = 160 chunks, ~25 s in the background (A: files > 1 MB can miss the 15 s file target; the 45 s holding reply covers them). The AI job reads the bytes from memory, not from the asset. Daily GC deletes assets without a COMPLETE marker or without a reference, older than 24 h.
- **G4 bench gate:** UI-save p99 during a 10 MB upload <= 300 ms (PROVISIONAL), on the real PC and standbys; if missed, shrink chunks to 32 KB or widen the gap.
- **DO/PF numbers (FR-47, FR-99, T1 18:20, PRD wins):** `do_number(series_id, n, rev, state ISSUED|BURNED, doc_version_id)`, unique (series_id, n, rev). **New** docs take the next `n` per issuer per FY from the locked `series` row. **Edit** keeps the base + `-Rn` (77 -> 77-R1 -> 77-R2); vN SUPERSEDED, read-only. **Cancel burns**, never reused. A typed *new* number must be > the series head; skipped `n` are BURNED. Same rule for CN/DN (ADR-020). Template kinds also include CREDIT_NOTE and DEBIT_NOTE (delta v0.27 B8, minimal typst PDF).
- Rendering in core: Typst library (Rust) for PDFs, rust_xlsxwriter for xlsx; pure `render(kind, model, template) -> bytes`.
- Delivery: port `VaultDelivery::deliver(pack) -> receipt` with methods `email` (SMTP, secret file), `whatsapp` (outbox to wa-bridge), `manual` (file posted in group). Runs from the outbox after approval (FR-5, FR-92). Assumption: Brinks = `email` until Dipen names it.

## Consequences
- Adding a vault = Settings rows + template upload; no release.
- DB grows ~7 GB/yr with docs, written in the background as paced chunks (sized in 03-hld-deploy.md §4).
- Typst templates must be authored once per vault/issuer (rough refs: Brinks DO 77/78).
- Rejected: files on a volume (not covered by sync replication, can diverge from DB on crash); a templating service in another runtime; one global DO template.
