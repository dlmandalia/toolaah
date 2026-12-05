# CR-065 defects: follow-ups outside the owned paths (2026-12-05)

CR-065 owns only `crates/toolaah-wa-parse/src/extra_short_settlement/**`, its test directory and
`evidence/CR-065/**`. These follow-ups need files outside those paths.

## D1: core-bin 2029 detail text says "three settlement templates"

`crates/toolaah-core-bin/src/wire/extra_short_settlement.rs` `PROBLEM_BODY` has
`"detail":"The text is not one of the three settlement templates."`. With CR-065 the parser also
accepts the v061 combined template, so the text is now incomplete. A follow-up in the core-bin
owner's paths could reword it (for example "not one of the settlement templates"). The code,
status and type are unchanged and still correct.

## D2: 2029 error-code row names only the v057 templates (doc drift)

`04-lld/00-error-codes-2.md` (the 2029 row, line 23) describes 2029 as text that is not one of
the three FR-162 templates (HLD v057). 04-lld/12-delta-v061-api §6 adds the combined template; the
row should cite §6 too.
`04-lld/**` is outside this CR.

## D3: combined result is not used on the API path yet

`wire::extra_short_settlement::check` calls `parse_extra_short_settlement`, so combined text is
accepted with its v057-shaped view (kind, rate, invoice) and no core-bin edit. The peti count and
`kg_e4` are only on `parse_settlement_text` / `CombinedSettlement`; the FR-2 event writer and M27
col T render (U2.64 / CR-066) should call `parse_settlement_text` when they need them. The
`#[path]` include (U2.60 D2) and the missing route (U2.60 D3) still apply.

## Note: `MAX_TEXT_BYTES` stays 256

The longest valid combined text (32-char invoice, `4294967295` peti, `100000.0000` kg,
`price diff @92,23,37,20,36,85,47,758.07`, single spaces) is
4 + 32 + 3 + 10 + 14 + 3 + 10 + 11 + 3 + 3 + 11 + 28 = 132 bytes, under the 256 cap.
`extra_short_settlement_combined_longest_fits_cap` asserts this.
