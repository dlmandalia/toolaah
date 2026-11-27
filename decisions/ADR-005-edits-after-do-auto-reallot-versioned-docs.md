# ADR-005: Edits after allocation or DO: auto re-allot and versioned documents
Status: accepted
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (answers via Hanuman 22:39 / 22:40 IST), recorded by Lakshmana
## Context
Dipen 22:39: edits after allocation or DO are **allowed** (not locked), with automatic re-allot. A sent DO, proforma or allotment file must never be silently rewritten, and everything needs a full audit.

## Decision
1. **Impact preview** on save: affected allocation rows, document versions, invoice link. The editor confirms once and gives a reason if a DO exists. No extra approver; any user may edit any field (Dipen 00:45 IST 27-11, no roles this phase).
2. **One transaction:** booking `version + 1` (event with before/after and impact set), then the effect:
   - price / premium / MCX: bars unchanged, money recomputes; if an imported invoice rate no longer equals the new net, a **rate-mismatch flag** is raised (the invoice is never edited);
   - qty down: unallocated first, then unreleased alloc rows (newest first) are `REVERSED`; blocked below `delivered_peti` (released goods);
   - qty up: pending rises, nothing auto-allotted;
   - party change: unreleased rows are `REVERSED` and the engine re-allots the same count to the new party (FIFO, minimum excess, pinned bars kept if valid); blocked if any row is `RELEASED`.
3. **Re-allot = the allocation engine for the affected serial(s) only.** Old rows `REVERSED`; new rows `COMMITTED` with `supersedes_alloc_id`; excess ledger reversed and re-posted per legal entity.
4. **Documents are versioned:** new proforma / DO / allotment = **vN+1**, `supersedes` vN; vN stays stored, marked `SUPERSEDED`, and is never modified (sha256 kept). A sent or released DO is never changed. DO vN+1 starts as `DRAFT`, passes the code checker, and is released by `send DO` from any master user (WhatsApp group member or UI user). The group is told what changed (old → new), by whom, why.
5. **Audit:** editor, channel, reason, before/after, impact set, new doc refs; shown in the entry history.
6. Same `expected_version` / 409 rule; alloc rows are locked in the same transaction.

## Consequences
- The old "block until approver" rule is dropped. Risk moves to the preview, the reason, the group notice and the audit.
- Re-allot touches only the edited serial(s), so latency stays inside the UI save target (p95 ≤ 300 ms for the booking write; the re-allot solve ≤ 1 s, documents are generated async and announced).
- **Superseded 27-11 00:43 IST (Dipen):** no user management this phase; every UI or WhatsApp-group user is a master user. All edits (any user) are auto re-allot + vN+1; no request/confirm step. The earlier client-request rule (22:46, 8B) returns only with the later user-management phase.
- Rejected: locking edits; rewriting a sent document; auto-sending vN+1 without the approver's `send DO`.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` (UI: Edits after allocation or DO; §1.5; §5)
- `/workspace/bullion/rules/do-invoice-release.md`

## Note (Vishwakarma G3, amended 27-Nov 18:20 T1)
FR-99 (PRD v0.27 wins; one rule for DO, PF, CN/DN): **edit keeps the base number + `-Rn`** (77 -> 77-R1 -> 77-R2); vN is SUPERSEDED, read-only for audit; **cancel burns**, never reused; **new** docs take the next `n` per issuer per FY. Design: `03-hld-channels.md` §4, ADR-016, ADR-020.
