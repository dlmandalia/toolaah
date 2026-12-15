# CR-161 (D-641): zero excess skip and FR-124 future-sale refusal

## Where the FR-124 check lives
The split the issue proposed: a `RunSnapshot` field set by the store and acted on by `commit`.

- `crates/toolaah-alloc/src/commit/store.rs`: `RunSnapshot.not_due_until: Option<IstDate>`. It is
  the earliest `promised_date` of the party's open sell trades due after the run date, and it is
  set only when the snapshot has no candidate trade. `Default` leaves it `None`.
- `crates/toolaah-alloc/src/pg/commit.rs`: `PgCommitStore::read` runs `NOT_DUE_UNTIL` only when
  `CANDIDATES` is empty. It has the same filters as `CANDIDATES` (party, `sell`, not void,
  `pending > 0`, `OPEN`/`PART_DELIVERED`) with `promised_date > $2`, and takes the `min`. A HOLD
  sale (NULL `promised_date`) never matches, so a HOLD-only or empty party keeps
  `RunSnapshot::default()` and the 200 with empty `lines`.
- `crates/toolaah-alloc/src/commit/flow.rs`: `Committer::commit`, right after `store.snapshot`
  (after the `peti` check) and before the solve and BEGIN: no trades and `Some(d)` is `VALIDATION`,
  `sale is not due until YYYY-MM-DD (FR-124)`, field `date` rule `not_due`. Nothing is written.

Why here: the store already owns every date filter (`CANDIDATES`), and `commit` already acts on a
store-set flag the same way (`bar_cap`, CR-106). The refusal rule itself stays in `commit`, so it is
tested with the fake store (`tests/commit/fr124.rs`) without a database, and the SQL is tested live
(`tests/pg/commit.rs`). A party with a due trade is never refused: the extra query does not run, so
the flag stays `None` and only the due trades are candidates. `FutureGate` is not used on this path
and is unchanged.

## Zero excess
`excess_entry` now returns `None` for `weight - package_qty == 0`, and `commit` posts only the
`Some` entries, still in ascending `alloc_id`. The row is saved and listed in the `allocation.commit`
event as before. `ExcessLedger::post` (`crates/toolaah-excess`) is unchanged and still rejects a
zero entry with `VALIDATION`.

## Evidence
- `pg.sh` / `pg.log`: `cargo test -p toolaah-alloc --test commit fr_124` and `fr_85`, the
  `package_qty_stamp` suite, and the live Postgres `--test pg commit` run.
- `run.sh` / `u322.log`: the live U3.22 `notes` suite on the scratch compose project
  `toolaah-cr161`, under `flock /home/dipen/.toolaah-factory/live-u322.lock`, then `down -v` and
  `git checkout -- compose.test.yml`.
