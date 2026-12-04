# U2.26 defects and gaps (outside the owned paths)

U2.26 owns only `crates/toolaah-notes/src/note.rs`, `crates/toolaah-notes/tests/note.rs` and
`evidence/U2.26/**`. Nothing below was edited; each item names the owner.

## Port gaps (Requirement 14: the port wins)

1. **`NoteService` has no issue method (M00 / U2.27).** `contracts/ports/src/m38_notes.rs` lists
   `get`, `list`, `edit`, `cancel` only. Issue runs inside the settle confirm txn (txn §2 step 7),
   so `Notes::issue(&mut Box<dyn Tx>, &IssueRequest) -> Result<Issued, Error>` is an inherent
   method that `SettleService::confirm` (U2.27) calls with its own `Tx`.
2. **Port `edit` / `cancel` take no `Tx` (U2.27 / U2.28).** The port impl begins its own txn from
   `Db`, calls `Notes::edit_in` / `Notes::cancel_in`, and commits. The fenced wire path (msg_claim,
   `settlement FOR SHARE`, events, head; txn §2 edit/cancel steps 1, 3, 7-9) should call
   `edit_in` / `cancel_in` with its own `Tx` instead. `WriteCtx` is unused here: this unit emits
   no events (`note.superseded|void` are U2.27).
3. **`Note` has no round-off field, and `note` (sql/0200) has no round-off column (M00 / U2.37).**
   FR-45 says the round-off is shown. `NoteRecord { note, round_off }` carries it, and the
   `NoteStore` rows carry it, so a Postgres `NoteStore` needs a column such as
   `note.round_off_paise bigint` in a later additive migration (0202+). Until then
   `GET /v1/notes/{id}` cannot show the round-off of a stored note.
4. **`get` / `list` need two more store statements.** `NoteStore::note_get` and
   `NoteStore::note_list` are plain reads with no `Tx`, added so the port's read methods have a
   source. They are outside the Requirement 2 list.

## Missing dev-dependencies (Requirement 16; `Cargo.toml` is not owned)

5. **`proptest` is not a dependency of `toolaah-notes`.** The AT-FR-127-d series invariants are
   covered by the table-driven `at_fr_127_d_table_series_invariants` instead. To add a property
   test, `crates/toolaah-notes/Cargo.toml` `[dev-dependencies]` needs `proptest = { workspace = true }`.
6. **`toolaah-clock` is not a dev-dependency, so `toolaah_clock::FakeClock` is out of reach.**
   `toolaah-ports` does not re-export it. The tests use a hand `TestClock` (a `Mutex<UtcTime>`
   with `advance`) that implements the same `Clock` port; AT-FR-127-d (iii) drives it from
   2027-03-31 23:30 IST to 2027-04-01 00:30 IST. Adding `toolaah-clock = { workspace = true }` to
   `[dev-dependencies]` would let the test use `FakeClock` directly.
7. **No `tokio` dev-dependency.** Tests drive the async service with a small no-wait executor
   (`run`, polling with `Waker::noop()`), which works because every fake is ready at once.

## Dependency on other units

8. **Invoice-issuer lookup is a store statement only.** `NoteStore::invoice_issuer` documents the
   SQL contract (invoice issuer of the settled trade). The Postgres `NoteStore` (U2.27) must
   write the real join once the invoice/booking link is fixed; there is no `Trade.issuer` field.
9. **Settings keys are new (Settings owner).** `default_issuer`, `notes.series_seed`
   (`{"<issuer_id>": {"<fy>": {"CN": <last_no>, "DN": <last_no>}}}`) and `notes.number_format`
   (default `{kind}/{fy}/{n}`) are read only. `schemas/settings.schema.json` and the Settings
   seeds should declare them; NoteService writes no setting.
10. **The crate has no `serde_json`.** Settings values are JSON text, so `note.rs` holds a small
    reader for the JSON subset these keys use (objects, strings, integers). If a JSON dependency
    is added to `crates/toolaah-notes/Cargo.toml` later, that reader can go.
