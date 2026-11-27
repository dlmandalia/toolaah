# U1.26 defects

## FR-87 old-sheet excess note cannot be persisted

FR-87: "WHEN old-sheet excess imports, SYS SHALL store it as a note only (no money), cleared by hand."

U1.26 adds `toolaah_excess::excess::OldSheetNote` (legal entity, commodity, free text, `cleared` flag
changed only by `clear()`), but it cannot be stored:

- `excess_entry` (`contracts/sql/0003_trade_stock_alloc.sql`) has `alloc_id bigint not null` and no
  text column, so a note has no allocation to point at and nowhere to keep its text or cleared state.
- The `ExcessLedger` port (`contracts/ports/src/service.rs`) has only `post` and `reverse`; there is no
  method to add, list or clear a note.
- Storing the note as a zero-qty or dummy-allocation `excess_entry` would give it a ledger effect,
  which FR-87 forbids; `post` rejects a zero `qty_delta` with `VALIDATION`.

Ask (M00, via CR per 04-lld/02-shared-files §1): which table and which port carry old-sheet excess
notes and their cleared state (for example a `excess_note(legal_entity_id, commodity_id, text,
cleared_at, ...)` table and note methods on `ExcessLedger` or a new port). The sheet import that creates
notes (U1.68 / U2.16) depends on the answer.
