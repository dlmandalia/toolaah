# U3.23 defects (D-61x) and merger hand-offs

Block D-61x is accepted pending the Indrajit G4-delta review. Nothing here is fixed in product code,
and no property or assertion was weakened.

## Model-check result

Every correct model passes (`c2`, `handover`, `edit` one-editor and two-editors; see `linux.log` and
`windows.log`). Every broken variant fails with a counterexample. **No design flaw was found by a
correct model.**

## Race-suite result

All five race tests pass (`g1_c2_order`, `g2_handover_vs_cut`, `g11_two_edits_one_winner`,
`g11r_single_edit_no_23505`, `at_fr_126_c`); none is `#[ignore]`d. The items below are gaps and
mismatches the suite ran into, not failing interleavings.

### D-610 `toolaah-notes` cannot reach U2.30 `cut_fence` / `cut_qty` (port / dependency gap)

- `crates/toolaah-notes/Cargo.toml` (U2.37) has no dependency or dev-dependency on
  `toolaah-delivery` or `toolaah-trade`, and U3.23 may not edit it. So `g2_handover_vs_cut` cannot
  call `toolaah_delivery::cut_fence::cut_fence` or `toolaah_trade::cut_qty::cut_qty`.
- What runs instead: the handover is the layout §2 transaction scripted on the fake store
  (`tests/race/handover.rs`: `trade FOR SHARE` -> `allocation FOR UPDATE ORDER BY id` -> recheck
  version + delivered + row state -> 2005, then its own write), and the settle's `Cutter` is the
  fake store's copy of `cut_qty` (allocation lock, refused below delivered with 2005, qty down,
  version + 1). The settle side is the real U2.27 `Settle::confirm_in`.
- Risk: a later change to `cut_fence` or `cut_qty` would not be caught by this suite.
- Hand-off: add a dev-dependency on `toolaah-delivery` and `toolaah-trade` to `toolaah-notes`
  (U2.37 owner) or move G2 to a wiring-level race test that holds both crates; then swap the
  scripted handover and fake cutter for the real functions.

### D-611 F6 "cuttable qty" mismatch gives 2005, not the C-2 new ask (LLD vs U2.27)

- txn §2 step 3 and §4: "F6 mismatch (version **or cuttable qty**) -> rollback, new ask (C-2)".
  U2.27 `Settle::confirm_in` runs C-2 only on a `trade.version` mismatch. A cut that would fall
  below the delivered qty reaches the `Cutter`, which refuses it with 2005 RELEASED_LOCKED; the
  settle rolls back, the old ask stays OPEN, and no new ask is opened.
- Interleaving (`g2_handover_vs_cut`, reverse order): the handover holds `trade FOR SHARE` and
  releases a 30 kg row; the settle waits on `trade FOR UPDATE`; the handover commits (delivered 30,
  `trade.version` unchanged, as layout §2 requires); the settle's F6 version check passes, the cut
  to 25 kg is refused with 2005, and ask 700 is still OPEN with 0 writes.
- Requirement 6 of the U3.23 spec asks for exactly this 2005, so the test asserts it and passes. The
  mismatch is with txn §2/§4: either the LLD drops "or cuttable qty" from F6, or U2.27 maps a
  below-delivered cut to C-2. Decision for the G4-delta review.

## Observations (no item)

- U2.26 `NoteService::edit` runs `edit_in` alone in its own txn: no fence, no `settlement FOR
  SHARE`, no claim DONE or head (txn §2 edit steps 1, 3, 7, 8). The full frame is the caller's job
  (U2.27 `lock_order.rs` frames it by hand). G11 still holds because the note lock, If-Match and
  the ISSUED recheck are inside `edit_in`.

## Merger hand-offs

- CI does not run `ops/model-check-notes`: no workflow calls
  `cargo test --manifest-path ops/model-check-notes/Cargo.toml --locked`. U3.23 may not edit
  `.github/workflows/**`.
- `factory/checks.sh` does not cover it either: the root workspace does not build the nested
  workspace, and `factory/**` is protected. The race suite (`cargo test -p toolaah-notes --test
  race`) is covered by `cargo test --workspace`.
