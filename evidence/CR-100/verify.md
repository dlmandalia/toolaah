# CR-100 item 1: verified on origin/main 69d04178, no migration (2026-12-09)

Intake item 1 asked to confirm, after #617/#709, that the PG claim store exists, that DONE is written
through the caller's `Tx`, that the claim table has the ADR-028 shape and that `toolaah_app` has
SELECT, INSERT, UPDATE on it. All four hold on the base; nothing was added under `contracts/sql/`.
Commands were run from the worktree on 2026-12-09 against `origin/main` (69d04178), the branch base.
The pg-tests run uses `TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:55433/postgres` (local
postgres test container).

## 1. `PgClaimStore` exists - PASS

```
$ git show origin/main:crates/toolaah-idem/src/idem/mod.rs | grep -n "pub use pg"
56:pub use pg::{PgClaimStore, REST_ROUTE};
$ git show origin/main:crates/toolaah-idem/src/idem/pg.rs | grep -n "pub struct PgClaimStore\|^impl ClaimStore for PgClaimStore"
80:pub struct PgClaimStore {
144:impl ClaimStore for PgClaimStore {
```

## 2. `PgClaimStore::finish` executes through the caller's `Tx` and does not commit - PASS

```
$ git show origin/main:crates/toolaah-idem/src/idem/pg.rs | sed -n 194,215p
    /// `attempt_id` is not compared; the `state = 'CLAIMED'` predicate is the fence.
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &Key,
        _attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError> {
        let params = [
            ...
        ];
        let rows = tx
            .execute(DONE, &params)
            .await
            .map_err(|e| StoreError::Other(Box::new(e)))?;
        Ok(rows == 1)
    }
$ git show origin/main:crates/toolaah-idem/src/idem/pg.rs | sed -n 194,215p | grep -n "commit"; echo "commit lines: $?"
commit lines: 1
$ git show origin/main:crates/toolaah-idem/src/idem/service.rs | grep -n "self.store.finish(tx"
103:        if self.store.finish(tx, &key, attempt_id, result).await? {
```

`grep` exit 1: no `commit` in the body. Behaviour, from the pg target (unchanged tests):

```
$ cargo test -p toolaah-idem --features pg-tests --test pg -- finish_then_rollback_leaves_no_done_row finish_then_commit_writes_done app_role_has_select_insert_update_only
running 3 tests
test finish_then_commit_writes_done ... ok
test finish_then_rollback_leaves_no_done_row ... ok
test app_role_has_select_insert_update_only ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 15 filtered out; finished in 16.45s
```

`finish_then_commit_writes_done` asserts the row is still `CLAIMED` before the caller commits;
`finish_then_rollback_leaves_no_done_row` asserts a drop or an aborted txn leaves `CLAIMED`.

## 3. 0223 has the eight columns and `primary key (key, route)` - PASS

```
$ git show origin/main:contracts/sql/0223_idempotency_key.sql | sed -n '/create table/,$p'
create table idempotency_key (
    key text not null,
    route text not null,
    request_hash bytea null,
    state text not null check (state in ('CLAIMED','DONE')),
    http_status smallint null,
    response bytea null,
    created_at timestamptz not null default now(),
    done_at timestamptz null,
    primary key (key, route)
);

grant select, insert, update on idempotency_key to toolaah_app;
```

key, route, request_hash, state, http_status, response, created_at, done_at; primary key (key, route).

## 4. `toolaah_app` has SELECT, INSERT, UPDATE and not DELETE or TRUNCATE - PASS

The grant line above is the only grant in 0223. Checked on a live schema by
`app_role_has_select_insert_update_only` (run above: ok), which asserts
`has_table_privilege('toolaah_app', 'idempotency_key', ...)` for SELECT, INSERT, UPDATE, DELETE,
TRUNCATE equals `[true, true, true, false, false]`.

## No migration

```
$ git diff --name-only origin/main -- contracts/sql crates/toolaah-api contracts/ports | wc -l
0
```
